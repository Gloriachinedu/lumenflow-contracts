/**
 * Shopify Admin API client helper.
 *
 * Wraps the Shopify Admin REST/GraphQL calls needed to update order financial
 * status to paid and create fulfillments, using the shop access token from the
 * Shopify session.
 *
 * This module is intentionally free of LumenFlow-specific logic so it can be
 * unit tested with a mocked `fetch`.
 */

export type ShopifyApiVersion = string;

export interface ShopifySession {
  /** Shop domain, e.g. `example.myshopify.com`. */
  shop: string;
  /** Offline/online access token for the shop. */
  accessToken: string;
  /** Optional API version override, e.g. `2024-07`. */
  apiVersion?: ShopifyApiVersion;
}

export interface ShopifyAdminClientOptions {
  /** API version to target. Defaults to `DEFAULT_API_VERSION`. */
  apiVersion?: ShopifyApiVersion;
  /** Base URL for the Admin API. Defaults to `https://{shop}/admin/api/{version}`. */
  baseUrl?: string;
  /** Custom fetch implementation (useful for tests). Defaults to global `fetch`. */
  fetch?: typeof fetch;
  /** Maximum number of retry attempts for transient failures. Defaults to 3. */
  maxRetries?: number;
  /** Base delay in milliseconds for exponential backoff. Defaults to 500. */
  baseDelayMs?: number;
  /** Maximum delay in milliseconds for backoff. Defaults to 10_000. */
  maxDelayMs?: number;
  /** Request timeout in milliseconds. Defaults to 15_000. */
  timeoutMs?: number;
  /** Optional logger for retry diagnostics. */
  logger?: ShopifyAdminLogger;
}

export interface ShopifyAdminLogger {
  debug?(message: string, meta?: Record<string, unknown>): void;
  warn?(message: string, meta?: Record<string, unknown>): void;
  error?(message: string, meta?: Record<string, unknown>): void;
}

export const DEFAULT_API_VERSION = '2024-07';

export type ShopifyFinancialStatus =
  | 'pending'
  | 'authorized'
  | 'partially_paid'
  | 'paid'
  | 'partially_refunded'
  | 'refunded'
  | 'voided';

export interface ShopifyOrder {
  id: number;
  admin_graphql_api_id?: string;
  name?: string;
  financial_status?: ShopifyFinancialStatus;
  fulfillment_status?: string | null;
  currency?: string;
  total_price?: string;
  [key: string]: unknown;
}

export interface ShopifyLineItem {
  id: number;
  quantity: number;
  fulfillable_quantity?: number;
  [key: string]: unknown;
}

export interface ShopifyFulfillmentOrder {
  id: number;
  status?: string;
  request_status?: string;
  [key: string]: unknown;
}

export interface ShopifyFulfillment {
  id: number;
  order_id?: number;
  status?: string;
  tracking_number?: string | null;
  tracking_url?: string | null;
  tracking_company?: string | null;
  [key: string]: unknown;
}

export interface ShopifyTransaction {
  id: number;
  order_id?: number;
  kind?: string;
  status?: string;
  gateway?: string;
  amount?: string;
  currency?: string;
  [key: string]: unknown;
}

export interface ShopifyErrorBody {
  errors?: unknown;
  error?: string;
  [key: string]: unknown;
}

export class ShopifyAdminError extends Error {
  readonly status: number;
  readonly body: unknown;
  readonly method: string;
  readonly path: string;

  constructor(
    message: string,
    options: { status: number; body: unknown; method: string; path: string },
  ) {
    super(message);
    this.name = 'ShopifyAdminError';
    this.status = options.status;
    this.body = options.body;
    this.method = options.method;
    this.path = options.path;
  }
}

export interface UpdateOrderFinancialStatusInput {
  orderId: number | string;
  financialStatus: ShopifyFinancialStatus;
  /** Optional transaction payload to record alongside the status update. */
  transaction?: CreateTransactionInput;
}

