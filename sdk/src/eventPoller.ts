import { LumenFlowError, NetworkError, PaymentErrorCode, RateLimitError } from './errors';
import { EventCompatError, parseLumenFlowEvent } from './eventCatalog';
import { LogLevel, StructuredLogger, resolveCorrelationId } from './logging';
import { sanitizeLogEntry } from './security/logRedaction';

export interface ContractEvent {
  id: string;
  type: string;
  contractId: string;
  ledger: number;
  topic: string[];
  value: unknown;
}

export interface EventPollerTlsOptions {
  /** PEM-encoded CA certificate(s) used to verify the internal RPC endpoint. */
  ca?: string | Buffer | Array<string | Buffer>;
  /** PEM-encoded client certificate presented for mutual TLS. */
  cert?: string | Buffer;
  /** PEM-encoded private key for the client certificate. */
  key?: string | Buffer;
  /** Reject unauthorized server certificates. Defaults to true. */
  rejectUnauthorized?: boolean;
}

export interface EventPollerOptions {
  rpcUrl: string;
  contractId: string;
  eventTypes?: string[];
  fromLedger?: number;
  strict?: boolean;
  correlationId?: string;
  logLevel?: LogLevel;
}

function createLogger(options: EventPollerOptions): StructuredLogger {
  return new StructuredLogger({
    level: options.logLevel,
    correlationId: resolveCorrelationId(options.correlationId),
  });
}

/**
 * Event types the poller subscribes to by default. Includes the escrow expiry
 * warning so off-chain consumers receive it as a webhook event before the
 * escrow auto-cancels.
 */
export const DEFAULT_EVENT_TYPES: string[] = [
  'escrow_created',
  'escrow_released',
  'escrow_cancelled',
  'escrow_expiry_warning',
  'merchant_limit_approaching',
];

/** Maps a contract event topic to the webhook event type delivered off-chain. */
export function toWebhookEventType(event: ContractEvent): string {
  const topic = event.topic[0];
  if (typeof topic === 'string' && topic.length > 0) {
    return topic;
  }
  return 'unknown';
}

/** Returns true when the event is an escrow expiry warning. */
export function isEscrowExpiryWarning(event: ContractEvent): boolean {
  return toWebhookEventType(event) === 'escrow_expiry_warning';
}

/** Returns true when the event signals a merchant limit is approaching. */
export function isMerchantLimitApproaching(event: ContractEvent): boolean {
  return toWebhookEventType(event) === 'merchant_limit_approaching';
}

export interface MerchantLimitApproachingPayload {
  merchantId?: string;
  limitType?: string;
  currentUsage?: string | number;
  limit?: string | number;
  thresholdPercent?: number;
  [key: string]: unknown;
}

/**
 * Extracts the merchant limit approaching payload, preserving all fields
 * emitted by the contract so webhook consumers receive the full context.
 */
export function getMerchantLimitApproachingPayload(
  event: ContractEvent,
): MerchantLimitApproachingPayload | undefined {
  if (!isMerchantLimitApproaching(event)) return undefined;
  if (!event.value || typeof event.value !== 'object') return undefined;
  return event.value as MerchantLimitApproachingPayload;
}

function validateEvent(event: unknown): ContractEvent {
  if (!event || typeof event !== 'object') {
    throw new EventCompatError('event payload is not an object');
  }

  const candidate = event as Record<string, unknown>;
  if (typeof candidate.id !== 'string' || !candidate.id) {
    throw new EventCompatError('event id is missing');
  }
  if (candidate.type !== 'contract') {
    throw new EventCompatError('event type must be contract');
  }
  if (typeof candidate.contractId !== 'string' || !candidate.contractId) {
    throw new EventCompatError('event contractId is missing');
  }
  if (!Number.isSafeInteger(candidate.ledger) || (candidate.ledger as number) < 0) {
    throw new EventCompatError('event ledger must be a non-negative integer');
  }
  if (!Array.isArray(candidate.topic) || candidate.topic.some((topic) => typeof topic !== 'string')) {
    throw new EventCompatError('event topic must be an array of strings');
  }

  parseLumenFlowEvent({ topic: candidate.topic, value: candidate.value });
  return {
    id: candidate.id,
    type: candidate.type,
    contractId: candidate.contractId,
    ledger: candidate.ledger as number,
    topic: candidate.topic,
    value: candidate.value,
  };
}

export interface RpcFilter {
  type: 'contract';
  contractIds: string[];
  topics?: string[][];
}

interface RpcRequestPayload {
  jsonrpc: '2.0';
  id: number;
  method: 'getEvents';
  params: {
    startLedger: number;
    filters: RpcFilter[];
  };
}

