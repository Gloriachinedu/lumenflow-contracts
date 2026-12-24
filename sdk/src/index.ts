// Error handling
export {
  LumenFlowError,
  PaymentErrorCode,
  RateLimitError,
  SignatureError,
  NotFoundError,
  NetworkError,
} from './errors';

// Payment payload signing
export { buildPaymentPayload, signPaymentPayload, Keypair } from './signPaymentPayload';

// Wallet adapters
export { WalletAdapter, FreighterAdapter, KeypairAdapter, Keypair as AdapterKeypair } from './adapter';

// Address validation
export { isValidStellarAddress, isValidStellarContractId } from './adapter';

// Legacy wallet helpers (for backward compatibility)
export { connectFreighter, connectAlbedo, disconnectWallet, saveWallet, loadWallet, createFreighterAdapter } from './wallet';

// Pagination helpers
export { paginatePayments } from './payments';
export { paginateMerchants } from './merchants';
export { getAllowedTokens } from './tokens';
export type { AllowedTokensPage, GetAllowedTokensParams } from './tokens';

export * from "./client";
export * from "./types";
export * from "./errors";
export * from "./idempotency";
export * from "./signPaymentPayload";
export * from "./wallet";
export * from "./eventCatalog";
export * from "./events";
export * from "./security";
export * from "./security/dataEncryption";
export * from "./security/fieldMinimization";
export * from "./lazyRoute";
export * from "./refundRecovery";
export * from "./deactivateMerchant";

// Fee module (configurable recipient and basis points)
export type { FeeConfig, SetFeeConfigParams } from './types';
export { setFeeConfig, getFeeConfig } from './client';

// Dispute listing (admin review queue)
export type { DisputeStatus, DisputeRecord, DisputePage } from './types';
export { listDisputes } from './client';

// Cross-asset payment support (Stellar DEX path conversion)
export type {
  CrossAssetPaymentParams,
  CrossAssetPaymentEvent,
  PathPaymentPayload,
} from './types';
export { processPaymentCrossAsset, buildPathPaymentPayload } from './client';

// Payer-initiated cancellation of pending payments
export { cancelPendingPayment } from './client';
export type { PaymentCancelledByPayerEvent } from './types';
// Stellar Turret integration (off-chain pre-flight validation)
export type {
  TurretConfig,
  TurretValidationResult,
  TurretBatchPaymentPayload,
} from './turret';
export {
  configureTurret,
  getTurretConfig,
  isTurretEnabled,
  validateBatchPaymentWithTurret,
  validateBatchPayment,
} from './turret';
// Dispute status query (public-safe dispute record)
export type { DisputeRecord, PublicDisputeStatus } from './types';
export { getDispute, toPublicDisputeStatus } from './client';
// Net-term escrow support (Shopify B2B / Net-30 payment terms)
export type {
  NetTermEscrowParams,
  NetTermEscrow,
  NetTermEscrowStatus,
} from './types';
export { create_net_term_escrow } from './client';

// Batch payment builder (fluent API)
export { BatchPaymentBuilder, MAX_BATCH_SIZE } from './batchPaymentBuilder';
export type { BatchPaymentItem, BatchPaymentBuilderOptions } from './types';

// Split payment (marketplace merchant-to-merchant forwarding)
export type { SplitRecipient, SplitPaymentParams } from './types';
export { splitPayment } from './client';

// Merchant name secondary index lookup
export { getMerchantByName } from './client';
// External order ID lookup and merchant payout address overrides
export type { PaymentOrder, MerchantProfile } from './types';
export { getPaymentByExternalId } from './client';
