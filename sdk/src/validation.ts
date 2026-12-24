import { LumenFlowError, LumenFlowValidationError, PaymentErrorCode } from './errors';

const STELLAR_ADDRESS_REGEX = /^G[A-Z2-7]{55}$/;

export function isValidOrderId(value: unknown): value is string {
  return typeof value === 'string' && value.trim().length > 0;
}

export function isValidAddress(value: unknown): value is string {
  return typeof value === 'string' && STELLAR_ADDRESS_REGEX.test(value);
}

export function assertNonEmptyString(value: unknown, field: string): string {
  if (!isValidOrderId(value)) {
    throw new LumenFlowValidationError(field, `${field} must be a non-empty string`);
  }
  return value;
}

export function assertPositiveAmount(value: unknown, field: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value <= 0) {
    throw new LumenFlowValidationError(field, `${field} must be a positive number`);
  }
  return value;
}

export function assertTokenAddress(value: unknown, field: string): string {
  if (!isValidAddress(value)) {
    throw new LumenFlowValidationError(field, `${field} must be a valid Stellar address`);
  }
  return value;
}

export function assertStellarAddress(value: unknown, field: string): string {
  if (!isValidAddress(value)) {
    throw new LumenFlowValidationError(field, `${field} must be a valid Stellar address`);
  }
  return value;
}

export function validateProcessPaymentInput(options: {
  orderId?: unknown;
  amount?: unknown;
  tokenAddress?: unknown;
}): void {
  assertNonEmptyString(options.orderId, 'orderId');
  assertPositiveAmount(options.amount, 'amount');
  assertTokenAddress(options.tokenAddress, 'tokenAddress');
}

export function validateRegisterMerchantInput(options: {
  name?: unknown;
  address?: unknown;
}): void {
  assertNonEmptyString(options.name, 'name');
  assertStellarAddress(options.address, 'address');
}

export function validateContractFields(options: {
  orderId?: unknown;
  tokenAddress?: unknown;
  payerAddress?: unknown;
  merchantAddress?: unknown;
}): void {
  if (options.orderId !== undefined && !isValidOrderId(options.orderId)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'orderId must be a non-empty string');
  }

  if (options.tokenAddress !== undefined && !isValidAddress(options.tokenAddress)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'tokenAddress must be a valid Stellar address');
  }

  if (options.payerAddress !== undefined && !isValidAddress(options.payerAddress)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'payerAddress must be a valid Stellar address');
  }

  if (options.merchantAddress !== undefined && !isValidAddress(options.merchantAddress)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'merchantAddress must be a valid Stellar address');
  }
}

export interface BatchPaymentItem {
  orderId: string;
  amount: number;
  tokenAddress: string;
  payerAddress?: string;
  merchantAddress?: string;
}

export interface BatchPaymentValidationResult {
  valid: boolean;
  errors: string[];
  /** Source of the validation result: 'turret' when the off-chain Turret check ran, 'local' otherwise. */
  source: 'turret' | 'local';
}

export interface ValidateBatchPaymentOptions {
  /**
   * Optional Stellar Turret endpoint used for off-chain pre-flight validation.
   * When set, the batch payload is POSTed to this endpoint and its result is
   * returned. When unset, or when the Turret call fails (network error,
   * non-2xx response, malformed payload, timeout), validation transparently
   * falls back to local/on-chain checks.
   */
  turretEndpoint?: string;
  /** Timeout in milliseconds for the Turret request (default: 5000). */
  turretTimeoutMs?: number;
}

const DEFAULT_TURRET_TIMEOUT_MS = 5000;

/**
 * Locally validates a batch payment payload (on-chain-equivalent pre-flight checks).
 */
export function validateBatchPaymentLocally(items: unknown): BatchPaymentValidationResult {
  const errors: string[] = [];

  if (!Array.isArray(items)) {
    return { valid: false, errors: ['batch must be an array of payments'], source: 'local' };
  }

  if (items.length === 0) {
    return { valid: false, errors: ['batch must contain at least one payment'], source: 'local' };
  }

  items.forEach((item, index) => {
    if (typeof item !== 'object' || item === null) {
      errors.push(`batch[${index}] must be an object`);
      return;
    }

    const entry = item as Record<string, unknown>;

    if (!isValidOrderId(entry.orderId)) {
      errors.push(`batch[${index}].orderId must be a non-empty string`);
    }

    if (typeof entry.amount !== 'number' || !Number.isFinite(entry.amount) || entry.amount <= 0) {
      errors.push(`batch[${index}].amount must be a positive number`);
    }

    if (!isValidAddress(entry.tokenAddress)) {
      errors.push(`batch[${index}].tokenAddress must be a valid Stellar address`);
    }

    if (entry.payerAddress !== undefined && !isValidAddress(entry.payerAddress)) {
      errors.push(`batch[${index}].payerAddress must be a valid Stellar address`);
    }

    if (entry.merchantAddress !== undefined && !isValidAddress(entry.merchantAddress)) {
      errors.push(`batch[${index}].merchantAddress must be a valid Stellar address`);
    }
  });

  return { valid: errors.length === 0, errors, source: 'local' };
}

