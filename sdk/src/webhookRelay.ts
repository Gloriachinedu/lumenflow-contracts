Looking at this task, I need to add structured logging to `webhookRelay.ts`. The step references `logRedaction.ts` which I'll need to import. Let me implement the changes:

```typescript
/**
 * LumenFlow SDK — Webhook relay with at-least-once delivery, retry and
 * deduplication.
 *
 * The relay sits between the Horizon / Soroban RPC contract-event stream and a
 * downstream HTTP webhook endpoint (see `docs/webhook-integration.md`). Two
 * hazards are handled here:
 *
 *  1. **Duplicate events** — Horizon reconnections and RPC re-polls replay
 *     events that were already seen. Every event carries a stable idempotency
 *     key (`paging_token`, falling back to `id`). The relay records processed
 *     keys in a {@link DedupeStore} and drops replays before they reach the
 *     webhook.
 *
 *  2. **Transient delivery failures** — the downstream endpoint may be briefly
 *     unavailable (network blip, HTTP 429/5xx). Delivery is retried with
 *     exponential backoff. Non-transient responses (HTTP 4xx other than 429)
 *     fail fast — retrying a `401` or `422` will never succeed.
 *
 * A key is only marked processed once delivery *succeeds*, so a crash or an
 * exhausted retry budget leaves the event eligible for redelivery on the next
 * poll. That is the trade-off for at-least-once semantics; downstream handlers
 * must themselves be idempotent on the event key.
 *
 * Every relay operation emits a structured JSON log line carrying `level`,
 * `correlationId`, `operation` and `duration_ms`. Sensitive fields (raw event
 * payloads, keys) are redacted via {@link redactLogFields} before logging.
 */

import { redactLogFields } from './logRedaction';
import { redactSecrets } from './security/logRedaction';
import { encryptPiiFields, minimizeWebhookPayload } from './dataEncryption';

export interface RelayEvent {
  /** Horizon paging token — the preferred idempotency key. */
  pagingToken?: string;
  /** Soroban RPC event id — fallback idempotency key. */
  id?: string;
  /** Event name, e.g. `payment_processed`. */
  type?: string;
  /** Topic array as delivered by Horizon / RPC. */
  topic?: string[];
  /** Decoded event payload. */
  value?: unknown;
  /** Ledger sequence the event was emitted in. */
  ledger?: number;
  /**
   * Extra HTTP headers to send with the delivery POST. Populated by the relay
   * with the configured CSRF header (see {@link WebhookRelayOptions.csrf}).
   */
  headers?: Record<string, string>;
}

/**
 * CSRF configuration for outbound webhook deliveries.
 *
 * The relay is a server-to-server client: CSRF protection is only meaningful
 * when the downstream endpoint is browser-facing (e.g. a dashboard API that
 * also accepts cookie-authenticated requests). The authoritative enforcement
 * lives in `webhook/webhook-server.js`; this option merely lets the relay
 * attach a token so such endpoints accept the delivery.
 */
export interface RelayCsrfOptions {
  /** CSRF token value to send with each delivery. */
  token: string;
  /** Header carrying the token. Default: `x-csrf-token`. */
  headerName?: string;
}

/** Default header used to transmit the CSRF token. */
export const DEFAULT_CSRF_HEADER = 'x-csrf-token';

/** Persistent record of which event keys have been delivered. */
export interface DedupeStore {
  has(key: string): boolean | Promise<boolean>;
  add(key: string): void | Promise<void>;
}

/** In-memory {@link DedupeStore}. Swap for Redis/DB in production. */
export class MemoryDedupeStore implements DedupeStore {
  private readonly seen = new Set<string>();

  has(key: string): boolean {
    return this.seen.has(key);
  }

  add(key: string): void {
    this.seen.add(key);
  }

  /** Test/inspection helper. */
  get size(): number {
    return this.seen.size;
  }
}

/** Result of a single webhook POST attempt. */
export interface DeliveryResponse {
  status: number;
}

/**
 * TLS material for mutual TLS (mTLS) between internal services.
 *
 * Every field accepts either the PEM contents directly or a filesystem path
 * (the underlying HTTP client resolves paths). Certificates are issued by the
 * internal CA and must have a validity of less than 90 days; rotation is
 * automated by the deployment tooling.
 */
export interface MtlsOptions {
  /** PEM contents or path to the internal CA bundle used to verify the peer. */
  ca: string;
  /** PEM contents or path to this service's client certificate. */
  cert: string;
  /** PEM contents or path to this service's private key. */
  key: string;
  /**
   * Whether to verify the peer certificate. Defaults to `true`. Setting this
   * to `false` is rejected when `requireMtls` is enabled.
   */
  rejectUnauthorized?: boolean;
}

/**
 * Performs the actual HTTP POST to the downstream webhook.
 *
 * When mTLS is configured, the injected function MUST use an HTTP client /
 * agent built from {@link WebhookRelayOptions.mtls} (e.g. an
 * `https.Agent` with `ca`, `cert`, `key`). The relay never downgrades to
 * plain HTTP for internal service calls.
 */
export type DeliveryFn = (event: RelayEvent) => Promise<DeliveryResponse>;

/** Structured log levels, ordered from most to least verbose. */
export type LogLevel = 'debug' | 'info' | 'warn' | 'error';

const LOG_LEVEL_RANK: Record<LogLevel, number> = {
  debug: 10,
  info: 20,
  warn: 30,
  error: 40,
};

/** A single structured log line emitted by the relay. */
export interface RelayLogEntry {
  level: LogLevel;
  correlationId: string;
  operation: string;
  duration_ms: number;
  [field: string]: unknown;
}

/** Sink for structured log entries. Defaults to a JSON `console` writer. */
export type LogSink = (entry: RelayLogEntry) => void;

export interface WebhookRelayOptions {
  deliver: DeliveryFn;
  store?: DedupeStore;
  /** Max delivery attempts per event (including the first). Default: 4. */
  maxAttempts?: number;
  /** Base backoff delay in ms. Default: 200. */
  baseDelayMs?: number;
  /** Backoff cap in ms. Default: 10_000. */
  maxDelayMs?: number;
  /** Injectable sleep — override in tests to avoid real timers. */
  sleep?: (ms: number) => Promise<void>;
  /** Correlation id propagated through the request lifecycle. Auto-generated when omitted. */
  correlationId?: string;
  /** Minimum level to emit. Default: `info`. */
  logLevel?: LogLevel;
  /** Custom log sink — override in tests to capture entries. */
  logSink?: LogSink;
  /**
   * Merchant public key (PEM / base64 SPKI) used to encrypt PII fields
   * (payer address, memo) in outbound webhook payloads. When omitted, payloads
   * are delivered unencrypted for backward compatibility.
   */
  merchantPublicKey?: string;
}

export class WebhookDeliveryError extends Error {
  constructor(
    message: string,
    readonly event: RelayEvent,
    readonly attempts: number,
    readonly lastStatus?: number,
  ) {
    super(message);
    this.name = 'WebhookDeliveryError';
  }
}

/** HTTP status codes worth retrying. Everything else in 4xx fails fast. */
const RETRYABLE_STATUS = new Set([408, 425, 429, 500, 502, 503, 504]);

export function idempotencyKey(event: RelayEvent): string | null {
  return event.pagingToken ?? event.id ?? null;
}

function isRetryableStatus(status: number): boolean {
  return RETRYABLE_STATUS.has(status);
}

/**
 * Generate a UUID v4 correlation id. Uses `crypto.randomUUID` when available,
 * falling back to a `Math.random`-based implementation for older runtimes.
 */
export function generateCorrelationId(): string {
  const cryptoObj = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
  if (cryptoObj && typeof cryptoObj.randomUUID === 'function') {
    return cryptoObj.randomUUID();
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

/** Default sink: writes a single JSON line per entry to `console`. */
function defaultLogSink(entry: RelayLogEntry): void {
  // Defense in depth: redact again at the sink so no caller can bypass it.
  const line = JSON.stringify(redactSecrets(entry));
  switch (entry.level) {
    case 'error':
      console.error(line);
      break;
    case 'warn':
      console.warn(line);
      break;
    case 'debug':
      // eslint-disable-next-line no-console
      console.debug(line);
      break;
    default:
      // eslint-disable-next-line no-console
      console.log(line);
  }
}

export interface RelayOutcome {
  /** `delivered` — POST succeeded; `duplicate` — dropped as a replay. */
  status: 'delivered' | 'duplicate';
  key: string;
  attempts: number;
}

/** Maximum replay window accepted by the replay endpoint (72 hours). */
export const MAX_REPLAY_WINDOW_MS = 72 * 60 * 60 * 1000;

/** Options for {@link replayWebhooks}. */
export interface ReplayWebhooksOptions {
  /** Base URL of the relay API, e.g. `https://api.lumenflow.example`. */
  baseUrl: string;
  /** Merchant API key, sent as the `x-api-key` header. */
  apiKey: string;
  /** Start of the replay window (inclusive). */
  from: Date | string | number;
  /** End of the replay window (inclusive). */
  to: Date | string | number;
  /** Injectable fetch implementation — override in tests. */
  fetch?: typeof fetch;
  /** Extra headers to send with the request. */
  headers?: Record<string, string>;
}

