use soroban_sdk::{contracttype, Address, Bytes, String, Vec};

// ── Merchant ──────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MerchantCategory {
    Retail,
    Food,
    Services,
    Digital,
    Other,
    /// A custom category string. Must be non-empty, at most 64 characters,
    /// and contain only alphanumeric characters and spaces.
    Custom(String),
}

/// Lifecycle status of a merchant account.
///
/// `Deactivated` is set when a merchant self-deactivates via
/// `deactivate_merchant` (issue #1676). It is distinct from the `active`
/// flag: a deactivated merchant cannot accept new payments and must be
/// explicitly reactivated by an admin.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MerchantStatus {
    Active,
    Deactivated,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Merchant {
    pub address: Address,
    pub name: String,
    pub description: String,
    pub contact_info: String,
    pub category: MerchantCategory,
    pub active: bool,
    pub verified: bool,
    pub registered_at: u64,
    pub total_received: i128,
    /// Number of merchants that registered using this merchant's referral address.
    pub referral_count: u32,
    /// Optional maximum payment amount this merchant will accept. `None` means
    /// no limit is enforced (issue #1592).
    pub max_payment_amount: Option<i128>,
    /// Optional separate settlement (payout) address. When set, all token
    /// transfers on payment go to this address instead of `address`
    /// (issue #1698).
    pub payout_address: Option<Address>,
    /// Account lifecycle status. `Deactivated` blocks new payments and is set
    /// by merchant self-service deactivation (issue #1676).
    pub status: MerchantStatus,
}

/// Per-merchant profile settings that can be configured by the merchant.
///
/// `refund_window_secs` overrides the global refund window for this merchant
/// when set. When `None`, the contract-wide default is used.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantProfile {
    /// The merchant this profile belongs to.
    pub merchant: Address,
    /// Merchant-specific refund window in seconds. When `None`, the global
    /// default refund window applies.
    pub refund_window_secs: Option<u64>,
    /// Optional separate settlement (payout) address for this merchant. When
    /// set, payment transfers are sent here instead of the merchant's
    /// registered wallet address (issue #1698).
    pub payout_address: Option<Address>,
}

/// Summary entry returned by `get_referral_stats`. Contains the referring
/// merchant's address, how many merchants they have referred, and the
/// configured referral reward in basis points.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReferralStats {
    pub referrer: Address,
    pub referral_count: u32,
    /// Referral reward in basis points (e.g. 50 = 0.5 % fee reduction).
    pub reward_bps: u32,
}

// ── Merchant tiers ────────────────────────────────────────────────────────────

/// Volume-based merchant tier. Assigned automatically from the merchant's
/// rolling 30-day payment volume against the configured thresholds.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MerchantTier {
    Standard,
    Silver,
    Gold,
    Platinum,
}

/// Admin-configurable tier thresholds and fee reductions.
///
/// Each threshold is the minimum rolling 30-day volume (in stroops) required
/// to reach that tier. `*_reduction_bps` is the percentage of the platform fee
/// waived for merchants in that tier (e.g. 5000 = 50 % reduction).
/// Defaults: Standard = full fee, Silver = 25 % reduction,
/// Gold = 50 % reduction, Platinum = 100 % reduction (no fee).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantTierConfig {
    pub silver_threshold: i128,
    pub gold_threshold: i128,
    pub platinum_threshold: i128,
    pub silver_reduction_bps: u32,
    pub gold_reduction_bps: u32,
    pub platinum_reduction_bps: u32,
}

/// Snapshot returned by `get_merchant_tier`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantTierInfo {
    /// The merchant's current tier.
    pub tier: MerchantTier,
    /// Rolling 30-day payment volume used to determine the tier.
    pub rolling_volume: i128,
    /// Effective platform fee in basis points after the tier reduction.
    pub fee_bps: u32,
    /// Volume required to reach the next tier, or `None` if already Platinum.
    pub next_tier_threshold: Option<i128>,
}

/// Data payload for `lumenflow/merchant_tier_changed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantTierChangedEvent {
    pub merchant: Address,
    pub previous_tier: MerchantTier,
    pub new_tier: MerchantTier,
    pub rolling_volume: i128,
}

// ── Merchant limit notifications (issue #1649) ────────────────────────────────

/// The configured limit that a merchant is approaching.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MerchantLimitKind {
    /// The merchant's `max_payment_amount` limit.
    PaymentAmount,
    /// The merchant's rate limit quota.
    RateLimit,
}

