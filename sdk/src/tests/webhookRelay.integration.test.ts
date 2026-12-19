import { describe, it, expect, beforeAll, afterAll, beforeEach } from 'vitest';
import { createServer, Server, IncomingMessage, ServerResponse } from 'http';
import { execSync } from 'child_process';
import { AddressInfo } from 'net';
import { randomUUID } from 'crypto';
import { verifyWebhookSignature } from '../webhookSignature';

const COMPOSE_FILE = 'docker-compose.test.yml';
const RELAY_SERVICE = 'webhook-relay';
const RELAY_PORT = Number(process.env.WEBHOOK_RELAY_PORT ?? 8787);
const RELAY_BASE_URL = process.env.WEBHOOK_RELAY_URL ?? `http://127.0.0.1:${RELAY_PORT}`;
const RELAY_HEALTH_URL = `${RELAY_BASE_URL}/health`;
const RELAY_DLQ_URL = `${RELAY_BASE_URL}/dlq`;
const WEBHOOK_SECRET = process.env.WEBHOOK_RELAY_SECRET ?? 'test-webhook-secret';

const HEALTH_POLL_INTERVAL_MS = 500;
const HEALTH_TIMEOUT_MS = 60_000;
const DELIVERY_TIMEOUT_MS = 30_000;
const RETRY_TIMEOUT_MS = 45_000;
const DLQ_TIMEOUT_MS = 60_000;

interface CapturedRequest {
  method: string;
  url: string;
  headers: Record<string, string | string[] | undefined>;
  rawBody: string;
  receivedAt: number;
}

type ResponseHandler = (req: CapturedRequest, attempt: number) => number;

class TestWebhookServer {
  private server: Server | null = null;
  private port = 0;
  public captured: CapturedRequest[] = [];
  private handler: ResponseHandler = () => 200;

  setHandler(handler: ResponseHandler): void {
    this.handler = handler;
  }

  reset(): void {
    this.captured = [];
    this.handler = () => 200;
  }

  get url(): string {
    return `http://127.0.0.1:${this.port}`;
  }

  async start(): Promise<void> {
    if (this.server) return;
    this.server = createServer((req: IncomingMessage, res: ServerResponse) => {
      const chunks: Buffer[] = [];
      req.on('data', (chunk: Buffer) => chunks.push(chunk));
      req.on('end', () => {
        const rawBody = Buffer.concat(chunks).toString('utf8');
        const captured: CapturedRequest = {
          method: req.method ?? 'POST',
          url: req.url ?? '/',
          headers: req.headers,
          rawBody,
          receivedAt: Date.now(),
        };
        this.captured.push(captured);
        const attempt = this.captured.length;
        let status = 200;
        try {
          status = this.handler(captured, attempt);
        } catch {
          status = 500;
        }
        res.statusCode = status;
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify({ ok: status >= 200 && status < 300 }));
      });
    });

    await new Promise<void>((resolve, reject) => {
      this.server!.once('error', reject);
      this.server!.listen(0, '127.0.0.1', () => {
        const address = this.server!.address() as AddressInfo;
        this.port = address.port;
        resolve();
      });
    });
  }

  async stop(): Promise<void> {
    if (!this.server) return;
    const server = this.server;
    this.server = null;
    await new Promise<void>((resolve) => {
      server.close(() => resolve());
    });
  }
}

async function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function isRelayHealthy(): Promise<boolean> {
  try {
    const res = await fetch(RELAY_HEALTH_URL, { method: 'GET' });
    return res.ok;
  } catch {
    return false;
  }
}

async function waitForRelayHealthy(timeoutMs: number): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await isRelayHealthy()) return;
    await sleep(HEALTH_POLL_INTERVAL_MS);
  }
  throw new Error(`webhook-relay did not become healthy at ${RELAY_HEALTH_URL} within ${timeoutMs}ms`);
}

function startRelayViaCompose(): void {
  execSync(`docker compose -f ${COMPOSE_FILE} up -d ${RELAY_SERVICE}`, {
    stdio: 'inherit',
    env: { ...process.env },
  });
}

function stopRelayViaCompose(): void {
  try {
    execSync(`docker compose -f ${COMPOSE_FILE} down`, {
      stdio: 'inherit',
      env: { ...process.env },
    });
  } catch (err) {
    // eslint-disable-next-line no-console
    console.warn('Failed to stop webhook-relay via docker compose:', err);
  }
}

async function waitFor<T>(
  predicate: () => boolean | Promise<boolean>,
  timeoutMs: number,
  intervalMs = 200,
  description = 'condition',
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await sleep(intervalMs);
  }
  throw new Error(`Timed out after ${timeoutMs}ms waiting for ${description}`);
}

/**
 * Emits a contract event through the relay's ingest endpoint. The relay is
 * expected to forward the event to registered webhook subscribers.
 */
async function emitContractEvent(eventId: string, payload: Record<string, unknown>): Promise<void> {
  const res = await fetch(`${RELAY_BASE_URL}/events`, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'x-lumenflow-event-id': eventId,
    },
    body: JSON.stringify({
      id: eventId,
      type: 'contract.event',
      timestamp: new Date().toISOString(),
      data: payload,
    }),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Failed to emit contract event ${eventId}: ${res.status} ${text}`);
  }
}

/**
 * Registers the test HTTP server as a webhook subscriber for the relay.
 */
async function registerSubscriber(callbackUrl: string): Promise<void> {
  const res = await fetch(`${RELAY_BASE_URL}/subscribers`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      url: callbackUrl,
      secret: WEBHOOK_SECRET,
      events: ['contract.event'],
    }),
  });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Failed to register subscriber ${callbackUrl}: ${res.status} ${text}`);
  }
}

