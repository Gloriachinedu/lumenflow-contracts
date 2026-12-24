export enum PaymentErrorCode {
  Unauthorized = 1,
  AdminAlreadySet = 2,
  InvalidAdminAddress = 3,
  InvalidNonce = 4,
  MerchantNotFound = 10,
  MerchantAlreadyRegistered = 11,
  MerchantInactive = 12,
  PaymentNotFound = 20,
  PaymentAlreadyExists = 21,
  InvalidAmount = 22,
  InvalidSignature = 23,
  PaymentExpired = 24,
  InsufficientBalance = 25,
  TokenNotAllowed = 26,
  AlreadyCancelled = 27,
  PaymentAlreadyCompleted = 28,
  SignatureExpired = 29,
  RefundNotFound = 30,
  RefundAlreadyExists = 31,
  RefundWindowExpired = 32,
  RefundExceedsOriginal = 33,
  RefundNotApproved = 34,
  RefundAlreadyCompleted = 35,
  TooManyRefunds = 36,
  RefundNotRejected = 37,
  DisputeAlreadyExists = 38,
  DisputeNotFound = 39,
  MultisigNotFound = 40,
  MultisigAlreadySigned = 41,
  MultisigAlreadyExecuted = 42,
  InsufficientSignatures = 43,
  MultisigAlreadyCancelled = 44,
  InvalidInput = 50,
  PaginationLimitExceeded = 51,
  BatchSizeExceeded = 52,
  InvalidTags = 53,
  BatchPartialFailure = 54,
  RpcTimeout = 70,
  RpcUnavailable = 71,
  EventPollerFailure = 72,
  DuplicateSubmission = 73,
  ClientDestroyed = 74,
  SubscriptionPlanAlreadyExists = 60,
  SubscriptionAlreadyExists = 61,
  SubscriptionPlanNotFound = 62,
  SubscriptionNotFound = 63,
  SubscriptionNotActive = 64,
  SubscriptionMaxCyclesReached = 65,
  SubscriptionIntervalNotElapsed = 66,
  ExceedsMerchantLimit = 70,
}