/// Data payload for `lumenflow/merchant_limit_approaching`.
///
/// Emitted when a merchant's usage of a configured limit reaches the
/// notification threshold (80 % by default) so the merchant can adjust their
/// integration or request a limit increase.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantLimitApproachingEvent {
    /// The merchant approaching the limit.
    pub merchant: Address,
    /// Which limit is being approached.
    pub limit_kind: MerchantLimitKind,
    /// Current usage against the limit.
    pub current_usage: i128,
    /// The configured limit value.
    pub configured_limit: i128,
    /// Threshold percentage at which the notification was triggered (e.g. 80).
    pub threshold_percent: u32,
}

/// Per-merchant usage tracking for limit notifications.
///
/// Records the current usage against each configured limit along with
/// deduplication flags so that a notification is only emitted once per
/// threshold crossing.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantLimitUsage {
    /// The merchant this usage record belongs to.
    pub merchant: Address,
    /// Current usage against the `max_payment_amount` limit.
    pub payment_amount_usage: i128,
    /// Current usage against the rate limit quota.
    pub rate_limit_usage: i128,
    /// Whether the payment-amount threshold notification has already been sent.
    pub payment_amount_notified: bool,
    /// Whether the rate-limit threshold notification has already been sent.
    pub rate_limit_notified: bool,
}

// ── Payment ───────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PaymentStatus {
    Completed,
    PartiallyRefunded,
    FullyRefunded,
    Cancelled,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentOrder {
    /// Unique order identifier. Must be non-empty and at most 64 bytes
    /// (`MAX_ORDER_ID_LEN`); longer values are rejected with
    /// `PaymentError::InvalidOrderId`.
    pub order_id: String,
    pub merchant_address: Address,
    pub payer: Address,
    pub token: Address,
    pub amount: i128,
    pub version: u32,
    pub status: PaymentStatus,
    pub paid_at: u64,
    pub refunded_amount: i128,
    pub memo: String,
    pub tags: Option<Vec<String>>,
    pub platform_fee: i128,
    /// Optional merchant-supplied external order ID (e.g. Shopify/SAP order
    /// number) used for lookups via `get_payment_by_external_id`
    /// (issue #1694).
    pub external_id: Option<String>,
}

/// Public, unauthenticated read-only summary of a payment.
///
/// Returned by `get_payment_summary`, which is callable without payer or
/// merchant auth so third-party explorers and dashboards can query it.
/// Deliberately excludes sensitive fields such as the payer address.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentSummary {
    pub order_id: String,
    pub merchant: Address,
    pub amount: i128,
    pub status: PaymentStatus,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentRequest {
    pub request_id: String,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    pub memo: String,
    pub expires_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchPaymentItem {
    /// Unique order identifier. Must be non-empty and at most 64 bytes
    /// (`MAX_ORDER_ID_LEN`); longer values are rejected with
    /// `PaymentError::InvalidOrderId`.
    pub order_id: String,
    pub merchant_address: Address,
    pub token_address: Address,
    pub amount: i128,
    pub memo: String,
    /// Optional tags for this batch item. Maximum 5 tags, each 1–32 characters.
    /// Uses the same validation rules as `process_payment_with_signature`.
    pub tags: Option<Vec<String>>,
    pub signature: Bytes,
    pub merchant_public_key: Bytes,
}

// ── Refund ────────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RefundStatus {
    Pending,
    Approved,
    Rejected,
    Completed,
}

/// A single recorded refund status transition, used for auditing.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundStatusHistoryEntry {
    pub from_status: RefundStatus,
    pub to_status: RefundStatus,
    pub timestamp: u64,
    pub actor: Address,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundRecord {
    pub refund_id: String,
    pub order_id: String,
    pub initiator: Address,
    pub amount: i128,
    pub reason: String,
    pub status: RefundStatus,
    pub created_at: u64,
    /// Timestamp at which the linked payment record was created. Optional for
    /// backwards compatibility with refund records serialized before this
    /// field existed (issue #1640).
    pub payment_created_at: Option<u64>,
    /// Ordered list of status transitions for this refund. Legacy records
    /// deserialized without this field default to an empty vector.
    pub status_history: Vec<RefundStatusHistoryEntry>,
}

// ── Multisig ──────────────────────────────────────────────────────────────────

