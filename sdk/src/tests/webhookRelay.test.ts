/**
 * Integration tests for webhook retry and deduplication (issue #877).
 *
 * These exercise the {@link WebhookRelay} against a stubbed downstream webhook
 * that can be scripted to return success, transient errors, permanent errors or
 * to throw network failures. Backoff sleeps are stubbed so the suite runs
 * without real timers.
 *
 * Covered:
 *   - normal path: an event is delivered exactly once
 *   - deduplication: Horizon replays / RPC re-polls do not double-deliver
 *   - deduplication across relay instances sharing a store
 *   - retry: transient 5xx / 429 / network failure recovers and delivers
 *   - retry budget exhaustion: WebhookDeliveryError, key NOT recorded, redelivery works
 *   - fail-fast: non-retryable 4xx (401/422) does not retry and does not record the key
 *   - boundary: event with no idempotency key is rejected
 *   - ordering: relayBatch stops at the first hard failure so the cursor can be saved
 */

import {
  WebhookRelay,
  WebhookDeliveryError,
  MemoryDedupeStore,
  RelayEvent,
  idempotencyKey,
} from '../webhookRelay';
import { Logger, LogLevel } from '../logging';
import { redact } from '../logRedaction';
import { redactLogData } from '../security/logRedaction';
import {
  generateKeyPair,
  encryptForMerchant,
  decryptForMerchant,
  EncryptedEnvelope,
} from '../security/dataEncryption';

const noSleep = () => Promise.resolve();

function event(overrides: Partial<RelayEvent> = {}): RelayEvent {
  return {
    pagingToken: 'token-1',
    id: 'evt-1',
    type: 'payment_processed',
    topic: ['lumenflow', 'payment_processed', 'GMERCHANT'],
    value: { order_id: 'ORDER-1', amount: 1000 },
    ledger: 42,
    ...overrides,
  };
}

/** A scripted downstream webhook. Each call consumes the next script entry;
 *  once the script is exhausted the `tail` behaviour repeats. */
function scriptedWebhook(
  script: Array<number | 'throw'>,
  tail: number | 'throw' = 200,
) {
  const calls: RelayEvent[] = [];
  let i = 0;
  const fn = jest.fn(async (e: RelayEvent) => {
    calls.push(e);
    const step = i < script.length ? script[i++] : tail;
    if (step === 'throw') throw new Error('ECONNRESET: socket hang up');
    return { status: step };
  });
  return { fn, calls };
}

describe('WebhookRelay — normal path', () => {
  it('delivers an event exactly once and records its key', async () => {
    const { fn } = scriptedWebhook([], 200);
    const store = new MemoryDedupeStore();
    const relay = new WebhookRelay({ deliver: fn, store, sleep: noSleep });

    const outcome = await relay.relay(event());

    expect(outcome).toEqual({ status: 'delivered', key: 'token-1', attempts: 1 });
    expect(fn).toHaveBeenCalledTimes(1);
    expect(store.has('token-1')).toBe(true);
  });

  it('falls back to the event id when no paging token is present', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const outcome = await relay.relay(event({ pagingToken: undefined, id: 'evt-99' }));

    expect(outcome.key).toBe('evt-99');
    expect(idempotencyKey(event({ pagingToken: undefined, id: 'evt-99' }))).toBe('evt-99');
  });
});

describe('WebhookRelay — deduplication', () => {
  it('drops a replayed event without calling the webhook again', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const first = await relay.relay(event());
    const replay = await relay.relay(event()); // same paging token
    const replay2 = await relay.relay(event());

    expect(first.status).toBe('delivered');
    expect(replay).toEqual({ status: 'duplicate', key: 'token-1', attempts: 0 });
    expect(replay2.status).toBe('duplicate');
    expect(fn).toHaveBeenCalledTimes(1);
  });

  it('deduplicates across relay instances that share a store', async () => {
    const store = new MemoryDedupeStore();
    const a = scriptedWebhook([], 200);
    const b = scriptedWebhook([], 200);

    await new WebhookRelay({ deliver: a.fn, store, sleep: noSleep }).relay(event());
    // Simulate a process restart: a fresh relay, same persistent store.
    const out = await new WebhookRelay({ deliver: b.fn, store, sleep: noSleep }).relay(event());

    expect(out.status).toBe('duplicate');
    expect(b.fn).not.toHaveBeenCalled();
    expect(store.size).toBe(1);
  });

  it('treats distinct paging tokens as distinct events', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await relay.relay(event({ pagingToken: 'token-1' }));
    await relay.relay(event({ pagingToken: 'token-2' }));

    expect(fn).toHaveBeenCalledTimes(2);
  });
});