export interface CreateTransactionInput {
  orderId: number | string;
  kind: 'capture' | 'sale' | 'authorization' | 'refund' | 'void';
  amount: string;
  currency?: string;
  gateway?: string;
  parentId?: number | string;
  status?: 'success' | 'pending' | 'failure' | 'error';
}

export interface CreateFulfillmentInput {
  orderId: number | string;
  lineItems: Array<{ id: number | string; quantity: number }>;
  trackingNumber?: string;
  trackingUrl?: string;
  trackingCompany?: string;
  notifyCustomer?: boolean;
  locationId?: number | string;
}

export interface CreateFulfillmentOrderInput {
  orderId: number | string;
  lineItems: Array<{ id: number | string; quantity: number }>;
  locationId?: number | string;
}

export interface ShopifyAdminClient {
  readonly shop: string;
  readonly apiVersion: ShopifyApiVersion;
  readonly baseUrl: string;

  /** Low-level JSON request helper with retry/backoff. */
  request<T>(
    method: string,
    path: string,
    options?: { body?: unknown; headers?: Record<string, string>; query?: Record<string, string | number | boolean | undefined> },
  ): Promise<T>;

  /** Low-level GraphQL request helper with retry/backoff. */
  graphql<T>(
    query: string,
    variables?: Record<string, unknown>,
  ): Promise<T>;

  getOrder(orderId: number | string): Promise<ShopifyOrder>;
  updateOrderFinancialStatus(input: UpdateOrderFinancialStatusInput): Promise<ShopifyOrder>;
  createTransaction(input: CreateTransactionInput): Promise<ShopifyTransaction>;
  createFulfillment(input: CreateFulfillmentInput): Promise<ShopifyFulfillment>;
  createFulfillmentOrder(input: CreateFulfillmentOrderInput): Promise<ShopifyFulfillmentOrder>;
  listFulfillmentOrders(orderId: number | string): Promise<ShopifyFulfillmentOrder[]>;
}

const RETRYABLE_STATUS = new Set([429, 500, 502, 503, 504]);

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function normalizeShop(shop: string): string {
  const trimmed = shop.trim().replace(/^https?:\/\//i, '').replace(/\/+$/, '');
  if (!trimmed) {
    throw new Error('Shopify session is missing a shop domain');
  }
  return trimmed;
}

function buildQuery(query?: Record<string, string | number | boolean | undefined>): string {
  if (!query) return '';
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value === undefined) continue;
    params.append(key, String(value));
  }
  const serialized = params.toString();
  return serialized ? `?${serialized}` : '';
}

function parseRetryAfter(headerValue: string | null): number | undefined {
  if (!headerValue) return undefined;
  const seconds = Number(headerValue);
  if (Number.isFinite(seconds) && seconds >= 0) {
    return seconds * 1000;
  }
  const date = Date.parse(headerValue);
  if (!Number.isNaN(date)) {
    return Math.max(0, date - Date.now());
  }
  return undefined;
}

function computeBackoff(attempt: number, baseDelayMs: number, maxDelayMs: number): number {
  const exponential = baseDelayMs * Math.pow(2, attempt);
  const jitter = Math.random() * baseDelayMs;
  return Math.min(maxDelayMs, exponential + jitter);
}

