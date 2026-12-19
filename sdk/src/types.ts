/**
 * Merchant business category.
 *
 * Simple variants are plain string literals.  The Custom variant carries an
 * arbitrary label (1–32 characters) that mirrors the Rust `Custom(String)`
 * tuple variant defined in the smart contract.
 *
 * @example
 * // Simple variant
 * const category: MerchantCategory = "Retail";
 *
 * // Custom variant
 * const category: MerchantCategory = { Custom: "Handmade" };
 */
export type MerchantCategory =
  | "Retail"
  | "Food"
  | "Services"
  | "Digital"
  | "Other"
  | { Custom: string };

/** Namespace providing named helpers for each MerchantCategory variant. */
// eslint-disable-next-line @typescript-eslint/no-namespace
export namespace MerchantCategory {
  export const Retail: MerchantCategory = "Retail";
  export const Food: MerchantCategory = "Food";
  export const Services: MerchantCategory = "Services";
  export const Digital: MerchantCategory = "Digital";
  export const Other: MerchantCategory = "Other";
  /** Create a Custom category value. `label` must be 1–32 characters. */
  export function custom(label: string): MerchantCategory {
    return { Custom: label };
  }
}

/**
 * @description A registered merchant account as returned by the smart contract.
 * @property {string} address - Stellar address of the merchant's registered wallet.
 * @property {string} name - Human-readable merchant name.
 * @property {string} description - Short description of the merchant's business.
 * @property {string} contactInfo - Contact details (email, URL, etc.).
 * @property {MerchantCategory} category - Business category of the merchant.
 * @property {boolean} active - Whether the merchant is currently accepting payments.
 * @property {boolean} verified - Whether the merchant has been verified by an admin.
 * @property {bigint} registeredAt - Ledger timestamp (seconds) of registration.
 * @property {bigint} totalReceived - Cumulative amount received across all payments.
 * @property {bigint | null} [maxPaymentAmount] - Optional maximum payment amount enforced during `process_payment`. Maps the Rust `Option<i128>`; `null`/`undefined` means no limit.
 */
export interface Merchant {
  address: string;
  name: string;
  description: string;
  contactInfo: string;
  category: MerchantCategory;
  active: boolean;
  verified: boolean;
  registeredAt: bigint;
  totalReceived: bigint;
  /**
   * Optional maximum payment amount enforced during `process_payment`.
   * Maps the Rust `Option<i128>`; `null`/`undefined` means no limit.
   */
  maxPaymentAmount?: bigint | null;
}

/**
 * @description Arguments for the `set_merchant_payment_limit` admin entrypoint.
 * @property {string} merchant - Address of the merchant whose limit is being set.
 * @property {bigint | null} limit - Maximum payment amount; `null` clears the limit (no maximum).
 */
export interface SetMerchantPaymentLimitArgs {
  merchant: string;
  limit: bigint | null;
}

/**
 * @description Merchant profile as stored by the smart contract.
 * `refundWindowSecs` is the merchant-specific refund window in seconds; when
 * omitted (or `undefined`), the contract falls back to the global default
 * refund window. Mirrors the Rust `MerchantProfile` struct.
 * @property {string} address - Stellar address of the merchant's registered wallet.
 * @property {string} name - Human-readable merchant name.
 * @property {string} description - Short description of the merchant's business.
 * @property {string} contactInfo - Contact details (email, URL, etc.).
 * @property {MerchantCategory} category - Business category of the merchant.
 * @property {boolean} active - Whether the merchant is currently accepting payments.
 * @property {boolean} verified - Whether the merchant has been verified by an admin.
 * @property {bigint} registeredAt - Ledger timestamp (seconds) of registration.
 * @property {bigint} totalReceived - Cumulative amount received across all payments.
 * @property {bigint} [refundWindowSecs] - Merchant-specific refund window in seconds.
 * @property {string | null} [payoutAddress] - Optional settlement address that receives payment transfers instead of `address`. `null`/`undefined` means payments go to `address`.
 */
export interface MerchantProfile {
  address: string;
  name: string;
  description: string;
  contactInfo: string;
  category: MerchantCategory;
  active: boolean;
  verified: boolean;
  registeredAt: bigint;
  totalReceived: bigint;
  refundWindowSecs?: bigint;
  payoutAddress?: string | null;
}