describe('WebhookRelay — retry on transient failures', () => {
  it('retries a 503 then succeeds', async () => {
    const { fn } = scriptedWebhook([503, 503], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const outcome = await relay.relay(event());

    expect(outcome).toEqual({ status: 'delivered', key: 'token-1', attempts: 3 });
    expect(fn).toHaveBeenCalledTimes(3);
  });

  it('retries HTTP 429 (rate limited)', async () => {
    const { fn } = scriptedWebhook([429], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const outcome = await relay.relay(event());
    expect(outcome.attempts).toBe(2);
  });

  it('retries a thrown network error', async () => {
    const { fn } = scriptedWebhook(['throw', 'throw'], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const outcome = await relay.relay(event());
    expect(outcome.status).toBe('delivered');
    expect(fn).toHaveBeenCalledTimes(3);
  });

  it('applies exponential backoff between attempts', async () => {
    const delays: number[] = [];
    const { fn } = scriptedWebhook([503, 503], 200);
    const relay = new WebhookRelay({
      deliver: fn,
      baseDelayMs: 100,
      sleep: async (ms) => {
        delays.push(ms);
      },
    });

    await relay.relay(event());
    expect(delays).toEqual([100, 200]);
  });

  it('caps the backoff at maxDelayMs', async () => {
    const delays: number[] = [];
    const { fn } = scriptedWebhook([503, 503, 503, 503, 503], 200);
    const relay = new WebhookRelay({
      deliver: fn,
      maxAttempts: 6,
      baseDelayMs: 1000,
      maxDelayMs: 3000,
      sleep: async (ms) => {
        delays.push(ms);
      },
    });

    await relay.relay(event());
    expect(delays).toEqual([1000, 2000, 3000, 3000, 3000]);
  });
});

describe('WebhookRelay — retry budget exhaustion', () => {
  it('throws WebhookDeliveryError and does NOT record the key', async () => {
    const { fn } = scriptedWebhook([], 503); // always 503
    const store = new MemoryDedupeStore();
    const relay = new WebhookRelay({ deliver: fn, store, maxAttempts: 3, sleep: noSleep });

    await expect(relay.relay(event())).rejects.toBeInstanceOf(WebhookDeliveryError);
    expect(fn).toHaveBeenCalledTimes(3);
    expect(store.has('token-1')).toBe(false);
  });

  it('redelivers the event on a later poll once the webhook recovers', async () => {
    const store = new MemoryDedupeStore();
    const down = scriptedWebhook([], 503);
    const up = scriptedWebhook([], 200);

    await expect(
      new WebhookRelay({ deliver: down.fn, store, maxAttempts: 2, sleep: noSleep }).relay(event()),
    ).rejects.toBeInstanceOf(WebhookDeliveryError);

    // Next poll cycle: webhook is healthy again.
    const outcome = await new WebhookRelay({ deliver: up.fn, store, sleep: noSleep }).relay(event());

    expect(outcome.status).toBe('delivered');
    expect(up.fn).toHaveBeenCalledTimes(1);
    expect(store.has('token-1')).toBe(true);
  });

  it('exposes attempt count and last status on the error', async () => {
    const { fn } = scriptedWebhook([], 502);
    const relay = new WebhookRelay({ deliver: fn, maxAttempts: 3, sleep: noSleep });

    try {
      await relay.relay(event());
      throw new Error('expected WebhookDeliveryError');
    } catch (err) {
      expect(err).toBeInstanceOf(WebhookDeliveryError);
      const e = err as WebhookDeliveryError;
      expect(e.attempts).toBe(3);
      expect(e.lastStatus).toBe(502);
      expect(e.event.pagingToken).toBe('token-1');
    }
  });
});

describe('WebhookRelay — fail fast on non-retryable responses', () => {
  it('does not retry a 401 and does not record the key', async () => {
    const { fn } = scriptedWebhook([], 401);
    const store = new MemoryDedupeStore();
    const relay = new WebhookRelay({ deliver: fn, store, sleep: noSleep });

    await expect(relay.relay(event())).rejects.toMatchObject({
      name: 'WebhookDeliveryError',
      lastStatus: 401,
      attempts: 1,
    });
    expect(fn).toHaveBeenCalledTimes(1);
    expect(store.has('token-1')).toBe(false);
  });

  it('does not retry a 422 (permanent validation failure)', async () => {
    const { fn } = scriptedWebhook([], 422);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(relay.relay(event())).rejects.toBeInstanceOf(WebhookDeliveryError);
    expect(fn).toHaveBeenCalledTimes(1);
  });
});

describe('WebhookRelay — boundary conditions', () => {
  it('rejects an event with no paging token and no id', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(relay.relay(event({ pagingToken: undefined, id: undefined }))).rejects.toBeInstanceOf(
      TypeError,
    );
    expect(fn).not.toHaveBeenCalled();
    expect(idempotencyKey({})).toBeNull();
  });
});

/** Captures structured log lines emitted by the relay. */
function captureLogger() {
  const lines: Array<Record<string, unknown>> = [];
  const logger: Logger = {
    log: (line) => {
      lines.push(line as unknown as Record<string, unknown>);
    },
  };
  return { logger, lines };
}

describe('WebhookRelay — structured logging', () => {
  it('emits a JSON log line with level, correlationId, operation and duration_ms', async () => {
    const { fn } = scriptedWebhook([], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger });

    await relay.relay(event(), { correlationId: 'corr-123' });

    expect(lines).toHaveLength(1);
    const line = lines[0];
    expect(line.level).toBe('info');
    expect(line.correlationId).toBe('corr-123');
    expect(line.operation).toBe('webhook.relay');
    expect(typeof line.duration_ms).toBe('number');
    expect(line.duration_ms as number).toBeGreaterThanOrEqual(0);
    // The line must be JSON-serialisable.
    expect(() => JSON.stringify(line)).not.toThrow();
  });

  it('auto-generates a UUID v4 correlation ID when the caller does not supply one', async () => {
    const { fn } = scriptedWebhook([], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger });

    await relay.relay(event());

    const uuidV4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
    expect(lines[0].correlationId).toMatch(uuidV4);
  });

  it('propagates the correlation ID across every attempt of a retried delivery', async () => {
    const { fn } = scriptedWebhook([503, 503], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger });

    await relay.relay(event(), { correlationId: 'corr-retry' });

    expect(lines.length).toBeGreaterThanOrEqual(1);
    for (const line of lines) {
      expect(line.correlationId).toBe('corr-retry');
    }
  });

  it('logs at the configured level', async () => {
    const { fn } = scriptedWebhook([], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger, logLevel: LogLevel.DEBUG });

    await relay.relay(event(), { correlationId: 'corr-debug' });

    expect(lines.length).toBeGreaterThanOrEqual(1);
    expect(lines[0].level).toBe('debug');
  });

  it('redacts sensitive fields in logged payloads', async () => {
    const { fn } = scriptedWebhook([], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger });

    await relay.relay(
      event({
        value: {
          order_id: 'ORDER-1',
          private_key: 'SABCDEFGHIJKLMNOPQRSTUVWXYZ234567',
          secret: 'super-secret',
        },
      }),
      { correlationId: 'corr-redact' },
    );

    const serialised = JSON.stringify(lines);
    expect(serialised).not.toContain('SABCDEFGHIJKLMNOPQRSTUVWXYZ234567');
    expect(serialised).not.toContain('super-secret');
    expect(serialised).toContain('[REDACTED]');
  });

  it('uses logRedaction to redact raw payloads before logging', () => {
    const redacted = redactLogData({
      private_key: 'SABCDEFGHIJKLMNOPQRSTUVWXYZ234567',
      payload: { amount: 1000 },
    }) as Record<string, unknown>;

    expect(redacted.private_key).toBe('[REDACTED]');
    expect(JSON.stringify(redacted)).not.toContain('SABCDEFGHIJKLMNOPQRSTUVWXYZ234567');
  });

  it('redacts all sensitive fields (privateKey, secret, signature, authorization, password) in log output', async () => {
    const { fn } = scriptedWebhook([], 200);
    const { logger, lines } = captureLogger();
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep, logger });

    const secrets = {
      privateKey: 'SABCDEFGHIJKLMNOPQRSTUVWXYZ234567',
      secret: 'super-secret-value',
      signature: 'sig-abcdef123456',
      authorization: 'Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig',
      password: 'hunter2-password',
    };

    await relay.relay(
      event({
        value: {
          order_id: 'ORDER-1',
          ...secrets,
        },
      }),
      { correlationId: 'corr-redact-all' },
    );

    const serialised = JSON.stringify(lines);
    for (const raw of Object.values(secrets)) {
      expect(serialised).not.toContain(raw);
    }
    expect(serialised).toContain('[REDACTED]');
  });
});

