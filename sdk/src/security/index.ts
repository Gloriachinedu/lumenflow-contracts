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

// Merchant field-level encryption helpers for PII in off-chain webhook
// payloads. Webhook payloads are encrypted with the merchant's public key
// before delivery and can be decrypted with the merchant's private key via
// these helpers. Import them from `@lumenflow/sdk/security`.
export {
  encryptWebhookPayload,
  decryptWebhookPayload,
  encryptField,
  decryptField,
  isEncryptedField,
  encryptPiiFields,
  decryptPiiFields,
  PII_FIELD_NAMES,
} from "./dataEncryption";

// Webhook payload field minimization helpers. Removes fields that are not
// relevant to the delivered event type before encryption and delivery.
// Import them from `@lumenflow/sdk/security`.
export {
  minimizeWebhookPayload,
  minimizeFieldsForEventType,
  getRelevantFieldsForEventType,
  WEBHOOK_EVENT_FIELD_POLICY,
} from "./fieldMinimization";