export const ERROR_MESSAGES: Record<PaymentErrorCode, string> = {
  [PaymentErrorCode.Unauthorized]: "You are not authorized to perform this action.",
  [PaymentErrorCode.AdminAlreadySet]: "The contract admin has already been initialized.",
  [PaymentErrorCode.InvalidAdminAddress]: "The provided admin address is invalid (must be an account, not a contract).",
  [PaymentErrorCode.InvalidNonce]: "The provided nonce does not match the expected value.",
  [PaymentErrorCode.MerchantNotFound]: "The specified merchant could not be found.",
  [PaymentErrorCode.MerchantAlreadyRegistered]: "This address is already registered as a merchant.",
  [PaymentErrorCode.MerchantInactive]: "The merchant is currently inactive and cannot accept payments.",
  [PaymentErrorCode.PaymentNotFound]: "The specified payment record could not be found.",
  [PaymentErrorCode.PaymentAlreadyExists]: "A payment with this order ID already exists.",
  [PaymentErrorCode.InvalidAmount]: "The payment amount must be greater than zero.",
  [PaymentErrorCode.InvalidSignature]: "The provided signature is invalid or does not match the public key.",
  [PaymentErrorCode.PaymentExpired]: "The payment request has expired.",
  [PaymentErrorCode.InsufficientBalance]: "The payer has insufficient balance for this transaction.",
  [PaymentErrorCode.TokenNotAllowed]: "The specified token is not accepted by the contract.",
  [PaymentErrorCode.AlreadyCancelled]: "This payment request has already been cancelled.",
  [PaymentErrorCode.PaymentAlreadyCompleted]: "This payment has already been completed and cannot be cancelled.",
  [PaymentErrorCode.SignatureExpired]: "The provided signature has expired.",
  [PaymentErrorCode.RefundNotFound]: "The specified refund record could not be found.",
  [PaymentErrorCode.RefundAlreadyExists]: "A refund with this ID already exists.",
  [PaymentErrorCode.RefundWindowExpired]: "The refund window (30 days) has expired for this payment.",
  [PaymentErrorCode.RefundExceedsOriginal]: "The refund amount exceeds the original payment amount.",
  [PaymentErrorCode.RefundNotApproved]: "The refund has not been approved by the merchant.",
  [PaymentErrorCode.RefundAlreadyCompleted]: "This refund has already been executed.",
  [PaymentErrorCode.TooManyRefunds]: "The maximum number of partial refunds for this order has been reached.",
  [PaymentErrorCode.RefundNotRejected]: "The refund cannot be disputed because it was not rejected.",
  [PaymentErrorCode.DisputeAlreadyExists]: "A dispute already exists for this refund.",
  [PaymentErrorCode.DisputeNotFound]: "The requested dispute was not found.",
  [PaymentErrorCode.MultisigNotFound]: "The specified multi-signature payment could not be found.",
  [PaymentErrorCode.MultisigAlreadySigned]: "This signer has already signed this payment.",
  [PaymentErrorCode.MultisigAlreadyExecuted]: "This multi-signature payment has already been executed.",
  [PaymentErrorCode.InsufficientSignatures]: "The payment does not have enough signatures to meet the threshold.",
  [PaymentErrorCode.MultisigAlreadyCancelled]: "This multi-signature payment has been cancelled.",
  [PaymentErrorCode.InvalidInput]: "One or more input fields are invalid or empty.",
  [PaymentErrorCode.PaginationLimitExceeded]: "The requested page size exceeds the maximum limit.",
  [PaymentErrorCode.BatchSizeExceeded]: "The payment batch exceeds the maximum size (10 items).",
  [PaymentErrorCode.InvalidTags]: "The provided tags exceed length or count limits.",
  [PaymentErrorCode.BatchPartialFailure]: "One or more items in the batch failed; see per-item error details.",
  [PaymentErrorCode.RpcTimeout]: "The RPC request timed out before a response was received.",
  [PaymentErrorCode.RpcUnavailable]: "The RPC node is currently unavailable.",
  [PaymentErrorCode.EventPollerFailure]: "The event poller failed to fetch events from the RPC node.",
  [PaymentErrorCode.DuplicateSubmission]: "A duplicate submission was detected and ignored.",
  [PaymentErrorCode.ClientDestroyed]: "This LumenFlowClient has been destroyed and can no longer be used.",
  [PaymentErrorCode.SubscriptionPlanAlreadyExists]: "A subscription plan with this ID already exists.",
  [PaymentErrorCode.SubscriptionAlreadyExists]: "A subscription with this ID already exists.",
  [PaymentErrorCode.SubscriptionPlanNotFound]: "The specified subscription plan could not be found.",
  [PaymentErrorCode.SubscriptionNotFound]: "The specified subscription could not be found.",
  [PaymentErrorCode.SubscriptionNotActive]: "The subscription is not active.",
  [PaymentErrorCode.SubscriptionMaxCyclesReached]: "The subscription has reached its maximum charging cycles.",
  [PaymentErrorCode.SubscriptionIntervalNotElapsed]: "The required interval between charges has not elapsed.",
  [PaymentErrorCode.ExceedsMerchantLimit]: "The payment amount exceeds the maximum payment amount configured for this merchant.",
};

export class LumenFlowError extends Error {
  public readonly code: number;
  public readonly retryable: boolean;
  public readonly details?: unknown;

  constructor(code: number, details?: unknown, retryable: boolean = false) {
    const message = ERROR_MESSAGES[code as PaymentErrorCode] || `An unknown error occurred (code: ${code})`;
    super(message);
    this.name = "LumenFlowError";
    this.code = code;
    this.retryable = retryable;
    this.details = details;
  }

  /**
   * Human-readable name of the error code (e.g. `"InvalidSignature"`), or
   * `"Unknown"` when the code is not a known {@link PaymentErrorCode}.
   */
  get codeName(): string {
    return PaymentErrorCode[this.code as PaymentErrorCode] ?? "Unknown";
  }

  /**
   * Localization-ready message key, e.g. `"error.invalidsignature"`.
   * Falls back to `"error.unknown"` for unrecognised codes.
   */
  get messageKey(): string {
    return `error.${this.codeName.toLowerCase()}`;
  }

  /**
   * Plain, JSON-safe representation of the error. Used by `JSON.stringify`
   * and when forwarding errors across process / network boundaries.
   */
  toJSON(): {
    name: string;
    code: number;
    codeName: string;
    message: string;
    messageKey: string;
    retryable: boolean;
    details?: unknown;
  } {
    const json: {
      name: string;
      code: number;
      codeName: string;
      message: string;
      messageKey: string;
      retryable: boolean;
      details?: unknown;
    } = {
      name: this.name,
      code: this.code,
      codeName: this.codeName,
      message: this.message,
      messageKey: this.messageKey,
      retryable: this.retryable,
    };
    if (this.details !== undefined) {
      json.details = this.details;
    }
    return json;
  }
}