export function createShopifyAdminClient(
  session: ShopifySession,
  options: ShopifyAdminClientOptions = {},
): ShopifyAdminClient {
  const shop = normalizeShop(session.shop);
  const accessToken = session.accessToken;
  if (!accessToken) {
    throw new Error('Shopify session is missing an access token');
  }

  const apiVersion = options.apiVersion ?? session.apiVersion ?? DEFAULT_API_VERSION;
  const baseUrl =
    options.baseUrl?.replace(/\/+$/, '') ??
    `https://${shop}/admin/api/${apiVersion}`;
  const fetchImpl = options.fetch ?? globalThis.fetch;
  if (typeof fetchImpl !== 'function') {
    throw new Error('No fetch implementation available for ShopifyAdminClient');
  }

  const maxRetries = options.maxRetries ?? 3;
  const baseDelayMs = options.baseDelayMs ?? 500;
  const maxDelayMs = options.maxDelayMs ?? 10_000;
  const timeoutMs = options.timeoutMs ?? 15_000;
  const logger = options.logger;

  async function request<T>(
    method: string,
    path: string,
    reqOptions: {
      body?: unknown;
      headers?: Record<string, string>;
      query?: Record<string, string | number | boolean | undefined>;
    } = {},
  ): Promise<T> {
    const normalizedPath = path.startsWith('/') ? path : `/${path}`;
    const url = `${baseUrl}${normalizedPath}${buildQuery(reqOptions.query)}`;

    const headers: Record<string, string> = {
      Accept: 'application/json',
      'X-Shopify-Access-Token': accessToken,
      ...(reqOptions.body !== undefined ? { 'Content-Type': 'application/json' } : {}),
      ...reqOptions.headers,
    };

    const init: RequestInit = {
      method,
      headers,
      body: reqOptions.body !== undefined ? JSON.stringify(reqOptions.body) : undefined,
    };

    let lastError: unknown;

    for (let attempt = 0; attempt <= maxRetries; attempt++) {
      const controller = new AbortController();
      const timeout = setTimeout(() => controller.abort(), timeoutMs);

      try {
        const response = await fetchImpl(url, { ...init, signal: controller.signal });
        clearTimeout(timeout);

        if (response.ok) {
          if (response.status === 204) {
            return undefined as T;
          }
          const text = await response.text();
          if (!text) return undefined as T;
          return JSON.parse(text) as T;
        }

        const retryable = RETRYABLE_STATUS.has(response.status);
        const retryAfterMs = parseRetryAfter(response.headers.get('Retry-After'));

        let errorBody: unknown;
        try {
          const text = await response.text();
          errorBody = text ? JSON.parse(text) : undefined;
        } catch {
          errorBody = undefined;
        }

        if (retryable && attempt < maxRetries) {
          const delay = retryAfterMs ?? computeBackoff(attempt, baseDelayMs, maxDelayMs);
          logger?.warn?.('Shopify Admin API transient failure, retrying', {
            method,
            path: normalizedPath,
            status: response.status,
            attempt,
            delay,
          });
          await sleep(delay);
          continue;
        }

        const message =
          (errorBody as ShopifyErrorBody | undefined)?.error ??
          `Shopify Admin API request failed with status ${response.status}`;

        throw new ShopifyAdminError(message, {
          status: response.status,
          body: errorBody,
          method,
          path: normalizedPath,
        });
      } catch (error) {
        clearTimeout(timeout);

        if (error instanceof ShopifyAdminError) {
          throw error;
        }

        const isAbort = error instanceof Error && error.name === 'AbortError';
        const isNetworkError = error instanceof TypeError || isAbort;

        if (isNetworkError && attempt < maxRetries) {
          const delay = computeBackoff(attempt, baseDelayMs, maxDelayMs);
          logger?.warn?.('Shopify Admin API network failure, retrying', {
            method,
            path: normalizedPath,
            attempt,
            delay,
            error: error instanceof Error ? error.message : String(error),
          });
          await sleep(delay);
          lastError = error;
          continue;
        }

        throw error;
      }
    }

    throw lastError instanceof Error
      ? lastError
      : new Error('Shopify Admin API request failed after retries');
  }

  async function graphql<T>(
    query: string,
    variables?: Record<string, unknown>,
  ): Promise<T> {
    const payload = await request<{ data?: T; errors?: Array<{ message: string }> }>(
      'POST',
      '/graphql.json',
      { body: { query, variables } },
    );

    if (payload?.errors && payload.errors.length > 0) {
      throw new ShopifyAdminError(
        payload.errors.map((e) => e.message).join('; ') || 'Shopify GraphQL error',
        {
          status: 200,
          body: payload,
          method: 'POST',
          path: '/graphql.json',
        },
      );
    }

    return payload.data as T;
  }

  async function getOrder(orderId: number | string): Promise<ShopifyOrder> {
    const result = await request<{ order: ShopifyOrder }>('GET', `/orders/${orderId}.json`);
    return result.order;
  }

  async function updateOrderFinancialStatus(
    input: UpdateOrderFinancialStatusInput,
  ): Promise<ShopifyOrder> {
    const result = await request<{ order: ShopifyOrder }>(
      'PUT',
      `/orders/${input.orderId}.json`,
      {
        body: {
          order: {
            id: Number(input.orderId),
            financial_status: input.financialStatus,
          },
        },
      },
    );

    if (input.transaction) {
      await createTransaction({ ...input.transaction, orderId: input.orderId });
    }

    return result.order;
  }

  async function createTransaction(
    input: CreateTransactionInput,
  ): Promise<ShopifyTransaction> {
    const transaction: Record<string, unknown> = {
      kind: input.kind,
      amount: input.amount,
    };
    if (input.currency !== undefined) transaction.currency = input.currency;
    if (input.gateway !== undefined) transaction.gateway = input.gateway;
    if (input.parentId !== undefined) transaction.parent_id = Number(input.parentId);
    if (input.status !== undefined) transaction.status = input.status;

    const result = await request<{ transaction: ShopifyTransaction }>(
      'POST',
      `/orders/${input.orderId}/transactions.json`,
      { body: { transaction } },
    );
    return result.transaction;
  }

  async function createFulfillment(
    input: CreateFulfillmentInput,
  ): Promise<ShopifyFulfillment> {
    const fulfillment: Record<string, unknown> = {
      line_items: input.lineItems.map((item) => ({
        id: Number(item.id),
        quantity: item.quantity,
      })),
    };
    if (input.trackingNumber !== undefined) fulfillment.tracking_number = input.trackingNumber;
    if (input.trackingUrl !== undefined) fulfillment.tracking_url = input.trackingUrl;
    if (input.trackingCompany !== undefined) fulfillment.tracking_company = input.trackingCompany;
    if (input.notifyCustomer !== undefined) fulfillment.notify_customer = input.notifyCustomer;
    if (input.locationId !== undefined) fulfillment.location_id = Number(input.locationId);

    const result = await request<{ fulfillment: ShopifyFulfillment }>(
      'POST',
      `/orders/${input.orderId}/fulfillments.json`,
      { body: { fulfillment } },
    );
    return result.fulfillment;
  }

  async function createFulfillmentOrder(
    input: CreateFulfillmentOrderInput,
  ): Promise<ShopifyFulfillmentOrder> {
    const fulfillmentOrder: Record<string, unknown> = {
      line_items: input.lineItems.map((item) => ({
        id: Number(item.id),
        quantity: item.quantity,
      })),
    };
    if (input.locationId !== undefined) fulfillmentOrder.location_id = Number(input.locationId);

    const result = await request<{ fulfillment_order: ShopifyFulfillmentOrder }>(
      'POST',
      `/orders/${input.orderId}/fulfillment_orders.json`,
      { body: { fulfillment_order: fulfillmentOrder } },
    );
    return result.fulfillment_order;
  }

  async function listFulfillmentOrders(
    orderId: number | string,
  ): Promise<ShopifyFulfillmentOrder[]> {
    const result = await request<{ fulfillment_orders: ShopifyFulfillmentOrder[] }>(
      'GET',
      `/orders/${orderId}/fulfillment_orders.json`,
    );
    return result.fulfillment_orders ?? [];
  }

  return {
    shop,
    apiVersion,
    baseUrl,
    request,
    graphql,
    getOrder,
    updateOrderFinancialStatus,
    createTransaction,
    createFulfillment,
    createFulfillmentOrder,
    listFulfillmentOrders,
  };
}