/// A single entry pairing a signer address with their signature bytes.
/// Stored as one vector instead of two parallel vectors to reduce on-chain
/// storage overhead and keep the signer↔signature relationship explicit.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignatureEntry {
    pub signer: Address,
    pub signature: Bytes,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MultisigPayment {
    pub payment_id: String,
    pub initiator: Address,
    pub merchant_address: Address,
    pub token: Address,
    pub amount: i128,
    pub required_signatures: u32,
    pub signers: Vec<Address>,
    /// Collected signatures. Each entry bundles signer address + signature bytes
    /// in a single `SignatureEntry`, replacing the previous two parallel vectors.
    pub collected: Vec<SignatureEntry>,
    pub executed: bool,
    pub cancelled: bool,
    pub created_at: u64,
    pub expires_at: Option<u64>,
}

// ── Query helpers ─────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SortField {
    Date,
    Amount,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatusFilter {
    Any,
    Completed,
    PartiallyRefunded,
    FullyRefunded,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentFilter {
    pub date_start: Option<u64>,
    pub date_end: Option<u64>,
    pub amount_min: Option<i128>,
    pub amount_max: Option<i128>,
    pub token: Option<Address>,
    pub status: StatusFilter,
    pub tag: Option<String>,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantPage {
    pub merchants: Vec<Merchant>,
    pub next_cursor: Option<Address>,
    pub total: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentPage {
    pub payments: Vec<PaymentOrder>,
    pub next_cursor: Option<String>,
    /// Total number of records matching the query before page limit is applied.
    pub total_matching: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MultisigPaymentPage {
    pub payments: Vec<MultisigPayment>,
    pub next_cursor: Option<String>,
    /// Total number of records matching the query before page limit is applied.
    pub total_matching: u32,
}

// ── Merchant registration commitment (commit-reveal, issue #614) ─────────────

/// A pending commitment created by `commit_merchant_registration`.
/// Stored until the merchant calls `reveal_merchant_registration`.
///
/// # Multisig flow usage
///
/// `MerchantCommitment` participates in the multisig payment flow as the
/// commit-reveal anchor for merchant registration:
///
/// 1. **Construction** — the merchant builds a pre-image by concatenating the
///    XDR-encoded `merchant_address` bytes, the UTF-8 `name` bytes, and a
///    random `nonce` (all as `Bytes`), then hashes the result with SHA-256 to
///    produce `commitment_hash`. Only the hash is submitted on-chain via
///    `commit_merchant_registration`; the pre-image stays off-chain.
/// 2. **Storage** — the contract persists this struct keyed by
///    `merchant_address` until the merchant calls
///    `reveal_merchant_registration`, at which point the stored commitment is
///    read back and validated.
/// 3. **Verification** — on reveal, the contract recomputes the SHA-256 hash
///    of the supplied pre-image and compares it against `commitment_hash`.
///    A mismatch aborts the reveal. The commitment is also checked against
///    `committed_at_ledger` to ensure the reveal occurs within the allowed
///    window, preventing stale commitments from being reused.
///
/// Multisig signers can therefore verify a merchant's registration by
/// inspecting the on-chain commitment and independently recomputing the hash
/// from the revealed pre-image.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantCommitment {
    /// The address that submitted the commitment.
    ///
    /// This is the merchant's Stellar `Address` (XDR-encoded when hashed into
    /// the commitment pre-image). It is also the storage key under which the
    /// pending commitment is held, and the address that must authorize the
    /// subsequent `reveal_merchant_registration` call in the multisig flow.
    pub merchant_address: Address,
    /// SHA-256 hash of the pre-image: `merchant_address_bytes ++ name_bytes ++ nonce_bytes`.
    ///
    /// Stored as raw `Bytes` (32 bytes, the SHA-256 digest). The pre-image is
    /// never stored on-chain; it is supplied by the merchant at reveal time
    /// and re-hashed to verify this commitment. Any mismatch between the
    /// recomputed digest and this value causes the reveal to fail.
    pub commitment_hash: Bytes,
    /// Ledger sequence at which this commitment was submitted.
    ///
    /// Recorded as a `u32` ledger sequence number (not a Unix timestamp). Used
    /// during verification to enforce the commit-reveal window: a reveal is
    /// only accepted if the current ledger sequence is within the configured
    /// expiry relative to this value, preventing stale or replayed commitments
    /// from being revealed in the multisig flow.
    pub committed_at_ledger: u32,
}

// ── Stats ─────────────────────────────────────────────────────────────────────

/// Aggregate contract-wide statistics returned by `get_global_stats`.
///
/// **Size note (Issue #1612):** This struct serialises to approximately 56 bytes
/// of XDR (2 × u32 + 3 × i128). The Soroban host's value-size limit is 64 KiB,
/// so sharding is not required at current field counts. This note must be
/// updated if new fields are added.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlobalStats {
    pub total_payments: u32,
    pub total_volume: i128,
    pub total_refunds: u32,
    pub total_refund_volume: i128,
    pub active_merchants: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MerchantStats {
    pub total_payments: u32,
    /// Aggregate volume of completed payments for this merchant. Uses saturating
    /// arithmetic to avoid runtime panics when approaching i128::MAX.
    pub total_volume: i128,
    pub total_refunds: u32,
    /// Aggregate volume of executed refunds for this merchant. Uses saturating
    /// arithmetic to avoid runtime panics when approaching i128::MAX.
    pub total_refund_volume: i128,
    /// Aggregate amount refunded to payers for this merchant (issue #1651).
    pub total_refunded: i128,
    /// Number of refunds issued for this merchant (issue #1651).
    pub refund_count: u32,
    /// Number of disputes resolved for this merchant (issue #1651).
    pub resolved_dispute_count: u32,
}

// ── Escrow ────────────────────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EscrowStatus {
    /// Funds are locked and awaiting the unlock_at timestamp.
    Locked,
    /// Funds have been released to the merchant.
    Released,
    /// Funds have been returned to the payer (cancelled before unlock).
    Cancelled,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowRecord {
    pub order_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    /// Unix timestamp after which release_escrow can be called.
    pub unlock_at: u64,
    pub status: EscrowStatus,
    pub created_at: u64,
}

/// Paginated result returned by `list_active_escrows`.
///
/// Contains only escrows whose status is `EscrowStatus::Locked`, sorted by
/// `unlock_at` ascending (soonest expiring first).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaginatedEscrows {
    /// The escrows on the requested page.
    pub escrows: Vec<EscrowRecord>,
    /// The 1-based page number that was requested.
    pub page: u32,
    /// The maximum number of records per page that was requested.
    pub limit: u32,
    /// Total number of active (locked) escrows before pagination is applied.
    pub total: u32,
}

/// Escrow state for conditional (condition-hash) holds.
///
/// Unlike time-locked escrows the funds here are held until an arbiter
/// releases them (or the payer cancels before the timeout).  The
/// `condition_hash` is a SHA-256 commitment to the off-chain condition
/// document; it is recorded on-chain for auditability but is not verified
/// inside the contract.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EscrowHoldStatus {
    /// Funds are locked and waiting for arbiter release or timeout.
    Held,
    /// Arbiter or timeout released funds to merchant.
    Released,
    /// Payer cancelled before timeout; funds returned.
    Cancelled,
}

/// A conditional escrow hold — funds locked until arbiter or timeout.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowHold {
    /// Unique identifier for this escrow hold.
    pub escrow_id: String,
    /// The payer that deposited funds.
    pub payer: Address,
    /// Merchant that receives funds on release.
    pub merchant: Address,
    /// SPtoken contract address.
    pub token: Address,
    /// Amount held in stroops.
    pub amount: i128,
    /// SHA-256 hash of the off-chain condition document.
    pub condition_hash: Bytes,
    /// Arbiter address that may call `escrow_release`.
    pub arbiter: Address,
    /// Unix timestamp after which `escrow_release` can be called by anyone
    /// (timeout fallback for the merchant).
    pub timeout_at: u64,
    pub status: EscrowHoldStatus,
    pub created_at: u64,
}

