import crypto from 'crypto';
import type { Request, Response } from 'express';
import {
  verifyWebhookSignature,
  withIdempotency,
  WebhookRetryQueue,
} from '@lumenflow/sdk';
import { ReplayGuard } from './webhookSignature';

/**
 * LumenFlow webhook handler for the Shopify app.
 *
 * Responsibilities:
 *  - Capture the raw request body (required for signature verification).
 *  - Verify the `x-lumenflow-signature` header and guard against replays.
 *  - Enforce idempotency so duplicate deliveries are acknowledged without reprocessing.
 *  - On `payment_processed`, update the mapped Shopify order via the Admin API.
 *  - Retry transient Shopify Admin API failures using the SDK's WebhookRetryQueue.
 */

export interface ShopifyOrderMapping {
  /** LumenFlow order ID -> Shopify order ID (GID or numeric). */
  getShopifyOrderId(lumenflowOrderId: string): Promise<string | null>;
  /** Persist the mapping once a Shopify order is created/associated. */
  setShopifyOrderId?(lumenflowOrderId: string, shopifyOrderId: string): Promise<void>;
}

export interface ShopifyAdminClient {
  /** Mark the Shopify order as paid (financial_status = paid). */
  markOrderPaid(shopifyOrderId: string): Promise<void>;
  /** Optionally create a fulfillment for the order. */
  createFulfillment?(shopifyOrderId: string): Promise<void>;
}

export interface WebhookHandlerOptions {
  /** Shared secret used to verify the LumenFlow webhook signature. */
  webhookSecret: string;
  /** Mapping between LumenFlow order IDs and Shopify order IDs. */
  orderMapping: ShopifyOrderMapping;
  /** Shopify Admin API client. */
  shopifyAdmin: ShopifyAdminClient;
  /** Optional replay guard; a default in-memory guard is created if omitted. */
  replayGuard?: ReplayGuard;
  /** Optional retry queue; a default queue is created if omitted. */
  retryQueue?: WebhookRetryQueue;
  /** Whether to create a fulfillment after marking the order paid. Defaults to false. */
  createFulfillment?: boolean;
  /** Optional logger. */
  logger?: Pick<Console, 'info' | 'warn' | 'error'>;
}

interface LumenFlowWebhookEvent {
  id?: string;
  type?: string;
  paging_token?: string;
  order_id?: string;
  data?: {
    order_id?: string;
    status?: string;
  };
  [key: string]: unknown;
}

const SIGNATURE_HEADER = 'x-lumenflow-signature';

/**
 * Extract the raw body from the request. Supports the common patterns used to
 * capture raw bodies (express.raw / body-parser verify hook / Buffer body).
 */
function getRawBody(req: Request): Buffer | string | null {
  const anyReq = req as Request & {
    rawBody?: Buffer | string;
    body?: unknown;
  };

  if (Buffer.isBuffer(anyReq.rawBody)) return anyReq.rawBody;
  if (typeof anyReq.rawBody === 'string') return anyReq.rawBody;
  if (Buffer.isBuffer(anyReq.body)) return anyReq.body;
  if (typeof anyReq.body === 'string') return anyReq.body;

  return null;
}

function parseEvent(rawBody: Buffer | string): LumenFlowWebhookEvent | null {
  try {
    const text = Buffer.isBuffer(rawBody) ? rawBody.toString('utf8') : rawBody;
    const parsed = JSON.parse(text);
    if (parsed && typeof parsed === 'object') {
      return parsed as LumenFlowWebhookEvent;
    }
    return null;
  } catch {
    return null;
  }
}

function getHeader(req: Request, name: string): string | undefined {
  const value = req.headers[name] ?? req.headers[name.toLowerCase()];
  if (Array.isArray(value)) return value[0];
  return value;
}

/**
 * Build the idempotency key for an event. Prefers the paging token, then the
 * event ID, then the order ID, so duplicate deliveries collapse to one key.
 */
function getIdempotencyKey(event: LumenFlowWebhookEvent): string | null {
  const key =
    event.paging_token ??
    event.id ??
    event.order_id ??
    event.data?.order_id ??
    null;
  return key ? `lumenflow:webhook:${String(key)}` : null;
}

function getLumenFlowOrderId(event: LumenFlowWebhookEvent): string | null {
  const orderId = event.order_id ?? event.data?.order_id ?? null;
  return orderId ? String(orderId) : null;
}

/**
 * Create the LumenFlow webhook handler.
 *
 * Usage (Express):
 *   app.post(
 *     '/webhooks/lumenflow',
 *     express.raw({ type: 'application/json' }),
 *     createWebhookHandler({ ... })
 *   );
 */