/**
 * @description Arguments for the `set_refund_window` contract entrypoint.
 * Callable by the merchant to configure their own refund period.
 * @property {string} merchant - Address of the merchant configuring the window.
 * @property {bigint} refundWindowSecs - Non-negative refund window in seconds.
 */
export interface SetRefundWindowArgs {
  merchant: string;
  refundWindowSecs: bigint;
}

/**
 * @description Arguments for the `set_payout_address` contract entrypoint.
 * Callable by the merchant to configure a separate settlement address.
 * @property {string} merchant - Address of the merchant configuring the payout address.
 * @property {string | null} payoutAddress - Settlement address to receive payments; `null` clears the override and reverts to the merchant address.
 */
export interface SetPayoutAddressArgs {
  merchant: string;
  payoutAddress: string | null;
}

/**
 * @description Arguments for the `get_payment_by_external_id` contract entrypoint.
 * @property {string} merchant - Address of the merchant that owns the payment.
 * @property {string} externalId - Merchant-side external order identifier.
 */
export interface GetPaymentByExternalIdArgs {
  merchant: string;
  externalId: string;
}

/**
 * @description Arguments for the `process_payment` contract entrypoint.
 * @property {string} orderId - Unique LumenFlow order identifier.
 * @property {string} merchantAddress - Address of the merchant receiving the payment.
 * @property {string} tokenAddress - Address of the token being transferred.
 * @property {bigint} amount - Payment amount in token base units.
 * @property {string} memo - Free-form memo attached to the payment.
 * @property {string | null} [externalId] - Optional merchant-side external order identifier, indexed for lookup via `get_payment_by_external_id`.
 */
export interface ProcessPaymentArgs {
  orderId: string;
  merchantAddress: string;
  tokenAddress: string;
  amount: bigint;
  memo: string;
  externalId?: string | null;
}

/**
 * @description Lifecycle status of a payment order.
 */
export enum PaymentStatus {
  /** Payment completed in full with no refunds. */
  Completed = "Completed",
  /** Payment completed and partially refunded. */
  PartiallyRefunded = "PartiallyRefunded",
  /** Payment completed and fully refunded. */
  FullyRefunded = "FullyRefunded",
}

/**
 * @description A payment order as stored by the smart contract.
 * @property {string} orderId - Unique LumenFlow order identifier.
 * @property {string} merchantAddress - Address of the merchant that received the payment.
 * @property {string} payer - Stellar address of the payer.
 * @property {string} token - Address of the token used for payment.
 * @property {bigint} amount - Payment amount in token base units.
 * @property {PaymentStatus} status - Current lifecycle status of the payment.
 * @property {bigint} paidAt - Ledger timestamp (seconds) when the payment was made.
 * @property {bigint} refundedAmount - Cumulative amount refunded so far.
 * @property {string} memo - Free-form memo attached to the payment.
 * @property {string[]} [tags] - Optional merchant-defined tags for filtering.
 * @property {string} [note] - Optional internal note attached to the payment.
 * @property {string | null} [externalId] - Optional merchant-side external order identifier (e.g. Shopify/SAP order ID).
 */
export interface PaymentOrder {
  orderId: string;
  merchantAddress: string;
  payer: string;
  token: string;
  amount: bigint;
  status: PaymentStatus;
  paidAt: bigint;
  refundedAmount: bigint;
  memo: string;
  tags?: string[];
  note?: string;
  externalId?: string | null;
}

/**
 * @description Compact summary of a payment, used in events and listings.
 * @property {string} orderId - Unique LumenFlow order identifier.
 * @property {string} merchantAddress - Address of the merchant that received the payment.
 * @property {bigint} amount - Payment amount in token base units.
 * @property {string} token - Address of the token used for payment.
 * @property {PaymentStatus} status - Current lifecycle status of the payment.
 * @property {bigint} paidAt - Ledger timestamp (seconds) when the payment was made.
 */
export interface PaymentSummary {
  orderId: string;
  merchantAddress: string;
  amount: bigint;
  token: string;
  status: PaymentStatus;
  paidAt: bigint;
}

/**
 * @description A payment request created by a merchant for a payer to fulfil.
 * @property {string} requestId - Unique identifier of the payment request.
 * @property {string} merchant - Address of the merchant requesting payment.
 * @property {string} token - Address of the requested token.
 * @property {bigint} amount - Requested amount in token base units.
 * @property {string} memo - Free-form memo attached to the request.
 * @property {bigint} expiresAt - Ledger timestamp (seconds) after which the request expires.
 */