/// Data payload for `lumenflow/escrow_held`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowHeldEvent {
    pub escrow_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub amount: i128,
    pub condition_hash: Bytes,
}

/// Data payload for `lumenflow/escrow_released`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowReleasedEvent {
    pub escrow_id: String,
    pub merchant: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/escrow_cancelled`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EscrowCancelledEvent {
    pub escrow_id: String,
    pub payer: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/emergency_withdrawal`.
///
/// Emitted when an admin triggers an emergency withdrawal of stuck escrow
/// funds to the governance treasury after the emergency lock period.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmergencyWithdrawalEvent {
    /// The escrow order_id from which funds were withdrawn.
    pub escrow_id: String,
    /// Amount transferred to the treasury in stroops.
    pub amount: i128,
    /// The treasury address that received the funds.
    pub recipient: Address,
}

// ── Dispute ───────────────────────────────────────────────────────────────────

/// Full lifecycle state machine for a dispute.
///
/// ```text
/// Open → UnderReview → Resolved(MerchantFavor | PayerFavor)
///      ↘              ↗
///        Escalated ──→
/// ```
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisputeStatus {
    /// Dispute has been opened; awaiting admin review.
    Open,
    /// Admin has marked the dispute under active review.
    UnderReview,
    /// Admin has resolved the dispute in favour of one party.
    Resolved,
    /// Admin has escalated the dispute (e.g. to an external arbitration layer).
    Escalated,
}