/**
 * Per-item error entry produced by a partially failed batch operation.
 * `index` is the position of the failing item within the submitted batch.
 */
export interface BatchItemError {
  index: number;
  code: PaymentErrorCode;
  codeName: string;
  message: string;
  details?: unknown;
}

/**
 * Error raised when a batch operation fails for one or more (but not all)
 * items. `details` carries the per-item error list so callers can map each
 * failure back to the item that caused it.
 */
export class BatchPartialFailureError extends LumenFlowError {
  public readonly itemErrors: BatchItemError[];

  constructor(itemErrors: BatchItemError[], details?: unknown) {
    super(PaymentErrorCode.BatchPartialFailure, details ?? itemErrors);
    this.name = "BatchPartialFailureError";
    this.itemErrors = itemErrors;
  }

  /** Error codes of the failed items, in submission order. */
  get failedCodes(): PaymentErrorCode[] {
    return this.itemErrors.map((e) => e.code);
  }

  /** Indices of the failed items, in submission order. */
  get failedIndices(): number[] {
    return this.itemErrors.map((e) => e.index);
  }
}

/**
 * Builds a {@link BatchItemError} from a raw error code and batch index.
 */
export function batchItemError(index: number, code: number, details?: unknown): BatchItemError {
  const error = errorFromCode(code, details);
  const item: BatchItemError = {
    index,
    code: error.code,
    codeName: error.codeName,
    message: error.message,
  };
  if (details !== undefined) {
    item.details = details;
  }
  return item;
}

/**
 * Builds a {@link BatchPartialFailureError} from a list of raw per-item
 * failures (`{ index, code, details? }`).
 */
export function batchPartialFailure(
  failures: Array<{ index: number; code: number; details?: unknown }>,
): BatchPartialFailureError {
  return new BatchPartialFailureError(
    failures.map((f) => batchItemError(f.index, f.code, f.details)),
  );
}

abstract class ContractError extends LumenFlowError {
  protected constructor(code: PaymentErrorCode, details?: unknown) { super(code, details); }
}

/**
 * Error raised when the SDK or contract enforces a rate limit.
 * Retryable: the same request may succeed after a backoff.
 */
export class RateLimitError extends LumenFlowError {
  constructor(details?: unknown, code: number = PaymentErrorCode.PaginationLimitExceeded) {
    super(code, details, true);
    this.name = "RateLimitError";
  }
}

/**
 * Error raised when a signature fails verification.
 */
export class SignatureError extends LumenFlowError {
  constructor(details?: unknown, code: number = PaymentErrorCode.InvalidSignature) {
    super(code, details, false);
    this.name = "SignatureError";
  }
}

/**
 * Error raised when a requested resource cannot be found.
 */
export class NotFoundError extends LumenFlowError {
  constructor(details?: unknown, code: number = PaymentErrorCode.PaymentNotFound) {
    super(code, details, false);
    this.name = "NotFoundError";
  }
}

/**
 * Error raised for transport / connectivity failures.
 * Retryable: transient network failures may succeed on retry.
 */
export class NetworkError extends LumenFlowError {
  constructor(details?: unknown, code: number = PaymentErrorCode.InvalidInput) {
    super(code, details, true);
    this.name = "NetworkError";
  }
}

export class UnauthorizedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.Unauthorized, details); } }
export class AdminAlreadySetError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.AdminAlreadySet, details); } }
export class InvalidAdminAddressError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InvalidAdminAddress, details); } }
export class MerchantNotFoundError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MerchantNotFound, details); } }
export class MerchantAlreadyRegisteredError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MerchantAlreadyRegistered, details); } }
export class MerchantInactiveError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MerchantInactive, details); } }
export class PaymentNotFoundError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.PaymentNotFound, details); } }
export class PaymentAlreadyExistsError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.PaymentAlreadyExists, details); } }
export class InvalidAmountError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InvalidAmount, details); } }
export class InvalidSignatureError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InvalidSignature, details); } }
export class PaymentExpiredError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.PaymentExpired, details); } }
export class InsufficientBalanceError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InsufficientBalance, details); } }
export class TokenNotAllowedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.TokenNotAllowed, details); } }
export class AlreadyCancelledError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.AlreadyCancelled, details); } }
export class PaymentAlreadyCompletedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.PaymentAlreadyCompleted, details); } }
export class SignatureExpiredError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.SignatureExpired, details); } }
export class RefundNotFoundError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundNotFound, details); } }
export class RefundAlreadyExistsError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundAlreadyExists, details); } }
export class RefundWindowExpiredError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundWindowExpired, details); } }
export class RefundExceedsOriginalError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundExceedsOriginal, details); } }
export class RefundNotApprovedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundNotApproved, details); } }
export class RefundAlreadyCompletedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RefundAlreadyCompleted, details); } }
export class TooManyRefundsError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.TooManyRefunds, details); } }
export class MultisigNotFoundError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MultisigNotFound, details); } }
export class MultisigAlreadySignedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MultisigAlreadySigned, details); } }
export class MultisigAlreadyExecutedError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.MultisigAlreadyExecuted, details); } }
export class InsufficientSignaturesError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InsufficientSignatures, details); } }
export class InvalidInputError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InvalidInput, details); } }

