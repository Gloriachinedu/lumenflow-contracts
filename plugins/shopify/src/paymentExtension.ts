import type { Request, Response, Router } from 'express';
import { Router as createRouter } from 'express';
import {
  Client,
  validateOrderId,
  validateAmount,
  ValidationError,
  PaymentError,
} from '@lumenflow/sdk';

/**
 * LumenFlow Shopify payment extension.
 *
 * Registers LumenFlow as a Shopify payment method by exposing:
 *   - GET  /payment-method        -> payment method definition (name, icon, currencies)
 *   - POST /payments              -> create a LumenFlow payment for a Shopify checkout/order
 *   - GET  /payments/:id/status   -> poll / return payment status
 *
 * The merchant API key is taken from the authenticated Shopify session and used
 * to initialize the LumenFlow SDK client.
 */

export interface ShopifySession {
  shop: string;
  accessToken: string;
  merchantApiKey: string;
  locale?: string;
}

export interface PaymentMethodDefinition {
  id: string;
  name: string;
  icon: string;
  supportedCurrencies: string[];
  enabled: boolean;
}

export interface CreatePaymentRequestBody {
  orderId: string;
  amount: number;
  currency: string;
  returnUrl?: string;
  cancelUrl?: string;
  metadata?: Record<string, unknown>;
}

export interface PaymentStatusResponse {
  paymentId: string;
  orderId: string;
  status: 'pending' | 'processing' | 'succeeded' | 'failed' | 'cancelled';
  amount: number;
  currency: string;
  updatedAt: string;
}

const PAYMENT_METHOD_ID = 'lumenflow';
const PAYMENT_METHOD_NAME = 'LumenFlow';
const PAYMENT_METHOD_ICON = 'https://cdn.lumenflow.io/icons/shopify-payment-method.svg';
const SUPPORTED_CURRENCIES = ['USD', 'EUR', 'GBP', 'CAD', 'AUD', 'JPY'];

/**
 * Returns the LumenFlow payment method definition exposed to Shopify.
 */
export function getPaymentMethodDefinition(): PaymentMethodDefinition {
  return {
    id: PAYMENT_METHOD_ID,
    name: PAYMENT_METHOD_NAME,
    icon: PAYMENT_METHOD_ICON,
    supportedCurrencies: [...SUPPORTED_CURRENCIES],
    enabled: true,
  };
}

/**
 * Extracts the authenticated Shopify session from the request.
 * Throws if the session is missing or lacks a merchant API key.
 */
function getShopifySession(req: Request): ShopifySession {
  const session = (req as Request & { shopifySession?: ShopifySession }).shopifySession;

  if (!session || !session.shop || !session.accessToken) {
    const error = new Error('Unauthorized: missing Shopify session');
    (error as Error & { statusCode?: number }).statusCode = 401;
    throw error;
  }

  if (!session.merchantApiKey) {
    const error = new Error('Unauthorized: missing merchant API key in Shopify session');
    (error as Error & { statusCode?: number }).statusCode = 401;
    throw error;
  }

  return session;
}

/**
 * Initializes a LumenFlow SDK client using the merchant API key from the
 * authenticated Shopify session.
 */
function createLumenFlowClient(session: ShopifySession): Client {
  return new Client({
    apiKey: session.merchantApiKey,
    shopDomain: session.shop,
    locale: session.locale,
  });
}

function sendError(res: Response, error: unknown): void {
  if (error instanceof ValidationError) {
    res.status(400).json({
      error: 'validation_error',
      message: error.message,
      details: (error as ValidationError & { details?: unknown }).details ?? undefined,
    });
    return;
  }

  if (error instanceof PaymentError) {
    res.status(502).json({
      error: 'payment_error',
      message: error.message,
      code: (error as PaymentError & { code?: string }).code ?? undefined,
    });
    return;
  }

  const statusCode =
    (error as { statusCode?: number } | undefined)?.statusCode ?? 500;
  const message =
    error instanceof Error ? error.message : 'Internal server error';

  res.status(statusCode).json({ error: 'request_failed', message });
}

/**
 * GET /payment-method
 * Returns the payment method definition for Shopify.
 */
export function getPaymentMethodHandler(_req: Request, res: Response): void {
  res.status(200).json(getPaymentMethodDefinition());
}

/**
 * POST /payments
 * Creates a LumenFlow payment for a Shopify checkout/order.
 */
export async function createPaymentHandler(
  req: Request,
  res: Response,
): Promise<void> {
  try {
    const session = getShopifySession(req);
    const body = (req.body ?? {}) as Partial<CreatePaymentRequestBody>;

    // Validate Shopify order ID using the SDK validation helper.
    if (typeof body.orderId !== 'string' || body.orderId.trim() === '') {
      res.status(400).json({
        error: 'validation_error',
        message: 'orderId is required',
      });
      return;
    }
    validateOrderId(body.orderId);

    // Validate amount using the SDK validation helper.
    if (typeof body.amount !== 'number' || Number.isNaN(body.amount)) {
      res.status(400).json({
        error: 'validation_error',
        message: 'amount must be a number',
      });
      return;
    }
    validateAmount(body.amount);

    // Validate currency.
    if (typeof body.currency !== 'string' || body.currency.trim() === '') {
      res.status(400).json({
        error: 'validation_error',
        message: 'currency is required',
      });
      return;
    }
    const currency = body.currency.toUpperCase();
    if (!SUPPORTED_CURRENCIES.includes(currency)) {
      res.status(400).json({
        error: 'validation_error',
        message: `Unsupported currency: ${currency}`,
      });
      return;
    }

    const client = createLumenFlowClient(session);

    const payment = await client.processPayment({
      orderId: body.orderId,
      amount: body.amount,
      currency,
      returnUrl: body.returnUrl,
      cancelUrl: body.cancelUrl,
      metadata: {
        ...(body.metadata ?? {}),
        source: 'shopify',
        shop: session.shop,
      },
    });

    res.status(201).json({
      paymentId: payment.id,
      orderId: body.orderId,
      status: payment.status,
      amount: body.amount,
      currency,
      checkoutUrl: payment.checkoutUrl,
      updatedAt: payment.updatedAt ?? new Date().toISOString(),
    });
  } catch (error) {
    sendError(res, error);
  }
}

/**
 * GET /payments/:id/status
 * Polls / returns the current status of a LumenFlow payment.
 */
export async function getPaymentStatusHandler(
  req: Request,
  res: Response,
): Promise<void> {
  try {
    const session = getShopifySession(req);
    const paymentId = req.params.id;

    if (typeof paymentId !== 'string' || paymentId.trim() === '') {
      res.status(400).json({
        error: 'validation_error',
        message: 'payment id is required',
      });
      return;
    }

    const client = createLumenFlowClient(session);
    const payment = await client.getPayment(paymentId);

    const response: PaymentStatusResponse = {
      paymentId: payment.id,
      orderId: payment.orderId,
      status: payment.status,
      amount: payment.amount,
      currency: payment.currency,
      updatedAt: payment.updatedAt ?? new Date().toISOString(),
    };

    res.status(200).json(response);
  } catch (error) {
    sendError(res, error);
  }
}

/**
 * Creates the Express router exposing the LumenFlow payment extension endpoints.
 */
export function createPaymentExtensionRouter(): Router {
  const router = createRouter();

  router.get('/payment-method', getPaymentMethodHandler);
  router.post('/payments', createPaymentHandler);
  router.get('/payments/:id/status', getPaymentStatusHandler);

  return router;
}

export default createPaymentExtensionRouter;