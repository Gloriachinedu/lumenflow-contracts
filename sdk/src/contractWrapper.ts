import { LumenFlowError, PaymentErrorCode } from './errors';

// Type-only imports are erased at compile time and never pull Stellar SDK XDR
// types into the initial bundle.
import type { ContractCallOptions as LazyContractCallOptions } from './contractWrapper';

export interface ContractCallOptions {
  rpcUrl: string;
  network?: string;
  method: string;
  params: Record<string, unknown>;
}

export interface DisputeRecord {
  dispute_id: number | string;
  payment_id: number | string;
  status: string;
  outcome?: string | null;
  [key: string]: unknown;
}

export interface GetDisputeParams {
  dispute_id: number | string;
}

const DISPUTE_NOT_FOUND_CODES = new Set<number | string>([
  PaymentErrorCode.DisputeNotFound,
  'DisputeNotFound',
  'dispute_not_found',
]);

function isDisputeNotFoundError(err: { code?: number | string; message?: string }): boolean {
  if (err.code !== undefined && DISPUTE_NOT_FOUND_CODES.has(err.code)) return true;
  if (typeof err.message === 'string' && /dispute\s*not\s*found/i.test(err.message)) return true;
  return false;
/**
 * Parameters for the `get_pending_multisig_payments` contract entrypoint.
 *
 * `cursor` maps to the contract's `Option<String>` (serialized as `null` when
 * absent) and `limit` maps to the contract's `u32`.
 */
export interface PendingMultisigPaymentsParams {
  signer: string;
  cursor?: string | null;
  limit?: number;
}

export interface MultisigPaymentRecord {
  id: string;
  signer?: string;
  signers?: string[];
  signedBy?: string[];
  amount?: string;
  recipient?: string;
  [key: string]: unknown;
}

export interface PendingMultisigPaymentsPage {
  payments: MultisigPaymentRecord[];
  nextCursor: string | null;
  hasMore?: boolean;
  [key: string]: unknown;
}

const MAX_U32 = 0xffffffff;

/**
 * Normalizes `get_pending_multisig_payments` params so the `Option<String>`
 * cursor is always explicitly serialized (as `null` when unset) and the `u32`
 * limit is validated and coerced to a number.
 */
export function buildPendingMultisigPaymentsParams(
  params: PendingMultisigPaymentsParams,
): Record<string, unknown> {
  if (!params || typeof params.signer !== 'string' || params.signer.length === 0) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'signer is required');
  }

  const cursor = params.cursor === undefined || params.cursor === null || params.cursor === ''
    ? null
    : String(params.cursor);

  let limit: number | undefined;
  if (params.limit !== undefined && params.limit !== null) {
    const parsed = Number(params.limit);
    if (!Number.isInteger(parsed) || parsed < 0 || parsed > MAX_U32) {
      throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'limit must be a u32 integer');
    }
    limit = parsed;
  }

  const normalized: Record<string, unknown> = { signer: params.signer, cursor };
  if (limit !== undefined) normalized.limit = limit;
  return normalized;
}

/**
 * Decodes the raw RPC result of `get_pending_multisig_payments` into a
 * normalized page shape, tolerating both camelCase and snake_case keys.
 */
export function decodePendingMultisigPaymentsPage(result: unknown): PendingMultisigPaymentsPage {
  if (result === null || typeof result !== 'object') {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid pending multisig payments page');
  }

  const raw = result as Record<string, unknown>;
  const rawPayments = raw.payments ?? raw.items ?? [];
  if (!Array.isArray(rawPayments)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid pending multisig payments list');
  }

  const rawCursor = raw.nextCursor ?? raw.next_cursor ?? null;
  const nextCursor = rawCursor === null || rawCursor === undefined ? null : String(rawCursor);

  const hasMore = typeof raw.hasMore === 'boolean'
    ? raw.hasMore
    : typeof raw.has_more === 'boolean'
      ? raw.has_more
      : nextCursor !== null;

  return {
    ...raw,
    payments: rawPayments as MultisigPaymentRecord[],
    nextCursor,
    hasMore,
  };
}