describe('WebhookRelay — ordered batch delivery', () => {
  it('delivers a batch in order and returns per-event outcomes', async () => {
    const { fn, calls } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const outcomes = await relay.relayBatch([
      event({ pagingToken: 't1' }),
      event({ pagingToken: 't2' }),
      event({ pagingToken: 't1' }), // replay mid-batch
      event({ pagingToken: 't3' }),
    ]);

    expect(outcomes.map((o) => o.status)).toEqual(['delivered', 'delivered', 'duplicate', 'delivered']);
    expect(calls.map((c) => c.pagingToken)).toEqual(['t1', 't2', 't3']);
  });

  it('stops at the first hard failure so the caller can persist the cursor', async () => {
    const fn = jest.fn(async (e: RelayEvent) => {
      if (e.pagingToken === 't2') return { status: 401 };
      return { status: 200 };
    });
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const batch = [event({ pagingToken: 't1' }), event({ pagingToken: 't2' }), event({ pagingToken: 't3' })];

    await expect(relay.relayBatch(batch)).rejects.toBeInstanceOf(WebhookDeliveryError);
    // t1 delivered, t2 failed hard, t3 never attempted.
    expect(fn).toHaveBeenCalledTimes(2);
  });
});

describe('WebhookRelay — optional CSRF token propagation', () => {
  it('passes the CSRF token to the deliver callback when csrf is configured', async () => {
    const seen: Array<{ event: RelayEvent; headers?: Record<string, string> }> = [];
    const deliver = jest.fn(
      async (e: RelayEvent, headers?: Record<string, string>) => {
        seen.push({ event: e, headers });
        return { status: 200 };
      },
    );
    const relay = new WebhookRelay({
      deliver,
      sleep: noSleep,
      csrf: { token: 'csrf-token-abc', headerName: 'x-csrf-token' },
    });

    const outcome = await relay.relay(event());

    expect(outcome.status).toBe('delivered');
    expect(deliver).toHaveBeenCalledTimes(1);
    expect(seen).toHaveLength(1);
    expect(seen[0].headers).toBeDefined();
    expect(seen[0].headers?.['x-csrf-token']).toBe('csrf-token-abc');
  });

  it('uses the default CSRF header name when none is supplied', async () => {
    const seen: Array<Record<string, string> | undefined> = [];
    const deliver = jest.fn(async (_e: RelayEvent, headers?: Record<string, string>) => {
      seen.push(headers);
      return { status: 200 };
    });
    const relay = new WebhookRelay({
      deliver,
      sleep: noSleep,
      csrf: { token: 'csrf-token-xyz' },
    });

    await relay.relay(event());

    expect(seen).toHaveLength(1);
    expect(seen[0]?.['x-csrf-token']).toBe('csrf-token-xyz');
  });

  it('preserves existing behavior when csrf is omitted', async () => {
    const seen: Array<Record<string, string> | undefined> = [];
    const deliver = jest.fn(async (_e: RelayEvent, headers?: Record<string, string>) => {
      seen.push(headers);
      return { status: 200 };
    });
    const relay = new WebhookRelay({ deliver, sleep: noSleep });

    const outcome = await relay.relay(event());

    expect(outcome).toEqual({ status: 'delivered', key: 'token-1', attempts: 1 });
    expect(deliver).toHaveBeenCalledTimes(1);
    expect(seen).toHaveLength(1);
    // No CSRF header injected when the option is not configured.
    expect(seen[0]?.['x-csrf-token']).toBeUndefined();
  });

  it('propagates the CSRF token on every attempt during a retry', async () => {
    const headersPerCall: Array<Record<string, string> | undefined> = [];
    let i = 0;
    const deliver = jest.fn(async (_e: RelayEvent, headers?: Record<string, string>) => {
      headersPerCall.push(headers);
      const status = i++ < 2 ? 503 : 200;
      return { status };
    });
    const relay = new WebhookRelay({
      deliver,
      sleep: noSleep,
      csrf: { token: 'csrf-token-retry', headerName: 'x-csrf-token' },
    });

    const outcome = await relay.relay(event());

    expect(outcome.attempts).toBe(3);
    expect(headersPerCall).toHaveLength(3);
    for (const headers of headersPerCall) {
      expect(headers?.['x-csrf-token']).toBe('csrf-token-retry');
    }
  });
});