export interface PaymentRequest {
  requestId: string;
  merchant: string;
  token: string;
  amount: bigint;
  memo: string;
  expiresAt: bigint;
}

/**
 * @description A single signed item in a batch payment submission.
 * @property {string} orderId - Unique LumenFlow order identifier.
 * @property {string} merchantAddress - Address of the merchant receiving the payment.
 * @property {string} tokenAddress - Address of the token being transferred.
 * @property {bigint} amount - Payment amount in token base units.
 * @property {string} memo - Free-form memo attached to the payment.
 * @property {Buffer} signature - Payer's signature over the payment item.
 * @property {Buffer} merchantPublicKey - Merchant's public key used to verify the signature.
 */
export interface BatchPaymentItem {
  orderId: string;
  merchantAddress: string;
  tokenAddress: string;
  amount: bigint;
  memo: string;
  signature: Buffer;
  merchantPublicKey: Buffer;
}

/**
 * @description Lifecycle status of a refund request.
 */
export enum RefundStatus {
  /** Refund requested but not yet reviewed. */
  Pending = "Pending",
  /** Refund approved by the merchant, awaiting execution. */
  Approved = "Approved",
  /** Refund rejected by the merchant. */
  Rejected = "Rejected",
  /** Refund executed and funds returned to the payer. */
  Completed = "Completed",
  /** Refund disputed by the payer or merchant. */
  Disputed = "Disputed",
}

/**
 * @description A refund record as stored by the smart contract.
 * @property {string} refundId - Unique identifier of the refund.
 * @property {string} orderId - Order identifier the refund applies to.
 * @property {string} initiator - Address of the party that initiated the refund.
 * @property {bigint} amount - Refund amount in token base units.
 * @property {string} reason - Human-readable reason for the refund.
 * @property {RefundStatus} status - Current lifecycle status of the refund.
 * @property {bigint} createdAt - Ledger timestamp (seconds) when the refund was created.
 */
export interface RefundRecord {
  refundId: string;
  orderId: string;
  initiator: string;
  amount: bigint;
  reason: string;
  status: RefundStatus;
  createdAt: bigint;
}

/**
 * @description Outcome of a dispute resolution.
 */
export enum DisputeOutcome {
  /** Dispute resolved in favour of the payer. */
  FavorPayer = "FavorPayer",
  /** Dispute resolved in favour of the merchant. */
  FavorMerchant = "FavorMerchant",
}

/**
 * @description A dispute record as stored by the smart contract.
 * @property {string} refundId - Refund identifier the dispute relates to.
 * @property {string} payer - Address of the payer involved in the dispute.
 * @property {string} evidence - Evidence submitted to support the dispute.
 * @property {DisputeOutcome} [outcome] - Resolution outcome, if the dispute has been resolved.
 * @property {bigint} createdAt - Ledger timestamp (seconds) when the dispute was opened.
 */
export interface DisputeRecord {
  refundId: string;
  payer: string;
  evidence: string;
  outcome?: DisputeOutcome;
  createdAt: bigint;
}

/**
 * @description A multisig payment awaiting or having collected signatures.
 * @property {string} paymentId - Unique identifier of the multisig payment.
 * @property {string} merchantAddress - Address of the merchant receiving the payment.
 * @property {string} token - Address of the token being transferred.
 * @property {bigint} amount - Payment amount in token base units.
 * @property {number} requiredSignatures - Number of signatures required for execution.
 * @property {string[]} signers - Addresses of the authorised signers.
 * @property {Buffer[]} signatures - Collected signatures.
 * @property {string[]} signedBy - Addresses that have already signed.
 * @property {boolean} executed - Whether the payment has been executed.
 * @property {bigint} createdAt - Ledger timestamp (seconds) when the payment was created.
 */
export interface MultisigPayment {
  paymentId: string;
  merchantAddress: string;
  token: string;
  amount: bigint;
  requiredSignatures: number;
  signers: string[];
  signatures: Buffer[];
  signedBy: string[];
  executed: boolean;
  createdAt: bigint;
}

/**
 * @description Field by which payment listings can be sorted.
 */
export enum SortField {
  /** Sort by payment date. */
  Date = "Date",
  /** Sort by payment amount. */
  Amount = "Amount",
}