export interface ContractCallResponse<T = unknown> {
  result: T;
  error?: any;
}

export function normalizeContractError(error: unknown): LumenFlowError {
  if (error instanceof LumenFlowError) return error;

  if (typeof error === 'object' && error !== null) {
    const err = error as { code?: number | string; message?: string };
    if (isDisputeNotFoundError(err)) {
      return new LumenFlowError(PaymentErrorCode.DisputeNotFound, err.message || undefined);
    }
    if (typeof err.code === 'number' && err.code in PaymentErrorCode) {
      return new LumenFlowError(err.code as PaymentErrorCode, err.message || undefined);
    }
    if ('message' in err && typeof err.message === 'string') {
      return new LumenFlowError(PaymentErrorCode.InvalidInput, err.message);
    }
  }

  if (error instanceof Error) {
    return new LumenFlowError(PaymentErrorCode.InvalidInput, error.message);
  }

  return new LumenFlowError(PaymentErrorCode.InvalidInput, String(error));
}

export interface ContractWrapperModule {
  callContract: <T = unknown>(options: LazyContractCallOptions) => Promise<ContractCallResponse<T>>;
  normalizeContractError: (error: unknown) => LumenFlowError;
}

let contractWrapperPromise: Promise<ContractWrapperModule> | null = null;

/**
 * Lazily loads the contract wrapper module on first use and caches the
 * resulting promise so subsequent calls reuse the same module instance.
 *
 * The dynamic `import()` keeps Stellar SDK XDR types (and any other heavy
 * dependencies of the wrapper) out of the initial bundle for browser
 * consumers.
 */
export function getContractWrapper(): Promise<ContractWrapperModule> {
  if (!contractWrapperPromise) {
    contractWrapperPromise = import('./contractWrapper').then((mod) => ({
      callContract: mod.callContract as ContractWrapperModule['callContract'],
      normalizeContractError: mod.normalizeContractError,
    }));
  }
  return contractWrapperPromise;
}

export async function callContract<T = unknown>(options: ContractCallOptions): Promise<ContractCallResponse<T>> {
  if (!options.rpcUrl) throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'rpcUrl is required');
  if (!options.method) throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'method is required');
  if (!options.params || typeof options.params !== 'object') {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'params must be an object');
  }

  const params = options.method === 'get_pending_multisig_payments'
    ? buildPendingMultisigPaymentsParams(options.params as unknown as PendingMultisigPaymentsParams)
    : options.params;

  const body = {
    jsonrpc: '2.0',
    id: 1,
    method: options.method,
    params,
  };

  let response: Response;
  try {
    response = await fetch(options.rpcUrl, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
  } catch (err) {
    throw normalizeContractError(err);
  }

  let parsed: any;
  try {
    parsed = await response.json();
  } catch (err) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'Invalid JSON response from contract RPC');
  }

  if (parsed.error) {
    throw normalizeContractError(parsed.error);
  }

  if (!('result' in parsed)) {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'RPC response missing result field');
  }

  if (options.method === 'get_pending_multisig_payments') {
    return { result: decodePendingMultisigPaymentsPage(parsed.result) as unknown as T };
  }

  return { result: parsed.result };
}

/**
 * Read-only helper that queries the status of a specific dispute.
 *
 * Invokes the contract's `get_dispute` entrypoint and normalizes
 * `DisputeNotFound` errors into a `LumenFlowError` with
 * `PaymentErrorCode.DisputeNotFound`.
 */
export async function getDispute(
  rpcUrl: string,
  disputeId: number | string,
  network?: string,
): Promise<DisputeRecord> {
  if (disputeId === undefined || disputeId === null || disputeId === '') {
    throw new LumenFlowError(PaymentErrorCode.InvalidInput, 'dispute_id is required');
  }

  const response = await callContract<DisputeRecord>({
    rpcUrl,
    network,
    method: 'get_dispute',
    params: { dispute_id: disputeId },
  });

  return response.result;
}
