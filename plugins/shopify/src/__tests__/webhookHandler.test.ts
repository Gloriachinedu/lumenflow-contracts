import { createHmac } from 'crypto';
import { webhookHandler } from '../webhookHandler';
import { ShopifyAdminClient } from '../shopifyAdminClient';
import { LumenFlowClient } from '../lumenFlowClient';
import { IdempotencyStore } from '../idempotencyStore';

jest.mock('../shopifyAdminClient');
jest.mock('../lumenFlowClient');
jest.mock('../idempotencyStore');

const WEBHOOK_SECRET = 'test-webhook-secret';

function signBody(body: string, secret: string = WEBHOOK_SECRET): string {
  return createHmac('sha256', secret).update(body, 'utf8').digest('base64');
}

function makeRequest(body: string, signature?: string) {
  return {
    headers: signature === undefined ? {} : { 'x-shopify-hmac-sha256': signature },
    rawBody: body,
  };
}

describe('Shopify webhook handler', () => {
  let shopifyAdmin: jest.Mocked<ShopifyAdminClient>;
  let lumenFlow: jest.Mocked<LumenFlowClient>;
  let idempotencyStore: jest.Mocked<IdempotencyStore>;

  beforeEach(() => {
    jest.clearAllMocks();

    shopifyAdmin = new ShopifyAdminClient() as jest.Mocked<ShopifyAdminClient>;
    lumenFlow = new LumenFlowClient() as jest.Mocked<LumenFlowClient>;
    idempotencyStore = new IdempotencyStore() as jest.Mocked<IdempotencyStore>;

    (ShopifyAdminClient as unknown as jest.Mock).mockImplementation(() => shopifyAdmin);
    (LumenFlowClient as unknown as jest.Mock).mockImplementation(() => lumenFlow);
    (IdempotencyStore as unknown as jest.Mock).mockImplementation(() => idempotencyStore);

    idempotencyStore.check.mockResolvedValue(false);
    idempotencyStore.mark.mockResolvedValue(undefined);
  });

  describe('signature verification', () => {
    it('accepts a valid signature and updates the Shopify order', async () => {
      const payload = {
        id: 'webhook-1',
        topic: 'payments/confirm',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/12345',
        payment_id: 'lf_pay_abc123',
        status: 'confirmed',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      shopifyAdmin.updateOrderPaymentStatus.mockResolvedValue({
        id: payload.order_id,
        paymentStatus: 'paid',
      });

      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBe(200);
      expect(shopifyAdmin.updateOrderPaymentStatus).toHaveBeenCalledTimes(1);
      expect(shopifyAdmin.updateOrderPaymentStatus).toHaveBeenCalledWith(
        payload.order_id,
        expect.objectContaining({
          paymentId: payload.payment_id,
          status: 'paid',
        })
      );
    });

    it('rejects a request with an invalid signature with 401', async () => {
      const body = JSON.stringify({ id: 'webhook-2', order_id: 'gid://shopify/Order/1' });
      const response = await webhookHandler(makeRequest(body, 'invalid-signature'), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBe(401);
      expect(shopifyAdmin.updateOrderPaymentStatus).not.toHaveBeenCalled();
    });

    it('rejects a request with a missing signature with 401', async () => {
      const body = JSON.stringify({ id: 'webhook-3', order_id: 'gid://shopify/Order/2' });
      const response = await webhookHandler(makeRequest(body), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBe(401);
      expect(shopifyAdmin.updateOrderPaymentStatus).not.toHaveBeenCalled();
    });

    it('rejects a signature computed with the wrong secret with 401', async () => {
      const body = JSON.stringify({ id: 'webhook-4', order_id: 'gid://shopify/Order/3' });
      const signature = signBody(body, 'wrong-secret');
      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBe(401);
      expect(shopifyAdmin.updateOrderPaymentStatus).not.toHaveBeenCalled();
    });
  });

  describe('idempotency', () => {
    it('deduplicates duplicate webhook deliveries', async () => {
      const payload = {
        id: 'webhook-dup-1',
        topic: 'payments/confirm',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/999',
        payment_id: 'lf_pay_dup',
        status: 'confirmed',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      idempotencyStore.check.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
      shopifyAdmin.updateOrderPaymentStatus.mockResolvedValue({
        id: payload.order_id,
        paymentStatus: 'paid',
      });

      const first = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });
      const second = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(first.status).toBe(200);
      expect(second.status).toBe(200);
      expect(shopifyAdmin.updateOrderPaymentStatus).toHaveBeenCalledTimes(1);
      expect(idempotencyStore.mark).toHaveBeenCalledTimes(1);
      expect(idempotencyStore.mark).toHaveBeenCalledWith(payload.id);
    });

    it('does not mark the webhook as processed when order update fails', async () => {
      const payload = {
        id: 'webhook-fail-1',
        topic: 'payments/confirm',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/777',
        payment_id: 'lf_pay_fail',
        status: 'confirmed',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      shopifyAdmin.updateOrderPaymentStatus.mockRejectedValue(new Error('Shopify API down'));

      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBeGreaterThanOrEqual(500);
      expect(idempotencyStore.mark).not.toHaveBeenCalled();
    });
  });

  describe('transient Shopify Admin API failures', () => {
    it('retries a transient failure and succeeds', async () => {
      const payload = {
        id: 'webhook-retry-1',
        topic: 'payments/confirm',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/555',
        payment_id: 'lf_pay_retry',
        status: 'confirmed',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      const transientError = Object.assign(new Error('Service Unavailable'), { status: 503 });
      shopifyAdmin.updateOrderPaymentStatus
        .mockRejectedValueOnce(transientError)
        .mockResolvedValueOnce({ id: payload.order_id, paymentStatus: 'paid' });

      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
        maxRetries: 3,
        retryDelayMs: 0,
      });

      expect(response.status).toBe(200);
      expect(shopifyAdmin.updateOrderPaymentStatus).toHaveBeenCalledTimes(2);
      expect(idempotencyStore.mark).toHaveBeenCalledWith(payload.id);
    });

    it('returns 500 after exhausting retries on persistent failure', async () => {
      const payload = {
        id: 'webhook-retry-2',
        topic: 'payments/confirm',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/556',
        payment_id: 'lf_pay_retry2',
        status: 'confirmed',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      const transientError = Object.assign(new Error('Service Unavailable'), { status: 503 });
      shopifyAdmin.updateOrderPaymentStatus.mockRejectedValue(transientError);

      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
        maxRetries: 2,
        retryDelayMs: 0,
      });

      expect(response.status).toBe(500);
      expect(shopifyAdmin.updateOrderPaymentStatus).toHaveBeenCalledTimes(3);
      expect(idempotencyStore.mark).not.toHaveBeenCalled();
    });
  });

  describe('payment confirmation handling', () => {
    it('ignores non-confirmation topics without updating the order', async () => {
      const payload = {
        id: 'webhook-other-1',
        topic: 'payments/pending',
        shop_domain: 'example.myshopify.com',
        order_id: 'gid://shopify/Order/321',
        payment_id: 'lf_pay_pending',
        status: 'pending',
      };
      const body = JSON.stringify(payload);
      const signature = signBody(body);

      const response = await webhookHandler(makeRequest(body, signature), {
        webhookSecret: WEBHOOK_SECRET,
      });

      expect(response.status).toBe(200);
      expect(shopifyAdmin.updateOrderPaymentStatus).not.toHaveBeenCalled();
    });
  });
});