export function createWebhookHandler(options: WebhookHandlerOptions) {
  const {
    webhookSecret,
    orderMapping,
    shopifyAdmin,
    createFulfillment = false,
    logger = console,
  } = options;

  const replayGuard = options.replayGuard ?? new ReplayGuard();
  const retryQueue =
    options.retryQueue ??
    new WebhookRetryQueue({
      maxAttempts: 5,
      baseDelayMs: 500,
      maxDelayMs: 30_000,
    });

  return async function lumenflowWebhookHandler(
    req: Request,
    res: Response,
  ): Promise<void> {
    // 1. Capture the raw body for signature verification.
    const rawBody = getRawBody(req);
    if (rawBody === null) {
      logger.warn('[lumenflow] webhook received without a raw body');
      res.status(400).json({ error: 'Missing raw request body' });
      return;
    }

    // 2. Verify the signature header.
    const signature = getHeader(req, SIGNATURE_HEADER);
    if (!signature) {
      logger.warn('[lumenflow] webhook missing signature header');
      res.status(401).json({ error: 'Missing signature' });
      return;
    }

    let signatureValid = false;
    try {
      signatureValid = await verifyWebhookSignature({
        payload: rawBody,
        signature,
        secret: webhookSecret,
      });
    } catch (err) {
      logger.error('[lumenflow] signature verification error', err);
      res.status(401).json({ error: 'Invalid signature' });
      return;
    }

    if (!signatureValid) {
      logger.warn('[lumenflow] webhook signature verification failed');
      res.status(401).json({ error: 'Invalid signature' });
      return;
    }

    // 3. Replay guard (reject replayed signatures within the tolerance window).
    const replayResult = await replayGuard.check(signature, rawBody);
    if (replayResult === false || (replayResult as { replayed?: boolean })?.replayed) {
      logger.warn('[lumenflow] webhook replay detected');
      res.status(401).json({ error: 'Replayed webhook' });
      return;
    }

    // 4. Parse the event payload.
    const event = parseEvent(rawBody);
    if (!event) {
      logger.warn('[lumenflow] webhook payload is not valid JSON');
      res.status(400).json({ error: 'Invalid payload' });
      return;
    }

    // 5. Enforce idempotency. Duplicate deliveries are acknowledged (200)
    //    without reprocessing.
    const idempotencyKey = getIdempotencyKey(event);
    if (!idempotencyKey) {
      logger.warn('[lumenflow] webhook missing idempotency key');
      res.status(400).json({ error: 'Missing event identifier' });
      return;
    }

    try {
      const result = await withIdempotency(idempotencyKey, async () => {
        await processEvent(event);
        return { processed: true };
      });

      // withIdempotency may return a cached/duplicate marker; either way the
      // delivery is acknowledged.
      if (result && typeof result === 'object' && 'duplicate' in result) {
        logger.info(
          `[lumenflow] duplicate webhook acknowledged (${idempotencyKey})`,
        );
      }

      res.status(200).json({ received: true });
    } catch (err) {
      logger.error('[lumenflow] webhook processing failed', err);
      // Transient failures are retried by LumenFlow; return 5xx so it retries.
      res.status(500).json({ error: 'Webhook processing failed' });
    }

    async function processEvent(evt: LumenFlowWebhookEvent): Promise<void> {
      const type = evt.type ?? '';

      if (type !== 'payment_processed') {
        logger.info(`[lumenflow] ignoring webhook event type: ${type || 'unknown'}`);
        return;
      }

      const lumenflowOrderId = getLumenFlowOrderId(evt);
      if (!lumenflowOrderId) {
        throw new Error('payment_processed event missing order_id');
      }

      const shopifyOrderId =
        await orderMapping.getShopifyOrderId(lumenflowOrderId);
      if (!shopifyOrderId) {
        // Nothing to update; acknowledge so LumenFlow does not retry forever.
        logger.warn(
          `[lumenflow] no Shopify order mapped for LumenFlow order ${lumenflowOrderId}`,
        );
        return;
      }

      // Update the Shopify order via the Admin API, retrying transient failures.
      await retryQueue.enqueue(async () => {
        await shopifyAdmin.markOrderPaid(shopifyOrderId);
        if (createFulfillment && shopifyAdmin.createFulfillment) {
          await shopifyAdmin.createFulfillment(shopifyOrderId);
        }
      });

      logger.info(
        `[lumenflow] Shopify order ${shopifyOrderId} marked paid for LumenFlow order ${lumenflowOrderId}`,
      );
    }
  };
}

/**
 * Helper to compute a signature for local testing / fixtures.
 */
export function computeSignature(payload: Buffer | string, secret: string): string {
  const body = Buffer.isBuffer(payload) ? payload : Buffer.from(payload, 'utf8');
  return crypto.createHmac('sha256', secret).update(body).digest('hex');
}

export default createWebhookHandler;