/**
 * Thrown when a public SDK method receives invalid input, before any network
 * call is made. Carries the name of the offending field so callers can
 * highlight the exact parameter that failed validation.
 */
export class LumenFlowValidationError extends LumenFlowError {
  public readonly field: string;

  constructor(field: string, message?: string, details?: unknown) {
    const baseMessage = message ?? ERROR_MESSAGES[PaymentErrorCode.InvalidInput];
    super(PaymentErrorCode.InvalidInput, {
      field,
      ...(details === undefined ? {} : { details }),
    });
    this.name = "LumenFlowValidationError";
    this.field = field;
    this.message = `Invalid input for "${field}": ${baseMessage}`;
  }
}
export class PaginationLimitExceededError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.PaginationLimitExceeded, details); } }
export class BatchSizeExceededError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.BatchSizeExceeded, details); } }
export class InvalidTagsError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.InvalidTags, details); } }
export class RpcTimeoutError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RpcTimeout, details); } }
export class RpcUnavailableError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.RpcUnavailable, details); } }
export class EventPollerFailureError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.EventPollerFailure, details); } }
export class DuplicateSubmissionError extends ContractError { constructor(details?: unknown) { super(PaymentErrorCode.DuplicateSubmission, details); } }

/**
 * Thrown when the deployed contract version is incompatible with the SDK
 * version and the client was initialized with `strict: true`.
 *
 * Not tied to a contract error code, so it extends {@link LumenFlowError}
 * directly and carries the compared versions in `details`.
 */
/**
 * Thrown when the client is initialized with an invalid configuration
 * (e.g. a malformed RPC URL, an invalid contract ID, or an empty network
 * passphrase). Carries the name of the offending config field in `field`.
 */
export class LumenFlowConfigError extends LumenFlowError {
  public readonly field: string;

  constructor(field: string, message?: string, details?: unknown) {
    const baseMessage = message ?? ERROR_MESSAGES[PaymentErrorCode.InvalidInput];
    super(PaymentErrorCode.InvalidInput, {
      field,
      ...(details === undefined ? {} : { details }),
    });
    this.name = "LumenFlowConfigError";
    this.field = field;
    this.message = `Invalid configuration for "${field}": ${baseMessage}`;
  }
}

export class VersionMismatchError extends LumenFlowError {
  public readonly sdkVersion: string;
  public readonly contractVersion: string;

  constructor(
    sdkVersion: string,
    contractVersion: string,
    details?: { sdkVersion?: string; contractVersion?: string; reason?: string },
  ) {
    super(
      PaymentErrorCode.InvalidInput,
      details ?? { sdkVersion, contractVersion },
    );
    this.name = "VersionMismatchError";
    this.sdkVersion = sdkVersion;
    this.contractVersion = contractVersion;
    this.message =
      `SDK version ${sdkVersion} is incompatible with deployed contract version ${contractVersion}. ` +
      `The SDK and contract minor versions must match.`;
  }
}

