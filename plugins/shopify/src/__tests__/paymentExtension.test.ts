import { describe, it, expect, beforeEach, jest } from '@jest/globals';

// Mock the LumenFlow SDK client
const mockCreatePayment = jest.fn();
const mockGetPayment = jest.fn();
const mockVerifyWebhook = jest.fn();

jest.mock('@lumenflow/sdk', () => ({
  LumenFlowClient: jest.fn().mockImplementation(() => ({
    createPayment: mockCreatePayment,
    getPayment: mockGetPayment,
    verifyWebhook: mockVerifyWebhook,
  })),
}));

// Mock the Shopify session
const mockSession = {
  shop: 'test-shop.myshopify.com',
  accessToken: 'shpat_test_access_token',
  id: 'session-id-123',
  isOnline: true,
  state: 'test-state',
  scope: 'read_orders,write_orders',
};

jest.mock('@shopify/shopify-app-express', () => ({
  shopifyApp: jest.fn().mockReturnValue({
    session: {
      getSession: jest.fn().mockResolvedValue(mockSession),
    },
  }),
}));

import { LumenFlowClient } from '@lumenflow/sdk';
import {
  registerPaymentExtension,
  createLumenFlowPaymentForOrder,
  validateOrderId,
  validateAmount,
  PaymentExtensionError,
} from '../paymentExtension';

describe('Shopify LumenFlow payment extension', () => {
  const merchantApiKey = 'lf_live_test_merchant_key';
  const shopDomain = 'test-shop.myshopify.com';

  beforeEach(() => {
    jest.clearAllMocks();
  });

  describe('registerPaymentExtension', () => {
    it('registers LumenFlow as a Shopify payment method', () => {
      const registration = registerPaymentExtension({
        merchantApiKey,
        shopDomain,
      });

      expect(registration).toEqual(
        expect.objectContaining({
          provider: 'lumenflow',
          displayName: 'LumenFlow',
          enabled: true,
          shopDomain,
        })
      );
      expect(registration.supportedCurrencies).toEqual(
        expect.arrayContaining(['USD', 'EUR', 'GBP'])
      );
      expect(registration.capabilities).toEqual(
        expect.objectContaining({
          authorize: true,
          capture: true,
          refund: true,
        })
      );
    });

    it('throws when merchant API key is missing', () => {
      expect(() =>
        registerPaymentExtension({ merchantApiKey: '', shopDomain })
      ).toThrow(PaymentExtensionError);
    });

    it('throws when shop domain is missing', () => {
      expect(() =>
        registerPaymentExtension({ merchantApiKey, shopDomain: '' })
      ).toThrow(PaymentExtensionError);
    });

    it('initializes the SDK client with the merchant API key', () => {
      registerPaymentExtension({ merchantApiKey, shopDomain });

      expect(LumenFlowClient).toHaveBeenCalledWith(
        expect.objectContaining({ apiKey: merchantApiKey })
      );
    });
  });

  describe('createLumenFlowPaymentForOrder', () => {
    const orderId = 'gid://shopify/Order/1234567890';
    const amount = 99.99;
    const currency = 'USD';

    it('creates a LumenFlow payment for a Shopify order using the SDK client', async () => {
      mockCreatePayment.mockResolvedValue({
        id: 'pay_abc123',
        status: 'pending',
        amount,
        currency,
        metadata: { shopifyOrderId: orderId, shopDomain },
      });

      const payment = await createLumenFlowPaymentForOrder({
        orderId,
        amount,
        currency,
        merchantApiKey,
        shopDomain,
      });

      expect(LumenFlowClient).toHaveBeenCalledWith(
        expect.objectContaining({ apiKey: merchantApiKey })
      );
      expect(mockCreatePayment).toHaveBeenCalledWith(
        expect.objectContaining({
          amount,
          currency,
          metadata: expect.objectContaining({
            shopifyOrderId: orderId,
            shopDomain,
          }),
        })
      );
      expect(payment).toEqual(
        expect.objectContaining({
          id: 'pay_abc123',
          status: 'pending',
          amount,
          currency,
        })
      );
    });

    it('passes the merchant API key to the SDK client', async () => {
      mockCreatePayment.mockResolvedValue({ id: 'pay_1', status: 'pending' });

      await createLumenFlowPaymentForOrder({
        orderId,
        amount,
        currency,
        merchantApiKey,
        shopDomain,
      });

      expect(LumenFlowClient).toHaveBeenCalledWith(
        expect.objectContaining({ apiKey: merchantApiKey })
      );
    });

    it('rejects an invalid Shopify order ID', async () => {
      await expect(
        createLumenFlowPaymentForOrder({
          orderId: 'not-a-valid-order-id',
          amount,
          currency,
          merchantApiKey,
          shopDomain,
        })
      ).rejects.toThrow(PaymentExtensionError);

      expect(mockCreatePayment).not.toHaveBeenCalled();
    });

    it('rejects a non-positive amount', async () => {
      await expect(
        createLumenFlowPaymentForOrder({
          orderId,
          amount: 0,
          currency,
          merchantApiKey,
          shopDomain,
        })
      ).rejects.toThrow(PaymentExtensionError);

      expect(mockCreatePayment).not.toHaveBeenCalled();
    });

    it('rejects a negative amount', async () => {
      await expect(
        createLumenFlowPaymentForOrder({
          orderId,
          amount: -10,
          currency,
          merchantApiKey,
          shopDomain,
        })
      ).rejects.toThrow(PaymentExtensionError);

      expect(mockCreatePayment).not.toHaveBeenCalled();
    });

    it('rejects an unsupported currency', async () => {
      await expect(
        createLumenFlowPaymentForOrder({
          orderId,
          amount,
          currency: 'XYZ',
          merchantApiKey,
          shopDomain,
        })
      ).rejects.toThrow(PaymentExtensionError);

      expect(mockCreatePayment).not.toHaveBeenCalled();
    });

    it('propagates SDK errors', async () => {
      mockCreatePayment.mockRejectedValue(new Error('SDK failure'));

      await expect(
        createLumenFlowPaymentForOrder({
          orderId,
          amount,
          currency,
          merchantApiKey,
          shopDomain,
        })
      ).rejects.toThrow('SDK failure');
    });
  });

  describe('validateOrderId', () => {
    it('accepts a valid Shopify GID order ID', () => {
      expect(validateOrderId('gid://shopify/Order/1234567890')).toBe(true);
    });

    it('accepts a numeric order ID', () => {
      expect(validateOrderId('1234567890')).toBe(true);
    });

    it('rejects an empty order ID', () => {
      expect(validateOrderId('')).toBe(false);
    });

    it('rejects a malformed order ID', () => {
      expect(validateOrderId('invalid-order')).toBe(false);
    });

    it('rejects a non-string order ID', () => {
      expect(validateOrderId(undefined as unknown as string)).toBe(false);
    });
  });

  describe('validateAmount', () => {
    it('accepts a positive amount', () => {
      expect(validateAmount(10.5)).toBe(true);
    });

    it('rejects zero', () => {
      expect(validateAmount(0)).toBe(false);
    });

    it('rejects a negative amount', () => {
      expect(validateAmount(-5)).toBe(false);
    });

    it('rejects NaN', () => {
      expect(validateAmount(NaN)).toBe(false);
    });

    it('rejects a non-number amount', () => {
      expect(validateAmount('10' as unknown as number)).toBe(false);
    });
  });
});