interface RpcErrorObject {
  code?: number;
  message?: string;
}

interface RpcSuccessResponse {
  jsonrpc: '2.0';
  id: number;
  result?: {
    events?: unknown[];
  };
}

interface RpcErrorResponse {
  jsonrpc: '2.0';
  id: number;
  error: RpcErrorObject;
}

type RpcResponse = RpcSuccessResponse | RpcErrorResponse;

function isRpcErrorResponse(data: RpcResponse): data is RpcErrorResponse {
  return typeof (data as RpcErrorResponse).error === 'object' && (data as RpcErrorResponse).error !== null;
}

function buildRpcPayload(options: EventPollerOptions): RpcRequestPayload {
  const filters: RpcFilter[] = [
    {
      type: 'contract',
      contractIds: [options.contractId],
      topics: [options.eventTypes ?? DEFAULT_EVENT_TYPES],
    },
  ];

  return {
    jsonrpc: '2.0',
    id: 1,
    method: 'getEvents',
    params: {
      startLedger: options.fromLedger ?? 0,
      filters,
    },
  };
}

export async function fetchContractEvents(options: EventPollerOptions): Promise<ContractEvent[]> {
  const logger = createLogger(options);
  const startedAt = Date.now();
  const operation = 'fetchContractEvents';

  try {
    if (!options.rpcUrl) throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'rpcUrl is required');
    if (!options.contractId) throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'contractId is required');

    let response: Response;
    try {
      response = await fetch(options.rpcUrl, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(buildRpcPayload(options)),
      });
    } catch (err) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, String(err));
    }

    let data: any;
    try {
      data = await response.json();
    } catch (err) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid JSON response from RPC');
    }

    if (data.error) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, data.error.message ?? JSON.stringify(data.error));
    }

    const events = data.result?.events ?? [];
    const validEvents: ContractEvent[] = [];
    for (const event of events) {
      try {
        validEvents.push(validateEvent(event));
      } catch (error) {
        if (options.strict) throw error;
        logger.warn('Discarding invalid contract event', sanitizeLogEntry({
          operation,
          error,
        }));
      }
    }

    logger.info('Fetched contract events', sanitizeLogEntry({
      operation,
      duration_ms: Date.now() - startedAt,
      contractId: options.contractId,
      eventCount: validEvents.length,
      events: validEvents,
    }));
    return validEvents;
  } catch (error) {
    logger.error('Failed to fetch contract events', sanitizeLogEntry({
      operation,
      duration_ms: Date.now() - startedAt,
      contractId: options.contractId,
      error,
    }));
    throw error;
  }
}

export function pollContractEvents(
  options: EventPollerOptions,
  intervalMs: number,
  callback: (events: ContractEvent[]) => void,
): () => void {
  const logger = createLogger(options);
  const operation = 'pollContractEvents';

  let stopped = false;

  const tick = () => {
    if (stopped) return;
    const startedAt = Date.now();
    fetchContractEvents(options)
      .then((events) => {
        callback(events);
        logger.debug('Poll cycle completed', sanitizeLogEntry({
          operation,
          duration_ms: Date.now() - startedAt,
          eventCount: events.length,
        }));
      })
      .catch((error) => {
        logger.error('Poll cycle failed', sanitizeLogEntry({
          operation,
          duration_ms: Date.now() - startedAt,
          error,
        }));
      });
  };

  const timer = setInterval(tick, intervalMs);

  return () => {
    stopped = true;
    clearInterval(timer);
  };
}

export interface WebhookEvent {
  type: string;
  eventId: string;
  contractId: string;
  ledger: number;
  payload: unknown;
}

/** Converts a contract event into the webhook event shape delivered off-chain. */
export function toWebhookEvent(event: ContractEvent): WebhookEvent {
  const type = toWebhookEventType(event);
  if (type === 'merchant_limit_approaching') {
    return {
      type,
      eventId: event.id,
      contractId: event.contractId,
      ledger: event.ledger,
      payload: getMerchantLimitApproachingPayload(event) ?? event.value,
    };
  }
  return {
    type,
    eventId: event.id,
    contractId: event.contractId,
    ledger: event.ledger,
    payload: event.value,
  };
}

/**
 * Polls contract events and forwards them as webhook events. Escrow expiry
 * warnings are surfaced with type `escrow_expiry_warning` so consumers can
 * release funds proactively before auto-cancellation.
 */
export function pollWebhookEvents(
  options: EventPollerOptions,
  intervalMs: number,
  callback: (events: WebhookEvent[]) => void,
): () => void {
  return pollContractEvents(options, intervalMs, (events) => {
    callback(events.map(toWebhookEvent));
  });
}