impl DisputeStatus {
    /// Returns `true` if a transition from `self` to `target` is allowed.
    ///
    /// The only legal transitions are:
    ///
    /// ```text
    /// Open         → UnderReview
    /// Open         → Escalated
    /// UnderReview  → Escalated
    /// UnderReview  → Resolved
    /// Escalated    → Resolved
    /// ```
    ///
    /// Every other source→target pair (including self-transitions and any
    /// transition out of `Resolved`, which is terminal) returns `false`.
    pub fn can_transition_to(&self, target: &DisputeStatus) -> bool {
        matches!(
            (self, target),
            (DisputeStatus::Open, DisputeStatus::UnderReview)
                | (DisputeStatus::Open, DisputeStatus::Escalated)
                | (DisputeStatus::UnderReview, DisputeStatus::Escalated)
                | (DisputeStatus::UnderReview, DisputeStatus::Resolved)
                | (DisputeStatus::Escalated, DisputeStatus::Resolved)
        )
    }
}

/// Final outcome recorded when a dispute is resolved.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisputeOutcome {
    /// Resolved in the merchant's favour; no forced refund is issued.
    MerchantFavor,
    /// Resolved in the payer's favour; a forced refund is executed.
    PayerFavor,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeRecord {
    /// Unique identifier for this dispute.
    pub dispute_id: String,
    /// The order being disputed.
    pub order_id: String,
    /// The refund associated with this dispute (if any). May be empty if
    /// `initiate_dispute` is called before a refund exists.
    pub refund_id: String,
    /// The party that opened the dispute (payer or merchant).
    pub initiator: Address,
    /// Human-readable reason; maximum 256 characters.
    pub reason: String,
    pub status: DisputeStatus,
    /// Set when the dispute is resolved.
    pub outcome: Option<DisputeOutcome>,
    /// Optional resolution or escalation notes written by the admin.
    pub resolution: Option<String>,
    /// Unix timestamp when the dispute was opened. This is the field referred
    /// to as `opened_at` in the issue text; `list_disputes` sorts by this
    /// value ascending (oldest first).
    pub created_at: u64,
}

/// Public, unauthenticated read-only projection of a dispute's status.
///
/// Returned by `get_dispute` when the caller is not an authorized party
/// (payer, merchant, or admin). Deliberately omits sensitive fields such as
/// `reason`, `resolution`, `initiator`, and `refund_id`; authorized callers
/// receive the full `DisputeRecord` instead.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeStatusView {
    /// Unique identifier for this dispute.
    pub dispute_id: String,
    /// The order being disputed.
    pub order_id: String,
    pub status: DisputeStatus,
    /// Set when the dispute is resolved.
    pub outcome: Option<DisputeOutcome>,
    pub created_at: u64,
/// Paginated result returned by `list_disputes`.
///
/// Contains the disputes matching the requested optional `DisputeStatus`
/// filter, sorted by `DisputeRecord::created_at` ascending (oldest first).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputePage {
    /// The disputes on the requested page.
    pub disputes: Vec<DisputeRecord>,
    /// Total number of disputes matching the filter before pagination.
    pub total: u32,
    /// The 1-based page number that was requested.
    pub page: u32,
    /// The maximum number of records per page that was requested.
    pub limit: u32,
}

// ── Fee module ────────────────────────────────────────────────────────────────