/**
 * Validates a batch payment payload.
 *
 * When `options.turretEndpoint` is configured, the payload is sent to the
 * Stellar Turret endpoint for off-chain pre-flight validation and the Turret
 * result is returned. If the endpoint is not configured, or if the Turret call
 * fails for any reason (network error, timeout, non-2xx status, invalid JSON,
 * or an unexpected response shape), this function falls back to local
 * validation so callers always receive a deterministic result.
 */
export async function validateBatchPayment(
  items: unknown,
  options: ValidateBatchPaymentOptions = {},
): Promise<BatchPaymentValidationResult> {
  const { turretEndpoint, turretTimeoutMs = DEFAULT_TURRET_TIMEOUT_MS } = options;

  if (turretEndpoint) {
    const controller = typeof AbortController !== 'undefined' ? new AbortController() : undefined;
    const timeoutId =
      controller !== undefined
        ? setTimeout(() => controller.abort(), turretTimeoutMs)
        : undefined;

    try {
      const response = await fetch(turretEndpoint, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ payments: items }),
        signal: controller?.signal,
      });

      if (!response.ok) {
        throw new Error(`Turret responded with status ${response.status}`);
      }

      const payload = (await response.json()) as Partial<BatchPaymentValidationResult> | null;

      if (
        payload === null ||
        typeof payload !== 'object' ||
        typeof payload.valid !== 'boolean' ||
        !Array.isArray(payload.errors)
      ) {
        throw new Error('Turret returned a malformed validation payload');
      }

      return {
        valid: payload.valid,
        errors: payload.errors.map((e) => String(e)),
        source: 'turret',
      };
    } catch {
      // Fall back to local validation on any Turret failure.
      return validateBatchPaymentLocally(items);
    } finally {
      if (timeoutId !== undefined) {
        clearTimeout(timeoutId);
      }
    }
  }

  return validateBatchPaymentLocally(items);
}

export interface BatchPaymentItemLike {
  orderId?: unknown;
  amount?: unknown;
  tokenAddress?: unknown;
  merchantAddress?: unknown;
  memo?: unknown;
  signature?: unknown;
  merchantPublicKey?: unknown;
}

export function validateBatchPaymentItem(item: BatchPaymentItemLike, index: number): void {
  const fieldPrefix = `items[${index}]`;

  if (!isValidOrderId(item.orderId)) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.orderId`,
      `${fieldPrefix}.orderId must be a non-empty string`,
    );
  }

  if (typeof item.amount !== 'bigint' || item.amount <= 0n) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.amount`,
      `${fieldPrefix}.amount must be a positive bigint`,
    );
  }

  if (!isValidAddress(item.tokenAddress)) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.tokenAddress`,
      `${fieldPrefix}.tokenAddress must be a valid Stellar address`,
    );
  }

  if (!isValidAddress(item.merchantAddress)) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.merchantAddress`,
      `${fieldPrefix}.merchantAddress must be a valid Stellar address`,
    );
  }

  if (typeof item.memo !== 'string' || item.memo.trim().length === 0) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.memo`,
      `${fieldPrefix}.memo must be a non-empty string`,
    );
  }

  if (!Buffer.isBuffer(item.signature)) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.signature`,
      `${fieldPrefix}.signature must be a Buffer`,
    );
  }

  if (typeof item.merchantPublicKey !== 'string' || item.merchantPublicKey.trim().length === 0) {
    throw new LumenFlowValidationError(
      `${fieldPrefix}.merchantPublicKey`,
      `${fieldPrefix}.merchantPublicKey must be a non-empty string`,
    );
  }
}

export function assertNoDuplicateOrderIds(items: ReadonlyArray<{ orderId?: unknown }>): void {
  const seen = new Set<string>();

  for (let i = 0; i < items.length; i += 1) {
    const orderId = items[i]?.orderId;
    if (typeof orderId !== 'string') {
      continue;
    }

    if (seen.has(orderId)) {
      throw new LumenFlowValidationError(
        `items[${i}].orderId`,
        `Duplicate orderId "${orderId}" detected at items[${i}]`,
      );
    }

    seen.add(orderId);
  }
}

export function assertBatchSizeWithinLimit(count: number, maxBatchSize: number): void {
  if (count > maxBatchSize) {
    throw new LumenFlowValidationError(
      'items',
      `Batch size ${count} exceeds MAX_BATCH_SIZE (${maxBatchSize})`,
    );
  }
}