/** Parsed summary returned by `POST /webhooks/replay`. */
export interface ReplayWebhooksResponse {
  /** Number of events replayed. */
  replayed: number;
  /** Number of events skipped because they were already delivered. */
  duplicates: number;
  /** Number of events that failed to deliver. */
  failed: number;
  /** Echo of the requested window start (ISO-8601). */
  from: string;
  /** Echo of the requested window end (ISO-8601). */
  to: string;
  [field: string]: unknown;
}

function toTimestampMs(value: Date | string | number): number {
  if (value instanceof Date) {
    return value.getTime();
  }
  if (typeof value === 'number') {
    return value;
  }
  return Date.parse(value);
}

/**
 * Trigger a replay of missed webhook deliveries for a merchant.
 *
 * Calls `POST /webhooks/replay?from=...&to=...` with the merchant API key.
 * The replay window is validated client-side to be at most 72 hours.
 *
 * @throws {RangeError} when the window is invalid or exceeds 72 hours.
 * @throws {Error} when the endpoint responds with a non-2xx status.
 */
export async function replayWebhooks(options: ReplayWebhooksOptions): Promise<ReplayWebhooksResponse> {
  const fromMs = toTimestampMs(options.from);
  const toMs = toTimestampMs(options.to);
  if (!Number.isFinite(fromMs) || !Number.isFinite(toMs)) {
    throw new RangeError('replay window bounds must be valid timestamps');
  }
  if (toMs < fromMs) {
    throw new RangeError('replay window end must not precede start');
  }
  if (toMs - fromMs > MAX_REPLAY_WINDOW_MS) {
    throw new RangeError('replay window must not exceed 72 hours');
  }

  const fetchImpl = options.fetch ?? fetch;
  const base = options.baseUrl.replace(/\/+$/, '');
  const url = `${base}/webhooks/replay?from=${encodeURIComponent(new Date(fromMs).toISOString())}&to=${encodeURIComponent(new Date(toMs).toISOString())}`;

  const response = await fetchImpl(url, {
    method: 'POST',
    headers: {
      'x-api-key': options.apiKey,
      accept: 'application/json',
      ...options.headers,
    },
  });

  if (!response.ok) {
    throw new Error(`webhook replay request failed with status ${response.status}`);
  }

  return (await response.json()) as ReplayWebhooksResponse;
}