/// Protocol fee configuration.
///
/// The fee is expressed in basis points (1 bps = 0.01 %). A `bps` value of `0`
/// disables the fee module entirely: no fee is deducted and no extra token
/// transfer is performed during payment processing.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeeConfig {
    /// Address that receives the deducted protocol fee.
    pub recipient: Address,
    /// Fee in basis points. Must be ≤ 10_000 (100 %). `0` disables the module.
    pub bps: u32,
}

// ── Split payments ────────────────────────────────────────────────────────────

/// A single recipient in a `split_payment` distribution.
///
/// `amount` is the exact amount (in stroops) credited to `address`. The sum of
/// all recipient amounts must equal the payment total after any platform fee
/// has been deducted.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitRecipient {
    pub address: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/split_payment`.
///
/// Emitted once per `split_payment` call after every recipient transfer has
/// succeeded. `total_amount` is the gross amount debited from the payer,
/// `platform_fee` is the fee deducted before distribution, and `distributed`
/// is the sum of the amounts actually sent to recipients.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitPaymentEvent {
    pub order_id: String,
    pub payer: Address,
    pub token: Address,
    /// Gross amount debited from the payer.
    pub total_amount: i128,
    /// Platform fee deducted before distribution (0 when the fee module is disabled).
    pub platform_fee: i128,
    /// Sum of the amounts distributed to recipients.
    pub distributed: i128,
    /// Number of recipients that received a transfer.
    pub recipient_count: u32,
    pub timestamp: u64,
}

// ── Cross-asset payments ──────────────────────────────────────────────────────

/// Data payload for `lumenflow/cross_asset_payment`.
///
/// Emitted by `process_payment_cross_asset` after a DEX path payment has been
/// executed. `exchange_rate` is the effective rate expressed in basis points
/// scaled by 10_000 (i.e. `received_amount * 10_000 / send_amount`).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrossAssetPaymentEvent {
    pub order_id: String,
    pub payer: Address,
    pub merchant: Address,
    /// Asset the payer sent.
    pub send_asset: Address,
    /// Asset the merchant received.
    pub dest_asset: Address,
    /// Amount of `send_asset` debited from the payer.
    pub send_amount: i128,
    /// Amount of `dest_asset` credited to the merchant.
    pub received_amount: i128,
    /// Effective exchange rate in basis points (received * 10_000 / sent).
    pub exchange_rate: u32,
    pub timestamp: u64,
}

// ── Suspicious Activity ───────────────────────────────────────────────────────

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SuspiciousActivityReason {
    LargePayment = 1,
    RapidRefunds = 2,
    ManyAuthFailures = 3,
}

// -- Subscriptions -------------------------------------------------------------

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubscriptionStatus {
    Active,
    Cancelled,
    Completed,
    /// A charge attempt failed (e.g. insufficient balance). The subscription
    /// remains chargeable once the subscriber tops up their balance.
    PastDue,
    /// The merchant paused charging while a failed payment is being sorted out
    /// with the payer. No cycle is charged until the subscription is resumed.
    Suspended,
}

/// Merchant-configurable policy for handling mid-cycle subscription cancellations.
///
/// Set per-merchant via `set_proration_policy`. Applies whenever a subscriber
/// cancels before their current billing cycle has elapsed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProrationPolicy {
    /// No refund is issued on cancellation. The subscriber retains access for
    /// the remainder of the paid cycle (default).
    NoRefund,
    /// The unused portion of the current cycle is refunded immediately.
    /// Refund amount = plan_amount × (remaining_secs / interval_secs).
    Prorate,
    /// A fixed grace period (in seconds) is offered after cancellation.
    /// No refund is issued, but no further charges occur during the grace window.
    GracePeriod(u64),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubscriptionPlan {
    pub plan_id: String,
    pub token: Address,
    pub amount: i128,
    pub interval_secs: u64,
    pub max_cycles: u32,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Subscription {
    pub subscription_id: String,
    pub plan_id: String,
    pub merchant: Address,
    pub subscriber: Address,
    pub status: SubscriptionStatus,
    pub cycles_charged: u32,
    /// Timestamp the interval is measured from: subscribe time until the first
    /// charge, then the time of the most recent charge.
    pub last_charged_at: u64,
    /// Timestamp at/after which the next charge is permitted. Advanced by the
    /// plan interval on every successful charge.
    pub next_due_at: u64,
    pub created_at: u64,
}

/// Data payload for `lumenflow/subscription_charged`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubscriptionChargedEvent {
    pub subscription_id: String,
    pub merchant: Address,
    pub subscriber: Address,
    pub amount: i128,
    pub token: Address,
    pub charged_at: u64,
    pub next_due_at: u64,
}

// ── Event payload types ───────────────────────────────────────────────────────
//
// Each struct below is the canonical schema for a contract event's data field.
// Using `#[contracttype]` ensures the XDR encoding is stable and can be decoded
// off-chain against generated SDK bindings.