/**
 * @description Direction of sorting for payment listings.
 */
export enum SortOrder {
  /** Ascending order (oldest/smallest first). */
  Ascending = "Ascending",
  /** Descending order (newest/largest first). */
  Descending = "Descending",
}

/**
 * @description Filter for payment status in payment listings.
 */
export enum StatusFilter {
  /** Match payments of any status. */
  Any = "Any",
  /** Match only completed payments. */
  Completed = "Completed",
  /** Match only partially refunded payments. */
  PartiallyRefunded = "PartiallyRefunded",
  /** Match only fully refunded payments. */
  FullyRefunded = "FullyRefunded",
}

/**
 * @description Query filter for listing payments.
 * @property {bigint} [dateStart] - Inclusive lower bound on payment timestamp.
 * @property {bigint} [dateEnd] - Inclusive upper bound on payment timestamp.
 * @property {bigint} [amountMin] - Inclusive minimum payment amount.
 * @property {bigint} [amountMax] - Inclusive maximum payment amount.
 * @property {string} [token] - Restrict to payments in this token.
 * @property {StatusFilter} status - Required status filter.
 * @property {string} [tag] - Restrict to payments carrying this tag.
 */
export interface PaymentFilter {
  dateStart?: bigint;
  dateEnd?: bigint;
  amountMin?: bigint;
  amountMax?: bigint;
  token?: string;
  status: StatusFilter;
  tag?: string;
}

/**
 * Generic page shape used by paginated list endpoints.
 *
 * `nextCursor` is `null` when there are no further pages; consumers should
 * treat both `null` and `undefined` as "end of results".
 */
export interface PaginatedPage<T> {
  items: T[];
  nextCursor?: string | null;
  total: number;
}

/**
 * @description A page of payment orders returned by a paginated listing.
 * @property {PaymentOrder[]} payments - Payment orders in this page.
 * @property {string | null} [nextCursor] - Cursor for the next page, or `null` when there are no more pages.
 * @property {number} total - Total number of payments matching the query.
 */
export interface PaymentPage {
  payments: PaymentOrder[];
  nextCursor?: string | null;
  total: number;
}

/** Event types emitted by the smart contract that can be subscribed to. */
export type LumenFlowEventType =
  | "PaymentReceived"
  | "RefundInitiated"
  | "RefundCompleted"
  | "DisputeOpened"
  | "DisputeResolved"
  | "MerchantRegistered"
  | "SubscriptionCharged";

/** Map of event type to its decoded payload shape. */
export interface LumenFlowEventPayloadMap {
  PaymentReceived: PaymentSummary;
  RefundInitiated: RefundRecord;
  RefundCompleted: RefundRecord;
  DisputeOpened: DisputeRecord;
  DisputeResolved: DisputeRecord;
  MerchantRegistered: Merchant;
  SubscriptionCharged: Subscription;
}

/**
 * Typed event payload delivered to subscription handlers.
 *
 * `payload` is the decoded, strongly-typed event body (never raw XDR).
 */
export interface TypedEventPayload<T extends LumenFlowEventType> {
  type: T;
  payload: LumenFlowEventPayloadMap[T];
  ledger: number;
  txHash: string;
  timestamp: bigint;
}

/** Handler invoked for each event received by a subscription. */
export type EventHandler<T extends LumenFlowEventType> = (
  event: TypedEventPayload<T>,
) => void | Promise<void>;

/** Options controlling event subscription polling. */
export interface SubscribeOptions {
  /** Polling interval in milliseconds. Defaults to 5000 (5 s). */
  intervalMs?: number;
}

/**
 * @description Aggregate protocol-wide statistics.
 * @property {number} totalPayments - Total number of payments processed.
 * @property {bigint} totalVolume - Total payment volume across all tokens.
 * @property {number} totalRefunds - Total number of refunds processed.
 * @property {bigint} totalRefundVolume - Total refunded volume across all tokens.
 * @property {number} activeMerchants - Number of currently active merchants.
 */
export interface GlobalStats {
  totalPayments: number;
  totalVolume: bigint;
  totalRefunds: number;
  totalRefundVolume: bigint;
  activeMerchants: number;
}

/**
 * @description Reason a payment or account was flagged as suspicious activity.
 */
