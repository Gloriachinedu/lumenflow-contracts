// Security utilities — see docs/security/security-controls.md
export * from "./securityHeaders";
export * from "./rateLimiter";
export * from "./abuseDetection";
export * from "./multisigControls";
export * from "./dataEncryption";
export * from "./fieldMinimization";
export * from "./dataDeletion";
export * from "./csrfProtection";
export * from "./logRedaction";

// Server-side CSRF enforcement entry points. These helpers are used by the
// webhook relay and dashboard API to apply CSRF middleware to all
// state-changing (POST/PUT/DELETE) routes, set the CSRF token cookie with
// SameSite=Strict, and validate tokens using constant-time comparison via
// cryptoSubtle. Import them from `@lumenflow/sdk/security`.
export {
  csrfMiddleware,
  setCsrfCookie,
  csrfCookieOptions,
} from "./csrfProtection";

// Payment-abuse detection public surface (issue #1645). The wildcard export
// above already re-exports these, but they are listed explicitly so the
// public API is documented and stable for consumers (webhook relay, admin
// dashboard) that import from `@lumenflow/sdk/security`.
export {
  PaymentAbuseDetector,
  PAYMENT_ABUSE_RULES,
  PAYMENT_VELOCITY_WINDOW_MS,
  PAYMENT_VELOCITY_MAX_PAYMENTS,
  MERCHANT_REFUND_RATE_WINDOW_MS,
  MERCHANT_REFUND_RATE_THRESHOLD,
  ROUND_TRIP_WINDOW_MS,
} from "./abuseDetection";
export type {
  SuspiciousActivityEvent,
  SuspiciousActivityReasonCode,
  PaymentAbuseDetectorOptions,
  PaymentRecord,
  RefundRecord,
} from "./abuseDetection";