/// Data payload for `lumenflow/payment_processed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentProcessedEvent {
    pub order_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/refund_initiated`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundInitiatedEvent {
    pub refund_id: String,
    pub order_id: String,
    pub initiator: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/refund_approved`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundApprovedEvent {
    pub refund_id: String,
    pub order_id: String,
    pub merchant: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/refund_rejected`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundRejectedEvent {
    pub refund_id: String,
    pub order_id: String,
    pub merchant: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/refund_executed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundExecutedEvent {
    pub refund_id: String,
    pub order_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub amount: i128,
    pub token: Address,
}

/// Data payload for `lumenflow/multisig_initiated`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MultisigInitiatedEvent {
    pub payment_id: String,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    pub required_signatures: u32,
}

/// Data payload for `lumenflow/multisig_executed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MultisigExecutedEvent {
    pub payment_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/payment_request_paid`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentRequestPaidEvent {
    pub request_id: String,
    pub payer: Address,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
}

/// Data payload for `lumenflow/payment_status_updated`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentStatusUpdatedEvent {
    pub order_id: String,
    pub status: PaymentStatus,
    pub refunded_amount: i128,
    pub original_amount: i128,
}

/// Data payload for `lumenflow/payment_cancelled_by_payer`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentCancelledByPayerEvent {
    pub order_id: String,
    pub payer: Address,
}

// ── Diagnostic event payloads (issue #1589) ───────────────────────────────────
//
// These events are emitted on performance-critical paths so that off-chain
// monitoring (see `lumenflow_exporter.py`) can track contract execution
// metrics. Each payload carries a `ledger_sequence_delta` — the difference
// between the ledger sequence at which the operation was observed and the
// ledger sequence at which it was initiated — which serves as a
// duration-equivalent measure of execution latency.

/// Topic symbol for the payment-processed diagnostic event.
pub const TOPIC_PAYMENT_PROCESSED_DIAGNOSTIC: &str = "payment_processed_diagnostic";
/// Topic symbol for the refund-issued diagnostic event.
pub const TOPIC_REFUND_ISSUED_DIAGNOSTIC: &str = "refund_issued_diagnostic";
/// Topic symbol for the batch-payment-completed diagnostic event.
pub const TOPIC_BATCH_PAYMENT_COMPLETED_DIAGNOSTIC: &str = "batch_payment_completed_diagnostic";

/// Data payload for `lumenflow/payment_processed_diagnostic`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaymentProcessedDiagnostic {
    pub order_id: String,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    /// Ledger sequence delta (duration-equivalent) for this operation.
    pub ledger_sequence_delta: u32,
}

/// Data payload for `lumenflow/refund_issued_diagnostic`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefundIssuedDiagnostic {
    pub refund_id: String,
    pub order_id: String,
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    /// Ledger sequence delta (duration-equivalent) for this operation.
    pub ledger_sequence_delta: u32,
}

/// Data payload for `lumenflow/batch_payment_completed_diagnostic`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatchPaymentCompletedDiagnostic {
    /// Number of payments successfully processed in the batch.
    pub batch_size: u32,
    /// Aggregate amount processed across the batch.
    pub total_amount: i128,
    /// Ledger sequence delta (duration-equivalent) for the whole batch.
    pub ledger_sequence_delta: u32,
}

// ── Admin Audit Log ───────────────────────────────────────────────────────────

/// The type of admin action recorded in the audit log.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdminActionType {
    SetAdmin,
    TransferAdmin,
    PauseContract,
    UnpauseContract,
    AddAllowedToken,
    RemoveAllowedToken,
    SetPlatformFee,
    SetLargePaymentThreshold,
    SetPaymentCleanupPeriod,
    SetMultisigExpiryDuration,
    SetRefundWindow,
    SetMinRefundAmount,
    SetMerchantRefundWindow,
    DeactivateMerchant,
    ReactivateMerchant,
    VerifyMerchant,
    UnverifyMerchant,
    ArchivePaymentRecord,
    CleanupExpiredPayments,
    SetPauseGuardians,
    UpgradeContract,
    ConfirmMerchantDataDeletion,
    EmergencyWithdraw,
    SuspendMerchant,
    UnsuspendMerchant,
    SuspendAllMerchants,
    LiftGlobalSuspension,
    RotateAdmin,
    CancelAdminRotation,
    UpdateMerchantCategory,
    Other,
}

// ── Upgrade proposal (Issue #1611) ───────────────────────────────────────────

/// A pending contract upgrade proposal created by `propose_upgrade`.
/// Advances through propose → (optional approvals) → execute or cancel.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpgradeProposal {
    pub new_wasm_hash: soroban_sdk::BytesN<32>,
    /// Ledger sequence at which the proposal was submitted.
    pub proposed_at_ledger: u32,
    /// Admin address that submitted the proposal.
    pub proposed_by: Address,
    /// True once `execute_upgrade` succeeds.
    pub executed: bool,
    /// True once `cancel_upgrade` is called.
    pub cancelled: bool,
}

/// A single immutable entry in the admin audit log.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminAuditEntry {
    /// Sequential index (0-based) of this entry in the log.
    pub index: u32,
    /// The type of admin action performed.
    pub action: AdminActionType,
    /// The admin address that performed the action.
    pub caller: Address,
    /// Optional human-readable summary of key parameters (e.g. "token=C...").
    pub params: String,
    /// Unix timestamp of the ledger at the time of the action.
    pub timestamp: u64,
    /// Ledger sequence number at the time of the action.
    pub ledger_sequence: u32,
}

// ── Global suspension ─────────────────────────────────────────────────────────

/// Data payload for `lumenflow/global_suspension`.
///
/// Emitted when an admin suspends or lifts the global suspension of all
/// merchant activity (issue #1674).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlobalSuspensionEvent {
    /// Unix timestamp of the ledger at the time of the action.
    pub timestamp: u64,
    /// The admin address that performed the action.
    pub admin: Address,
// ── Admin key rotation (multisig quorum, issue #1681) ─────────────────────────

/// Default number of signer approvals required to execute an admin rotation.
pub const DEFAULT_ADMIN_ROTATION_QUORUM: u32 = 2;
/// Default number of signers in the admin multisig set (2-of-3 by default).
pub const DEFAULT_ADMIN_ROTATION_SIGNERS: u32 = 3;
/// Default lifetime of a pending admin rotation (48 hours, in seconds).
pub const ADMIN_ROTATION_TIMEOUT_SECS: u64 = 48 * 60 * 60;

/// A pending admin key rotation awaiting multisig quorum approval.
///
/// Created by `rotate_admin` (or its proposal entrypoint) and executed once
/// `approvals.len() >= required_signatures` before `expires_at`. If the quorum
/// is not reached before `expires_at` the proposal times out and can no longer
/// be executed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingAdminRotation {
    /// The proposed new admin address.
    pub new_admin: Address,
    /// The current admin signer that proposed the rotation.
    pub proposer: Address,
    /// Current admin signers that have approved the rotation so far.
    pub approvals: Vec<Address>,
    /// Number of approvals required for the rotation to execute.
    pub required_signatures: u32,
    /// Unix timestamp at which the rotation was proposed.
    pub created_at: u64,
    /// Unix timestamp after which the rotation can no longer be executed.
    pub expires_at: u64,
    /// Set to `true` once the rotation has been executed.
    pub executed: bool,
    /// Set to `true` if the rotation was cancelled by an admin signer.
    pub cancelled: bool,
}

/// Data payload for `lumenflow/admin_rotation_proposed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationProposedEvent {
    pub new_admin: Address,
    pub proposer: Address,
    pub required_signatures: u32,
    pub expires_at: u64,
}

/// Data payload for `lumenflow/admin_rotation_approved`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationApprovedEvent {
    pub new_admin: Address,
    pub signer: Address,
    pub approvals: u32,
    pub required_signatures: u32,
}

/// Data payload for `lumenflow/admin_rotation_executed`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationExecutedEvent {
    pub previous_admin: Address,
    pub new_admin: Address,
    pub approvals: u32,
}

/// Data payload for `lumenflow/admin_rotation_cancelled`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminRotationCancelledEvent {
    pub new_admin: Address,
    pub cancelled_by: Address,
}