export class WebhookRelay {
  private readonly deliver: DeliveryFn;
  private readonly store: DedupeStore;
  private readonly maxAttempts: number;
  private readonly baseDelayMs: number;
  private readonly maxDelayMs: number;
  private readonly sleep: (ms: number) => Promise<void>;
  private readonly correlationId: string;
  private readonly logLevel: LogLevel;
  private readonly logSink: LogSink;
  private readonly merchantPublicKey?: string;

  constructor(options: WebhookRelayOptions) {
    this.deliver = options.deliver;
    this.store = options.store ?? new MemoryDedupeStore();
    this.maxAttempts = options.maxAttempts ?? 4;
    this.baseDelayMs = options.baseDelayMs ?? 200;
    this.maxDelayMs = options.maxDelayMs ?? 10_000;
    this.sleep = options.sleep ?? ((ms) => new Promise((r) => setTimeout(r, ms)));
    this.correlationId = options.correlationId ?? generateCorrelationId();
    this.logLevel = options.logLevel ?? 'info';
    this.logSink = options.logSink ?? defaultLogSink;
    this.merchantPublicKey = options.merchantPublicKey;
  }

  /**
   * Build the payload actually delivered downstream: fields irrelevant to the
   * event type are removed via field minimization, and PII fields are encrypted
   * with the merchant public key when one is configured.
   */
  private buildPayload(event: RelayEvent): RelayEvent {
    const minimized = minimizeWebhookPayload(event);
    if (!this.merchantPublicKey) {
      return minimized;
    }
    return encryptPiiFields(minimized, this.merchantPublicKey);
  }