describe('WebhookRelay — PII field-level encryption', () => {
  const PAYER = 'GPAYERADDRESS1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ';
  const MEMO = 'invoice-42-private-memo';

  function piiEvent(overrides: Partial<RelayEvent> = {}): RelayEvent {
    return event({
      value: {
        order_id: 'ORDER-1',
        amount: 1000,
        payer_address: PAYER,
        memo: MEMO,
        internal_debug: 'not-relevant-to-event',
      },
      ...overrides,
    });
  }

  it('encrypts PII fields and minimizes non-relevant fields before delivery', async () => {
    const merchant = generateKeyPair();
    const { fn, calls } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({
      deliver: fn,
      sleep: noSleep,
      encryption: { merchantPublicKey: merchant.publicKey },
    });

    const outcome = await relay.relay(piiEvent());

    expect(outcome.status).toBe('delivered');
    expect(calls).toHaveLength(1);

    const delivered = calls[0].value as Record<string, unknown>;
    const serialised = JSON.stringify(delivered);
    expect(serialised).not.toContain(PAYER);
    expect(serialised).not.toContain(MEMO);
    expect(delivered.payer_address).toBeDefined();
    expect(delivered.memo).toBeDefined();
    expect((delivered.payer_address as EncryptedEnvelope).ciphertext).toBeDefined();
    expect((delivered.memo as EncryptedEnvelope).ciphertext).toBeDefined();
    // Field minimization removes fields not relevant to the event type.
    expect(delivered.internal_debug).toBeUndefined();
    // Non-PII relevant fields remain in plaintext.
    expect(delivered.order_id).toBe('ORDER-1');
    expect(delivered.amount).toBe(1000);
  });

  it('allows the merchant to decrypt PII with their private key', async () => {
    const merchant = generateKeyPair();
    const { fn, calls } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({
      deliver: fn,
      sleep: noSleep,
      encryption: { merchantPublicKey: merchant.publicKey },
    });

    await relay.relay(piiEvent());

    const delivered = calls[0].value as Record<string, unknown>;
    expect(decryptForMerchant(delivered.payer_address as EncryptedEnvelope, merchant.privateKey)).toBe(
      PAYER,
    );
    expect(decryptForMerchant(delivered.memo as EncryptedEnvelope, merchant.privateKey)).toBe(MEMO);
  });

  it('round-trips encrypt → deliver → decrypt → verify', async () => {
    const merchant = generateKeyPair();
    const received: RelayEvent[] = [];
    const deliver = jest.fn(async (e: RelayEvent) => {
      received.push(e);
      return { status: 200 };
    });
    const relay = new WebhookRelay({
      deliver,
      sleep: noSleep,
      encryption: { merchantPublicKey: merchant.publicKey },
    });

    await relay.relay(piiEvent());

    expect(received).toHaveLength(1);
    const payload = received[0].value as Record<string, unknown>;
    const decryptedPayer = decryptForMerchant(
      payload.payer_address as EncryptedEnvelope,
      merchant.privateKey,
    );
    const decryptedMemo = decryptForMerchant(payload.memo as EncryptedEnvelope, merchant.privateKey);

    expect(decryptedPayer).toBe(PAYER);
    expect(decryptedMemo).toBe(MEMO);
    // The envelope must not be decryptable with a different merchant key.
    const other = generateKeyPair();
    expect(() =>
      decryptForMerchant(payload.payer_address as EncryptedEnvelope, other.privateKey),
    ).toThrow();
  });

  it('leaves payloads untouched when no merchant public key is configured', async () => {
    const { fn, calls } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await relay.relay(piiEvent());

    const delivered = calls[0].value as Record<string, unknown>;
    expect(delivered.payer_address).toBe(PAYER);
    expect(delivered.memo).toBe(MEMO);
  });

  it('produces envelopes compatible with encryptForMerchant', async () => {
    const merchant = generateKeyPair();
    const envelope = encryptForMerchant(PAYER, merchant.publicKey);
    expect(decryptForMerchant(envelope, merchant.privateKey)).toBe(PAYER);
  });
});