export enum SuspiciousActivityReason {
  /** A single payment exceeded the large-payment threshold. */
  LargePayment = 1,
  /** Multiple refunds occurred in a short time window. */
  RapidRefunds = 2,
  /** Many authentication failures were recorded. */
  ManyAuthFailures = 3,
}

/**
 * @description A recurring subscription plan offered by a merchant.
 * @property {string} planId - Unique identifier of the plan.
 * @property {string} merchant - Address of the merchant offering the plan.
 * @property {string} token - Address of the token charged by the plan.
 * @property {bigint} amount - Amount charged per cycle in token base units.
 * @property {bigint} intervalSecs - Billing interval in seconds.
 * @property {number} maxCycles - Maximum number of billing cycles.
 */
export interface SubscriptionPlan {
  planId: string;
  merchant: string;
  token: string;
  amount: bigint;
  intervalSecs: bigint;
  maxCycles: number;
}

/**
 * @description Lifecycle status of a subscription.
 */
export enum SubscriptionStatus {
  /** Subscription is active and will be charged each cycle. */
  Active = "Active",
  /** Subscription was cancelled by the subscriber or merchant. */
  Cancelled = "Cancelled",
  /** Subscription reached its maximum number of cycles. */
  Completed = "Completed",
}

/**
 * @description A subscriber's instance of a subscription plan.
 * @property {string} subscriptionId - Unique identifier of the subscription.
 * @property {string} planId - Identifier of the plan being subscribed to.
 * @property {string} subscriber - Address of the subscriber.
 * @property {number} cyclesCharged - Number of cycles charged so far.
 * @property {bigint} lastChargedAt - Ledger timestamp (seconds) of the last charge.
 * @property {SubscriptionStatus} status - Current lifecycle status of the subscription.
 * @property {bigint} createdAt - Ledger timestamp (seconds) when the subscription was created.
 */
export interface Subscription {
  subscriptionId: string;
  planId: string;
  subscriber: string;
  cyclesCharged: number;
  lastChargedAt: bigint;
  status: SubscriptionStatus;
  createdAt: bigint;
}

/**
 * Protocol fee configuration.
 *
 * `bps` is expressed in basis points (1 bps = 0.01%).  A value of `0`
 * disables the fee module entirely, meaning no extra token transfer occurs.
 */
export interface FeeConfig {
  /** Address that receives the deducted protocol fee. */
  recipient: string;
  /** Fee in basis points (0–10000). `0` disables the fee module. */
  bps: number;
}

/**
 * Parameters for a cross-asset payment.
 *
 * The payer sends `sendAsset` (up to `sendMax`) and the merchant receives
 * `destAsset` via a Stellar DEX path payment.  `path` lists intermediate
 * assets used for conversion; pass an empty array for a direct conversion.
 */
export interface CrossAssetPaymentParams {
  /** Asset the payer sends (e.g. "native" or "CODE:ISSUER"). */
  sendAsset: string;
  /** Maximum amount of `sendAsset` the payer is willing to spend. */
  sendMax: bigint;
  /** Asset the merchant receives. */
  destAsset: string;
  /** Intermediate assets used for the conversion path. */
  path: string[];
  /** Minimum amount of `destAsset` the merchant must receive (slippage guard). */
  minReceive: bigint;
}

/**
 * @description Event emitted after a successful cross-asset payment conversion.
 * @property {string} orderId - Unique LumenFlow order identifier.
 * @property {string} merchantAddress - Address of the merchant receiving the payment.
 * @property {string} payer - Address of the payer.
 * @property {string} sendAsset - Asset the payer sent.
 * @property {bigint} sendAmount - Amount of `sendAsset` actually spent.
 * @property {string} destAsset - Asset the merchant received.
 * @property {bigint} destAmount - Amount of `destAsset` actually received.
 * @property {number} exchangeRate - Exchange rate used, expressed as destAmount / sendAmount.
 * @property {string[]} path - Intermediate assets used for the conversion path.
 * @property {bigint} timestamp - Ledger timestamp (seconds) of the conversion.
 */
export interface CrossAssetPaymentEvent {
  orderId: string;
  merchantAddress: string;
  payer: string;
  sendAsset: string;
  sendAmount: bigint;
  destAsset: string;
  destAmount: bigint;
  /** Exchange rate used, expressed as destAmount / sendAmount. */
  exchangeRate: number;
  path: string[];
  timestamp: bigint;
}