export const ERROR_TYPES: Record<PaymentErrorCode, new (details?: unknown) => LumenFlowError> = {
  [PaymentErrorCode.Unauthorized]: UnauthorizedError, [PaymentErrorCode.AdminAlreadySet]: AdminAlreadySetError, [PaymentErrorCode.InvalidAdminAddress]: InvalidAdminAddressError,
  [PaymentErrorCode.MerchantNotFound]: MerchantNotFoundError, [PaymentErrorCode.MerchantAlreadyRegistered]: MerchantAlreadyRegisteredError, [PaymentErrorCode.MerchantInactive]: MerchantInactiveError,
  [PaymentErrorCode.PaymentNotFound]: PaymentNotFoundError, [PaymentErrorCode.PaymentAlreadyExists]: PaymentAlreadyExistsError, [PaymentErrorCode.InvalidAmount]: InvalidAmountError,
  [PaymentErrorCode.InvalidSignature]: InvalidSignatureError, [PaymentErrorCode.PaymentExpired]: PaymentExpiredError, [PaymentErrorCode.InsufficientBalance]: InsufficientBalanceError, [PaymentErrorCode.TokenNotAllowed]: TokenNotAllowedError,
  [PaymentErrorCode.AlreadyCancelled]: AlreadyCancelledError, [PaymentErrorCode.PaymentAlreadyCompleted]: PaymentAlreadyCompletedError, [PaymentErrorCode.SignatureExpired]: SignatureExpiredError,
  [PaymentErrorCode.RefundNotFound]: RefundNotFoundError, [PaymentErrorCode.RefundAlreadyExists]: RefundAlreadyExistsError, [PaymentErrorCode.RefundWindowExpired]: RefundWindowExpiredError,
  [PaymentErrorCode.RefundExceedsOriginal]: RefundExceedsOriginalError, [PaymentErrorCode.RefundNotApproved]: RefundNotApprovedError, [PaymentErrorCode.RefundAlreadyCompleted]: RefundAlreadyCompletedError, [PaymentErrorCode.TooManyRefunds]: TooManyRefundsError,
  [PaymentErrorCode.MultisigNotFound]: MultisigNotFoundError, [PaymentErrorCode.MultisigAlreadySigned]: MultisigAlreadySignedError, [PaymentErrorCode.MultisigAlreadyExecuted]: MultisigAlreadyExecutedError, [PaymentErrorCode.InsufficientSignatures]: InsufficientSignaturesError,
  [PaymentErrorCode.InvalidInput]: InvalidInputError, [PaymentErrorCode.PaginationLimitExceeded]: PaginationLimitExceededError, [PaymentErrorCode.BatchSizeExceeded]: BatchSizeExceededError, [PaymentErrorCode.InvalidTags]: InvalidTagsError,
  [PaymentErrorCode.BatchPartialFailure]: BatchPartialFailureError, [PaymentErrorCode.RpcTimeout]: RpcTimeoutError, [PaymentErrorCode.RpcUnavailable]: RpcUnavailableError,
  [PaymentErrorCode.EventPollerFailure]: EventPollerFailureError, [PaymentErrorCode.DuplicateSubmission]: DuplicateSubmissionError,
};

/**
 * Maps a contract error code to the appropriate SDK error class.
 * Signature codes map to {@link SignatureError}, not-found codes to
 * {@link NotFoundError}, and pagination/rate-limit codes to
 * {@link RateLimitError}. Unknown codes fall back to {@link LumenFlowError}.
 */
export function errorFromCode(code: number, details?: unknown): LumenFlowError {
  switch (code) {
    case PaymentErrorCode.InvalidSignature:
      return new SignatureError(details, code);
    case PaymentErrorCode.MerchantNotFound:
    case PaymentErrorCode.PaymentNotFound:
    case PaymentErrorCode.RefundNotFound:
    case PaymentErrorCode.DisputeNotFound:
    case PaymentErrorCode.MultisigNotFound:
    case PaymentErrorCode.SubscriptionPlanNotFound:
    case PaymentErrorCode.SubscriptionNotFound:
      return new NotFoundError(details, code);
    case PaymentErrorCode.PaginationLimitExceeded:
      return new RateLimitError(details, code);
    default:
      break;
  }
  const ErrorType = ERROR_TYPES[code as PaymentErrorCode];
  return ErrorType ? new ErrorType(details) : new LumenFlowError(code, details);
}

/**
 * RFC 7807 Problem Details payload as returned by the backend API.
 * `type` is a URI pointing to documentation for the error, and `instance`
 * carries the request correlation ID.
 */
export interface ProblemDetails {
  type?: string;
  title?: string;
  status?: number;
  detail?: string;
  instance?: string;
  code?: number;
  [key: string]: unknown;
}

/** Base URI used for generated problem-type documentation links. */
export const PROBLEM_TYPE_BASE_URI = "https://docs.lumenflow.io/errors/";

/**
 * Maps a problem-type slug (e.g. `"invalid-signature"`) to its
 * {@link PaymentErrorCode}. Keys are lower-case, hyphenated code names.
 */