describe('WebhookRelay — idempotent event replay (issue #1638)', () => {
  const HOUR = 60 * 60 * 1000;
  const TEN_MINUTES = 10 * 60 * 1000;

  function replayEvent(pagingToken: string, timestamp: number): RelayEvent {
    return event({
      pagingToken,
      id: `evt-${pagingToken}`,
      timestamp,
    });
  }

  it('rejects a replay request without an API key', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: undefined,
        from: 1_000_000,
        to: 1_000_000 + HOUR,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 401 });
    expect(fn).not.toHaveBeenCalled();
  });

  it('rejects a replay request with an invalid API key', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({
      deliver: fn,
      sleep: noSleep,
      authenticate: (merchantId, apiKey) => merchantId === 'GMERCHANT' && apiKey === 'valid-key',
    });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: 'wrong-key',
        from: 1_000_000,
        to: 1_000_000 + HOUR,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 401 });
    expect(fn).not.toHaveBeenCalled();
  });

  it('rejects a replay request with missing from/to parameters', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: 'valid-key',
        from: undefined,
        to: 1_000_000 + HOUR,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 400 });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: 'valid-key',
        from: 1_000_000,
        to: undefined,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 400 });
  });

  it('rejects a replay window where from is after to', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: 'valid-key',
        from: 2_000_000,
        to: 1_000_000,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 400 });
  });

  it('rejects a replay window larger than 72 hours', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    await expect(
      relay.replay({
        merchantId: 'GMERCHANT',
        apiKey: 'valid-key',
        from: 1_000_000,
        to: 1_000_000 + 72 * HOUR + 1,
        events: [],
      }),
    ).rejects.toMatchObject({ status: 400 });
  });

  it('accepts a replay window of exactly 72 hours', async () => {
    const { fn } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const result = await relay.replay({
      merchantId: 'GMERCHANT',
      apiKey: 'valid-key',
      from: 1_000_000,
      to: 1_000_000 + 72 * HOUR,
      events: [],
    });

    expect(result.replayed).toBe(0);
  });

  it('replays events in chronological order', async () => {
    const { fn, calls } = scriptedWebhook([], 200);
    const relay = new WebhookRelay({ deliver: fn, sleep: noSleep });

    const result = await relay.replay({
      merchantId: 'GMERCHANT',
      apiKey: 'valid-key',
      from: 1_000_000,
      to: 1_000_000 + HOUR,
      events: [
        replayEvent('t3', 1_000_000 + 3000),
        replayEvent('t1', 1_000_000 + 1000),
        replayEvent('t2', 1_000_000 + 2000),
      ],
    });

    expect(result.replayed).toBe(3);
    expect(calls.map((c) => c.pagingToken)).toEqual(['t1', 't2', 't3']);
  });

  it('deduplicates replayed events against already-delivered event IDs', async () => {
    const { fn, calls } = scriptedWebhook([], 200);
    const store = new MemoryDedupeStore();
    const relay = new WebhookRelay({ deliver: fn, store, sleep: noSleep });

    // t1 was already delivered before the replay.
    await relay.relay(replayEvent('t1', 1_000_000 + 1000));

    const result = await relay.replay({
      merchantId: 'GMERCHANT',
      apiKey: 'valid-key',
      from: 1_000_000,
      to: 1_000_000 + HOUR,
      events: [
        replayEvent('t1', 1_000_000 + 1000),
        replayEvent('t2', 1_000_000 + 2000),
      ],
    });

    expect(result.replayed).toBe(1);
    expect(result.skipped).toBe(1);
    expect(calls.map((c) => c.pagingToken)).toEqual(['t1', 't2']);
  });

  it('rate limits to one replay request per merchant per 10 minutes', async () => {
    const { fn } = scriptedWebhook([], 200);
    let now = 10_000_000;
    const relay = new WebhookRelay({
      deliver: fn,
      sleep: noSleep,
      now: () => now,
    });

    const request = {
      merchantId: 'GMERCHANT',
      apiKey: 'valid-key',
      from: 1_000_000,
      to: 1_000_000 + HOUR,
      events: [],
    };

    await relay.replay(request);

    // Second request within 10 minutes is rejected with 429.
    now += TEN_MINUTES - 1;
    await expect(relay.replay(request)).rejects.toMatchObject({ status: 429 });

    // After the window elapses, the request is allowed again.
    now += 1;
    await expect(relay.replay(request)).resolves.toMatchObject({ replayed: 0 });
  });

  it('rate limits per merchant independently', async () => {
    const { fn } = scriptedWebhook([], 200);
    let now = 10_000_000;
    const relay = new WebhookRelay({
      deliver: fn,
      sleep: noSleep,
      now: () => now,
    });

    const base = { apiKey: 'valid-key', from: 1_000_000, to: 1_000_000 + HOUR, events: [] };

    await relay.replay({ ...base, merchantId: 'GMERCHANT_A' });
    await expect(relay.replay({ ...base, merchantId: 'GMERCHANT_B' })).resolves.toMatchObject({
      replayed: 0,
  });
});
