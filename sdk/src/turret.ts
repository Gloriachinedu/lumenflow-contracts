/**
 * Stellar Turret integration prototype for off-chain pre-flight checks.
 *
 * A Stellar Turret is an off-chain service that exposes signed, verifiable
 * functions which can be invoked over HTTP. This module provides a prototype
 * Turret function that validates a batch payment payload, plus a small client
 * helper that POSTs the payload to a configured Turret endpoint and parses the
 * response into typed result/error shapes.
 *
 * See docs/ARCHITECTURE.md for the ADR evaluating Turret vs. on-chain
 * computation for pre-flight checks.
 */

/** A single payment entry within a batch payment payload. */
export interface BatchPaymentEntry {
  /** Destination Stellar account (G... address). */
  destination: string;
  /** Amount to send, as a decimal string (e.g. "10.5000000"). */
  amount: string;
  /** Optional asset code; defaults to native XLM when omitted. */
  assetCode?: string;
  /** Optional asset issuer (required for non-native assets). */
  assetIssuer?: string;
  /** Optional memo attached to the payment. */
  memo?: string;
}

/** Payload describing a batch payment to be validated. */
export interface BatchPaymentPayload {
  /** Source Stellar account (G... address) funding the batch. */
  source: string;
  /** Payments to be included in the batch. */
  payments: BatchPaymentEntry[];
  /** Optional network passphrase the batch targets. */
  networkPassphrase?: string;
  /** Optional maximum number of payments allowed in a single batch. */
  maxPayments?: number;
}

/** A single validation issue reported by the Turret function. */
export interface TurretValidationIssue {
  /** Machine-readable issue code (e.g. "INVALID_DESTINATION"). */
  code: string;
  /** Human-readable description of the issue. */
  message: string;
  /** Index of the offending payment entry, when applicable. */
  paymentIndex?: number;
  /** Field path associated with the issue, when applicable. */
  field?: string;
}

/** Result returned by the Turret batch payment validation function. */
export interface TurretValidationResult {
  /** Whether the batch payment payload passed all checks. */
  valid: boolean;
  /** List of validation issues; empty when `valid` is true. */
  issues: TurretValidationIssue[];
  /** Optional total amount across all payments, as a decimal string. */
  totalAmount?: string;
  /** Optional identifier of the Turret function that produced the result. */
  functionName?: string;
  /** Optional timestamp (ISO 8601) when the check was performed. */
  checkedAt?: string;
}

/** Error shape returned when a Turret request fails. */
export interface TurretError {
  /** Machine-readable error code. */
  code: string;
  /** Human-readable error message. */
  message: string;
  /** HTTP status code, when the failure came from an HTTP response. */
  status?: number;
  /** Underlying cause, when available. */
  cause?: unknown;
}

/** Configuration for the Turret client helper. */
export interface TurretClientConfig {
  /** Base URL of the Turret endpoint (e.g. "https://turret.example.com"). */
  endpoint: string;
  /** Name of the Turret function to invoke. Defaults to "validateBatchPayment". */
  functionName?: string;
  /** Optional API key or bearer token sent with requests. */
  apiKey?: string;
  /** Request timeout in milliseconds. Defaults to 10000. */
  timeoutMs?: number;
  /** Optional custom fetch implementation (useful for testing). */
  fetchImpl?: typeof fetch;
}

/** Discriminated union returned by the Turret client helper. */
export type TurretClientResponse =
  | { ok: true; result: TurretValidationResult }
  | { ok: false; error: TurretError };

const DEFAULT_FUNCTION_NAME = "validateBatchPayment";
const DEFAULT_TIMEOUT_MS = 10000;

const STELLAR_ADDRESS_REGEX = /^G[A-Z2-7]{55}$/;
const AMOUNT_REGEX = /^\d+(\.\d+)?$/;

/**
 * Prototype Turret function that validates a batch payment payload.
 *
 * This is a pure, deterministic function intended to be run inside a Turret
 * (or locally as a fallback). It performs lightweight structural and
 * eligibility checks that would be too expensive to run on-chain for large
 * batches.
 */