export const PROBLEM_TYPE_CODES: Record<string, PaymentErrorCode> = Object.fromEntries(
  Object.entries(PaymentErrorCode)
    .filter(([, value]) => typeof value === "number")
    .map(([name, value]) => [
      name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").toLowerCase(),
      value as PaymentErrorCode,
    ]),
);

/**
 * Builds the documentation URI for a given error code.
 */
export function problemTypeForCode(code: number): string {
  const name = PaymentErrorCode[code as PaymentErrorCode];
  if (!name) {
    return `${PROBLEM_TYPE_BASE_URI}unknown`;
  }
  const slug = name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").toLowerCase();
  return `${PROBLEM_TYPE_BASE_URI}${slug}`;
}

/**
 * Extracts the problem-type slug from a `type` URI (or bare slug).
 * Returns `undefined` when the value is empty.
 */
export function problemTypeSlug(type: string | undefined): string | undefined {
  if (!type) return undefined;
  const trimmed = type.trim();
  if (!trimmed) return undefined;
  const withoutFragment = trimmed.split("#")[0].split("?")[0];
  const segments = withoutFragment.split("/").filter(Boolean);
  const last = segments.length > 0 ? segments[segments.length - 1] : withoutFragment;
  return last.toLowerCase();
}

/**
 * Resolves a problem-type URI/slug to a {@link PaymentErrorCode}, or
 * `undefined` when it is not recognised.
 */
export function codeFromProblemType(type: string | undefined): PaymentErrorCode | undefined {
  const slug = problemTypeSlug(type);
  if (!slug) return undefined;
  return PROBLEM_TYPE_CODES[slug];
}

/**
 * Maps an RFC 7807 Problem Details response to the appropriate SDK error.
 *
 * The `type` URI is used to resolve the error code; when it is absent or
 * unrecognised, the mapper falls back to the legacy `code` field and then to
 * the HTTP `status`. The `instance` (correlation ID) and `detail` are
 * preserved in the resulting error's `details`.
 */
export function errorFromProblemDetails(problem: ProblemDetails): LumenFlowError {
  const { type, title, status, detail, instance, code, ...rest } = problem;

  let resolvedCode: number | undefined = codeFromProblemType(type);
  if (resolvedCode === undefined && typeof code === "number") {
    resolvedCode = code;
  }
  if (resolvedCode === undefined && typeof status === "number") {
    resolvedCode = statusToErrorCode(status);
  }
  if (resolvedCode === undefined) {
    resolvedCode = PaymentErrorCode.InvalidInput;
  }

  const details: Record<string, unknown> = { ...rest };
  if (type !== undefined) details.type = type;
  if (title !== undefined) details.title = title;
  if (status !== undefined) details.status = status;
  if (detail !== undefined) details.detail = detail;
  if (instance !== undefined) details.instance = instance;

  const error = errorFromCode(resolvedCode, details);
  if (detail) {
    error.message = detail;
  } else if (title && !ERROR_MESSAGES[resolvedCode as PaymentErrorCode]) {
    error.message = title;
  }
  return error;
}

function statusToErrorCode(status: number): PaymentErrorCode {
  switch (status) {
    case 401:
    case 403:
      return PaymentErrorCode.Unauthorized;
    case 404:
      return PaymentErrorCode.PaymentNotFound;
    case 409:
      return PaymentErrorCode.PaymentAlreadyExists;
    case 429:
      return PaymentErrorCode.PaginationLimitExceeded;
    case 400:
    case 422:
      return PaymentErrorCode.InvalidInput;
    default:
      return PaymentErrorCode.InvalidInput;
  }
}

/**
 * Thrown when a polling helper (e.g. `waitForRefundConfirmation`) does not
 * observe the expected state within the configured timeout.
 */
export class TimeoutError extends Error {
  public readonly timeoutMs: number;
  public readonly details?: unknown;

  constructor(timeoutMs: number, details?: unknown) {
    super(`Operation timed out after ${timeoutMs}ms.`);
    this.name = "TimeoutError";
    this.timeoutMs = timeoutMs;
    this.details = details;
  }

  toJSON(): { name: string; message: string; timeoutMs: number; details?: unknown } {
    const json: { name: string; message: string; timeoutMs: number; details?: unknown } = {
      name: this.name,
      message: this.message,
      timeoutMs: this.timeoutMs,
    };
    if (this.details !== undefined) {
      json.details = this.details;
    }
    return json;
  }
}