async function fetchDlqEntries(): Promise<Array<Record<string, unknown>>> {
  const res = await fetch(RELAY_DLQ_URL, { method: 'GET' });
  if (!res.ok) {
    const text = await res.text().catch(() => '');
    throw new Error(`Failed to fetch DLQ: ${res.status} ${text}`);
  }
  const body = (await res.json()) as unknown;
  if (Array.isArray(body)) return body as Array<Record<string, unknown>>;
  if (body && typeof body === 'object' && Array.isArray((body as { entries?: unknown }).entries)) {
    return (body as { entries: Array<Record<string, unknown>> }).entries;
  }
  return [];
}

describe('webhookRelay integration', () => {
  const webhookServer = new TestWebhookServer();
  let relayStartedByTest = false;

  beforeAll(async () => {
    await webhookServer.start();

    if (await isRelayHealthy()) {
      relayStartedByTest = false;
    } else {
      startRelayViaCompose();
      relayStartedByTest = true;
    }

    await waitForRelayHealthy(HEALTH_TIMEOUT_MS);
    await registerSubscriber(webhookServer.url);
  }, HEALTH_TIMEOUT_MS + 30_000);

  afterAll(async () => {
    await webhookServer.stop();
    if (relayStartedByTest) {
      stopRelayViaCompose();
    }
  }, 60_000);

  beforeEach(() => {
    webhookServer.reset();
  });

  it('delivers a contract event to the test endpoint with a valid HMAC signature', async () => {
    const eventId = `evt-success-${randomUUID()}`;
    await emitContractEvent(eventId, { contractId: 'contract-1', amount: 100 });

    await waitFor(
      () => webhookServer.captured.some((r) => r.rawBody.includes(eventId)),
      DELIVERY_TIMEOUT_MS,
      200,
      `delivery of event ${eventId}`,
    );

    const delivery = webhookServer.captured.find((r) => r.rawBody.includes(eventId));
    expect(delivery).toBeDefined();

    const signatureHeader = delivery!.headers['x-lumenflow-signature'];
    const signature = Array.isArray(signatureHeader) ? signatureHeader[0] : signatureHeader;
    expect(signature).toBeTruthy();

    const isValid = verifyWebhookSignature(delivery!.rawBody, signature as string, WEBHOOK_SECRET);
    expect(isValid).toBe(true);
  }, DELIVERY_TIMEOUT_MS + 10_000);

  it('retries delivery after the first failure and succeeds on the second attempt', async () => {
    const eventId = `evt-retry-${randomUUID()}`;
    webhookServer.setHandler((req, attempt) => {
      if (!req.rawBody.includes(eventId)) return 200;
      return attempt === 1 ? 503 : 200;
    });

    await emitContractEvent(eventId, { contractId: 'contract-2', amount: 200 });

    await waitFor(
      () => webhookServer.captured.filter((r) => r.rawBody.includes(eventId)).length >= 2,
      RETRY_TIMEOUT_MS,
      250,
      `retry delivery of event ${eventId}`,
    );

    const attempts = webhookServer.captured.filter((r) => r.rawBody.includes(eventId));
    expect(attempts.length).toBe(2);

    // Second attempt should carry a valid signature as well.
    const second = attempts[1];
    const signatureHeader = second.headers['x-lumenflow-signature'];
    const signature = Array.isArray(signatureHeader) ? signatureHeader[0] : signatureHeader;
    expect(signature).toBeTruthy();
    expect(verifyWebhookSignature(second.rawBody, signature as string, WEBHOOK_SECRET)).toBe(true);
  }, RETRY_TIMEOUT_MS + 15_000);

  it('dead-letters an event after five failed delivery attempts', async () => {
    const eventId = `evt-dlq-${randomUUID()}`;
    webhookServer.setHandler((req) => {
      if (!req.rawBody.includes(eventId)) return 200;
      return 503;
    });

    await emitContractEvent(eventId, { contractId: 'contract-3', amount: 300 });

    await waitFor(
      () => webhookServer.captured.filter((r) => r.rawBody.includes(eventId)).length >= 5,
      DLQ_TIMEOUT_MS,
      250,
      `five delivery attempts for event ${eventId}`,
    );

    const attempts = webhookServer.captured.filter((r) => r.rawBody.includes(eventId));
    expect(attempts.length).toBe(5);

    await waitFor(
      async () => {
        const entries = await fetchDlqEntries();
        return entries.some((entry) => JSON.stringify(entry).includes(eventId));
      },
      DLQ_TIMEOUT_MS,
      500,
      `event ${eventId} to appear in DLQ`,
    );

    const entries = await fetchDlqEntries();
    const dlqEntry = entries.find((entry) => JSON.stringify(entry).includes(eventId));
    expect(dlqEntry).toBeDefined();
  }, DLQ_TIMEOUT_MS + 20_000);
});