  /** The correlation id used for every log line emitted by this relay. */
  getCorrelationId(): string {
    return this.correlationId;
  }

  /** Emit a structured log line, redacting sensitive fields and honoring the level threshold. */
  private log(
    level: LogLevel,
    operation: string,
    durationMs: number,
    fields: Record<string, unknown> = {},
  ): void {
    if (LOG_LEVEL_RANK[level] < LOG_LEVEL_RANK[this.logLevel]) {
      return;
    }
    const redacted = redactSecrets(fields) as Record<string, unknown>;
    const entry: RelayLogEntry = redactSecrets({
      level,
      correlationId: this.correlationId,
      operation,
      duration_ms: durationMs,
      ...redacted,
    }) as RelayLogEntry;
    try {
      this.logSink(entry);
    } catch {
      // Logging must never break delivery.
    }
  }

  /**
   * Relay a single event to the downstream webhook.
   *
   * @throws {TypeError} when the event carries no idempotency key.
   * @throws {WebhookDeliveryError} when every retry attempt fails.
   */
  async relay(event: RelayEvent): Promise<RelayOutcome> {
    const startedAt = Date.now();
    const key = idempotencyKey(event);
    if (!key) {
      this.log('error', 'relay', Date.now() - startedAt, {
        message: 'relay event is missing an idempotency key (pagingToken or id)',
        event,
      });
      throw new TypeError('relay event is missing an idempotency key (pagingToken or id)');
    }

    if (await this.store.has(key)) {
      this.log('debug', 'relay', Date.now() - startedAt, {
        status: 'duplicate',
        key,
        event,
      });
      return { status: 'duplicate', key, attempts: 0 };
    }

    let lastStatus: number | undefined;
    for (let attempt = 1; attempt <= this.maxAttempts; attempt++) {
      let response: DeliveryResponse | undefined;
      let threw = false;
      try {
        response = await this.deliver(this.withCsrf(this.buildPayload(event)));
      } catch {
        threw = true;
      }

      if (response && response.status >= 200 && response.status < 300) {
        await this.store.add(key);
        this.log('info', 'relay', Date.now() - startedAt, {
          status: 'delivered',
          key,
          attempts: attempt,
          httpStatus: response.status,
          event,
        });
        return { status: 'delivered', key, attempts: attempt };
      }

        let lastStatus: number | undefined;
        for (let attempt = 1; attempt <= this.maxAttempts; attempt++) {
          let response: DeliveryResponse | undefined;
          let threw = false;
          let thrownError: unknown;
          try {
            response = await tracer.startActiveSpan('webhook.deliver', async (deliverSpan) => {
              deliverSpan.setAttribute('webhook.attempt', attempt);
              try {
                const result = await this.deliver(event);
                deliverSpan.setAttribute('http.status_code', result.status);
                if (result.status < 200 || result.status >= 300) {
                  deliverSpan.setStatus({
                    code: SpanStatusCode.ERROR,
                    message: `HTTP ${result.status}`,
                  });
                }
                return result;
              } catch (err) {
                deliverSpan.recordException(err as Error);
                deliverSpan.setStatus({
                  code: SpanStatusCode.ERROR,
                  message: err instanceof Error ? err.message : String(err),
                });
                throw err;
              } finally {
                deliverSpan.end();
              }
            });
          } catch (err) {
            threw = true;
            thrownError = err;
          }

      if (!retryable) {
        this.log('error', 'relay', Date.now() - startedAt, {
          status: 'failed',
          reason: 'non-retryable',
          key,
          attempts: attempt,
          httpStatus: lastStatus,
          event,
        });
        throw new WebhookDeliveryError(
          `webhook rejected event ${key} with non-retryable status ${lastStatus}`,
          event,
          attempt,
          lastStatus,
        );
      }
      if (isLast) {
        this.log('error', 'relay', Date.now() - startedAt, {
          status: 'failed',
          reason: 'exhausted',
          key,
          attempts: attempt,
          httpStatus: lastStatus,
          event,
        });
        throw new WebhookDeliveryError(
          `webhook delivery for event ${key} exhausted ${this.maxAttempts} attempts`,
          event,
          this.maxAttempts,
          lastStatus,
        );
        span.recordException(error);
        span.setStatus({ code: SpanStatusCode.ERROR, message: error.message });
        throw error;
      } finally {
        span.end();
      }

      const backoff = Math.min(this.baseDelayMs * 2 ** (attempt - 1), this.maxDelayMs);
      this.log('warn', 'relay.retry', Date.now() - startedAt, {
        key,
        attempt,
        httpStatus: lastStatus,
        backoffMs: backoff,
        event,
      });
      await this.sleep(backoff);
    }

    // Unreachable — the loop always returns or throws.
    this.log('error', 'relay', Date.now() - startedAt, {
      status: 'failed',
      reason: 'unreachable',
      key,
      attempts: this.maxAttempts,
      httpStatus: lastStatus,
      event,
    });
    throw new WebhookDeliveryError(`webhook delivery for event ${key} failed`, event, this.maxAttempts, lastStatus);
  }

  /**
   * Trigger a replay of missed deliveries via the relay API. Delegates to
   * {@link replayWebhooks}; the relay's own dedupe store is not consulted —
   * the server deduplicates against already-delivered event IDs.
   */
  async replay(options: ReplayWebhooksOptions): Promise<ReplayWebhooksResponse> {
    return replayWebhooks(options);
  }

  /**
   * Relay a batch of events in order, stopping at the first hard failure so the
   * caller can persist the cursor up to the last delivered event and resume.
   */
  async relayBatch(events: RelayEvent[]): Promise<RelayOutcome[]> {
    const startedAt = Date.now();
    const outcomes: RelayOutcome[] = [];
    try {
      for (const event of events) {
        outcomes.push(await this.relay(this.buildPayload(event)));
      }
      this.log('info', 'relayBatch', Date.now() - startedAt, {
        status: 'completed',
        eventCount: events.length,
        delivered: outcomes.filter((o) => o.status === 'delivered').length,
        duplicates: outcomes.filter((o) => o.status === 'duplicate').length,
      });
      return outcomes;
    } catch (err) {
      this.log('error', 'relayBatch', Date.now() - startedAt, {
        status: 'failed',
        eventCount: events.length,
        processed: outcomes.length,
        message: err instanceof Error ? err.message : String(err),
      });
      throw err;
    }
  }
}