export function validateBatchPaymentPayload(
  payload: BatchPaymentPayload
): TurretValidationResult {
  const issues: TurretValidationIssue[] = [];

  if (!payload || typeof payload !== "object") {
    return {
      valid: false,
      issues: [
        {
          code: "INVALID_PAYLOAD",
          message: "Batch payment payload must be an object.",
        },
      ],
      functionName: DEFAULT_FUNCTION_NAME,
      checkedAt: new Date().toISOString(),
    };
  }

  if (!payload.source || !STELLAR_ADDRESS_REGEX.test(payload.source)) {
    issues.push({
      code: "INVALID_SOURCE",
      message: "Source account must be a valid Stellar address.",
      field: "source",
    });
  }

  if (!Array.isArray(payload.payments) || payload.payments.length === 0) {
    issues.push({
      code: "EMPTY_BATCH",
      message: "Batch must contain at least one payment.",
      field: "payments",
    });
  }

  const maxPayments = payload.maxPayments ?? 100;
  if (Array.isArray(payload.payments) && payload.payments.length > maxPayments) {
    issues.push({
      code: "BATCH_TOO_LARGE",
      message: `Batch contains ${payload.payments.length} payments, exceeding the maximum of ${maxPayments}.`,
      field: "payments",
    });
  }

  let total = 0;

  if (Array.isArray(payload.payments)) {
    payload.payments.forEach((payment, index) => {
      if (!payment || typeof payment !== "object") {
        issues.push({
          code: "INVALID_PAYMENT",
          message: "Payment entry must be an object.",
          paymentIndex: index,
        });
        return;
      }

      if (
        !payment.destination ||
        !STELLAR_ADDRESS_REGEX.test(payment.destination)
      ) {
        issues.push({
          code: "INVALID_DESTINATION",
          message: "Destination must be a valid Stellar address.",
          paymentIndex: index,
          field: "destination",
        });
      }

      if (
        payment.destination &&
        payment.destination === payload.source
      ) {
        issues.push({
          code: "SELF_PAYMENT",
          message: "Destination cannot be the same as the source account.",
          paymentIndex: index,
          field: "destination",
        });
      }

      if (
        typeof payment.amount !== "string" ||
        !AMOUNT_REGEX.test(payment.amount) ||
        Number(payment.amount) <= 0
      ) {
        issues.push({
          code: "INVALID_AMOUNT",
          message: "Amount must be a positive decimal string.",
          paymentIndex: index,
          field: "amount",
        });
      } else {
        total += Number(payment.amount);
      }

      const hasAssetCode = Boolean(payment.assetCode);
      const hasAssetIssuer = Boolean(payment.assetIssuer);

      if (hasAssetCode !== hasAssetIssuer) {
        issues.push({
          code: "INCOMPLETE_ASSET",
          message:
            "Both assetCode and assetIssuer must be provided for non-native assets.",
          paymentIndex: index,
          field: hasAssetCode ? "assetIssuer" : "assetCode",
        });
      }

      if (
        hasAssetIssuer &&
        !STELLAR_ADDRESS_REGEX.test(payment.assetIssuer as string)
      ) {
        issues.push({
          code: "INVALID_ASSET_ISSUER",
          message: "Asset issuer must be a valid Stellar address.",
          paymentIndex: index,
          field: "assetIssuer",
        });
      }
    });
  }

  return {
    valid: issues.length === 0,
    issues,
    totalAmount: total > 0 ? total.toFixed(7) : undefined,
    functionName: DEFAULT_FUNCTION_NAME,
    checkedAt: new Date().toISOString(),
  };
}

/**
 * Client helper that POSTs a batch payment payload to a configured Turret
 * endpoint and parses the response into a typed result/error shape.
 */
export async function callTurretValidateBatchPayment(
  payload: BatchPaymentPayload,
  config: TurretClientConfig
): Promise<TurretClientResponse> {
  const functionName = config.functionName ?? DEFAULT_FUNCTION_NAME;
  const timeoutMs = config.timeoutMs ?? DEFAULT_TIMEOUT_MS;
  const fetchImpl = config.fetchImpl ?? fetch;

  if (!config.endpoint) {
    return {
      ok: false,
      error: {
        code: "MISSING_ENDPOINT",
        message: "Turret endpoint is not configured.",
      },
    };
  }

  const url = `${config.endpoint.replace(/\/+$/, "")}/functions/${encodeURIComponent(
    functionName
  )}`;

  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), timeoutMs);

  try {
    const headers: Record<string, string> = {
      "Content-Type": "application/json",
      Accept: "application/json",
    };
    if (config.apiKey) {
      headers.Authorization = `Bearer ${config.apiKey}`;
    }

    const response = await fetchImpl(url, {
      method: "POST",
      headers,
      body: JSON.stringify(payload),
      signal: controller.signal,
    });

    if (!response.ok) {
      let message = `Turret request failed with status ${response.status}.`;
      try {
        const errorBody = (await response.json()) as { message?: string };
        if (errorBody && typeof errorBody.message === "string") {
          message = errorBody.message;
        }
      } catch {
        // Ignore JSON parsing errors for error responses.
      }

      return {
        ok: false,
        error: {
          code: "TURRET_HTTP_ERROR",
          message,
          status: response.status,
        },
      };
    }

    const body = (await response.json()) as Partial<TurretValidationResult>;

    if (!body || typeof body.valid !== "boolean") {
      return {
        ok: false,
        error: {
          code: "INVALID_TURRET_RESPONSE",
          message: "Turret response did not include a boolean 'valid' field.",
        },
      };
    }

    const result: TurretValidationResult = {
      valid: body.valid,
      issues: Array.isArray(body.issues) ? body.issues : [],
      totalAmount: body.totalAmount,
      functionName: body.functionName ?? functionName,
      checkedAt: body.checkedAt ?? new Date().toISOString(),
    };

    return { ok: true, result };
  } catch (err) {
    const isAbort =
      err instanceof Error && (err.name === "AbortError" || err.name === "TimeoutError");

    return {
      ok: false,
      error: {
        code: isAbort ? "TURRET_TIMEOUT" : "TURRET_REQUEST_FAILED",
        message: isAbort
          ? `Turret request timed out after ${timeoutMs}ms.`
          : "Turret request failed.",
        cause: err,
      },
    };
  } finally {
    clearTimeout(timeout);
  }
}

/**
 * Convenience wrapper that validates a batch payment payload using a Turret
 * endpoint when configured, falling back to local validation otherwise.
 */
export async function validateBatchPaymentWithTurret(
  payload: BatchPaymentPayload,
  config?: TurretClientConfig
): Promise<TurretValidationResult> {
  if (!config || !config.endpoint) {
    return validateBatchPaymentPayload(payload);
  }

  const response = await callTurretValidateBatchPayment(payload, config);
  if (response.ok) {
    return response.result;
  }

  return {
    valid: false,
    issues: [
      {
        code: response.error.code,
        message: response.error.message,
      },
    ],
    functionName: config.functionName ?? DEFAULT_FUNCTION_NAME,
    checkedAt: new Date().toISOString(),
  };
}