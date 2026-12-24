use soroban_sdk::{contracttype, Address, Env, String, Vec};

use crate::error::PaymentError;
use crate::types::{
    AdminAuditEntry, DisputeRecord, EscrowRecord, GlobalStats, Merchant, MerchantStats,
    MultisigPayment, MerchantCommitment, PaymentOrder, PaymentRequest, PayerPaymentSummary,
    RefundRecord, Subscription, SubscriptionPlan, EscrowHold,
    MultisigPayment, MerchantCommitment, PaymentOrder, PaymentRequest, RefundRecord, Subscription,
    SubscriptionPlan, EscrowHold, UpgradeProposal,
};

// ── TTL / limit constants ─────────────────────────────────────────────────────

/// Minimum refund amount in stroops (default).
pub const MIN_REFUND_AMOUNT: i128 = 100;

/// Maximum number of payment IDs stored per account index.
pub const MAX_PAYMENT_IDS_PER_ACCOUNT: u32 = 10_000;

/// Warning threshold (90% of `MAX_PAYMENT_IDS_PER_ACCOUNT`) at which a
/// `payment_history_near_limit` event is emitted so integrators can react
/// before the hard cap halts further payments for the account.
pub const PAYMENT_HISTORY_WARNING_THRESHOLD: u32 = MAX_PAYMENT_IDS_PER_ACCOUNT * 9 / 10;

// ── Config defaults ───────────────────────────────────────────────────────────

/// Default platform fee: 0 bps (no fee). Admin should set explicitly at deploy time.
pub const DEFAULT_PLATFORM_FEE_BPS: u32 = 0;
/// Maximum allowed platform fee: 10 000 bps = 100 %. Prevents mis-configuration.
pub const MAX_PLATFORM_FEE_BPS: u32 = 10_000;
/// Maximum allowed fee in basis points for the fee module (issue #1518).
/// 10 000 bps = 100 %; values above this are rejected by `set_fee_config`.
pub const MAX_FEE_BPS: u32 = 10_000;
/// Default refund window: 30 days in seconds.
pub const DEFAULT_REFUND_WINDOW_SECS: u64 = 30 * 24 * 3600;
/// Minimum refund window: 1 hour in seconds. Prevents locking out refunds entirely.
pub const MIN_REFUND_WINDOW_SECS: u64 = 3600;
/// Default payment cleanup period: 30 days in seconds.
pub const DEFAULT_CLEANUP_PERIOD_SECS: u64 = 30 * 24 * 3600;
/// Default large-payment threshold in stroops (10 XLM equivalent).
pub const DEFAULT_LARGE_PAYMENT_THRESHOLD: i128 = 10_000_000;
/// Default maximum number of registered merchants (storage DoS guard).
pub const DEFAULT_MAX_MERCHANTS: u32 = 10_000;

// Approximate ledger-count equivalents (5-second ledgers):
//   1 year  ≈ 6_307_200 ledgers
//   2 years ≈ 12_614_400 ledgers
/// Canonical TTL (in ledgers) applied to every persistent storage entry on
/// both write and read.  ≈ 2 years at 5-second ledgers.  This is the single
/// source of truth for persistent-entry TTLs; all `get_*` helpers extend the
/// entry's TTL by this amount after a successful read so that read-heavy
/// paths (e.g. `get_payment` in read-only queries) never let an active record
/// be archived.
pub const LEDGERS_TO_LIVE: u32 = 12_614_400; // 2 years

pub const MERCHANT_TTL_LEDGERS: u32 = LEDGERS_TO_LIVE; // 2 years
pub const PAYMENT_TTL_LEDGERS: u32 = LEDGERS_TO_LIVE; // 2 years
pub const REFUND_TTL_LEDGERS: u32 = 6_307_200; // 1 year
pub const MULTISIG_TTL_LEDGERS: u32 = 6_307_200; // 1 year
pub const SUBSCRIPTION_TTL_LEDGERS: u32 = 12_614_400; // 2 years
/// TTL for dispute records — 1 year; disputes outlive the refund window.
pub const DISPUTE_TTL_LEDGERS: u32 = 6_307_200; // 1 year
/// TTL for payment-history index entries (merchant/payer payment ID lists).
pub const PAYMENT_INDEX_TTL_LEDGERS: u32 = 12_614_400; // 2 years
/// TTL for refund index entries (order → refund ID lists).
pub const REFUND_INDEX_TTL_LEDGERS: u32 = 6_307_200; // 1 year
/// TTL for replay-protection nonce entries — matches the payment window.
pub const NONCE_TTL_LEDGERS: u32 = 12_614_400; // 2 years
/// TTL for GDPR data-deletion request records.
pub const DELETION_REQUEST_TTL_LEDGERS: u32 = 6_307_200; // 1 year
/// TTL for escrow records — 1 year; escrows are expected to resolve well within this window.
pub const ESCROW_TTL_LEDGERS: u32 = 6_307_200; // 1 year
/// TTL for conditional escrow hold records — 1 year.
pub const ESCROW_HOLD_TTL_LEDGERS: u32 = 6_307_200; // 1 year
/// TTL for admin audit log entries — 2 years to support long-duration compliance needs.
pub const ADMIN_AUDIT_TTL_LEDGERS: u32 = 12_614_400; // 2 years
/// TTL for merchant registration commitments (≈ 100 × 5 s = 500 s ≈ 8 minutes).
pub const COMMITMENT_TTL_LEDGERS: u32 = 100;
/// TTL for rate-limit counters — kept alive for 2 windows so a counter is not
/// silently dropped mid-window.
pub const RATE_LIMIT_TTL_LEDGERS: u32 = 600;
/// TTL for auth failure/lockout entries — kept for 2× the lockout duration.
pub const AUTH_TTL_LEDGERS: u32 = 2_000;
/// TTL for per-merchant limit-usage tracking entries (payment amount and
/// rate-limit usage plus dedup flags) — 2 years, matching other merchant data.
pub const MERCHANT_LIMIT_USAGE_TTL_LEDGERS: u32 = 12_614_400; // 2 years

/// Warning threshold (80% of a configured limit) at which a
/// `MerchantLimitApproachingEvent` is emitted so merchants can adjust their
/// integration or request a limit increase before hitting the hard cap.
pub const LIMIT_APPROACHING_THRESHOLD_BPS: u32 = 8_000; // 80 %
=======

// ── Compile-time TTL bound assertions ─────────────────────────────────────────
// Soroban Mainnet maximum persistent entry TTL (3,110,400 ledgers ≈ 6 months).
// Our values intentionally exceed the single-call max because extend_ttl is
// called on every write; the host caps each individual extension at max_entry_ttl.
// These assertions guard against values so large they would be meaningless or
// would indicate a copy-paste error (upper bound: 5 × max ≈ 30 months, comfortably
// above our 2-year maximum but well below any clearly erroneous value).
pub const SOROBAN_MAX_ENTRY_TTL: u32 = 3_110_400;

const _: () = {
    assert!(
        LEDGERS_TO_LIVE <= SOROBAN_MAX_ENTRY_TTL * 5,
        "LEDGERS_TO_LIVE exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        MERCHANT_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "MERCHANT_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        PAYMENT_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "PAYMENT_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        REFUND_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "REFUND_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        MULTISIG_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "MULTISIG_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        SUBSCRIPTION_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "SUBSCRIPTION_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        DISPUTE_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "DISPUTE_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        PAYMENT_INDEX_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "PAYMENT_INDEX_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        REFUND_INDEX_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "REFUND_INDEX_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        NONCE_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "NONCE_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        DELETION_REQUEST_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "DELETION_REQUEST_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        ESCROW_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "ESCROW_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        ESCROW_HOLD_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "ESCROW_HOLD_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        ADMIN_AUDIT_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "ADMIN_AUDIT_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        COMMITMENT_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "COMMITMENT_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        RATE_LIMIT_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "RATE_LIMIT_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
    assert!(
        AUTH_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
        "AUTH_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
    );
};

// ── Storage keys ──────────────────────────────────────────────────────────────

#[contracttype]
pub enum DataKey {
    Admin,
    Paused,
    /// Replaced verbose `CleanupPeriod` — short code `CP`.
    CP,
    GlobalStats,
    Merchant(Address),
    /// Replaced verbose `MerchantList` — short code `ML`.
    ML,
    /// Replaced verbose `MerchantStats` — short code `MS`.
    MS(Address),
    Payment(String),
    /// Replaced verbose `MerchantPayments` — short code `MP`.
    MP(Address),
    /// Replaced verbose `PayerPayments` — short code `PP`.
    PP(Address),
    Refund(String),
    RefundRetentionPeriod,
    /// Replaced verbose `OrderRefunds` — short code `OR`.
    OR(String),
    Dispute(String),
    Multisig(String),
    PaymentRequest(String),
    /// Index of all outstanding payment request IDs, used for bulk cleanup.
    PaymentRequestIndex,
    /// Replaced verbose `LargePaymentThreshold` — short code `LPT`.
    LPT,
    /// Replaced verbose `AllowedToken` — short code `AT`.
    AT(Address),
    /// Ordered index of allowed token addresses (short code `ATL`) used by
    /// `get_allowed_tokens` pagination.
    ATL,
    /// Replaced verbose `MultisigExpiryDuration` — short code `MED`.
    MED,
    /// Replaced verbose `MinRefundAmount` — short code `MRA`.
    MRA,
    /// Replaced verbose `PlatformFeeBps` — short code `PFB`.
    PFB,
    /// Replaced verbose `FeeRecipient` — short code `FR`.
    FR,
    /// Replaced verbose `RefundWindow` — short code `RW`.
    RW,
    Nonce(Address),
    MerchantNonce(Address),
    StoredVersion,
    SubscriptionPlan(String),
    Subscription(String),
    SubscriptionReserve(Address, Address),
    /// Legacy aliases retained for storage compatibility with existing deployments.
    SP(String),
    Sub(String),
    SR(Address, Address),
    /// Global rate-limit cap (max payments per merchant per window).
    RateLimitPerWindow,
    /// Rolling-window counter for a merchant: (merchant, window_start_ledger) → count.
    RateLimitCounter(Address, u32),
    /// Time-locked escrow record keyed by order_id.
    Escrow(String),
    /// Auth failure counter for rate-limiting (Issue #628): (address) → (failure_count, first_fail_ledger).
    AuthFailCount(Address),
    /// Auth lockout expiry (Issue #628): (address) → ledger at which lockout expires.
    AuthLockoutUntil(Address),
    StoredContractVersion,
    StorageVersion,
    SV,
    PR,
    ULU,
    PG,
    EPA,
    AllowedIssuer(Address),
    DeletionRequest(Address),
    ReferralFeeBps,
    MerchantCommitment(Address),
    /// Conditional escrow hold keyed by escrow_id.
    EscrowHold(String),
    /// Merchant-configured proration policy for subscription cancellations (Issue #1610).
    MerchantProrationPolicy(Address),
    /// Admin audit log entry keyed by index.
    AdminAuditEntry(u32),
    /// Total count of admin audit log entries (append-only counter).
    AdminAuditCount,
    /// Configurable maximum audit log entries before oldest-first eviction.
    AdminAuditMaxEntries,
    /// Configurable maximum signers per multisig payment (issue #1269). Short code `MSL`.
    MSL,
    /// Treasury address for governance-controlled emergency withdrawals.
    TreasuryAddress,
    /// Emergency lock period in seconds (default 90 days). Escrows older than this
    /// are eligible for emergency withdrawal.
    EmergencyLockPeriod,
    /// Approval set for a pending emergency withdrawal, keyed by escrow order_id.
    /// Stores the Vec<Address> of admins that have approved.
    EWA(String),
    /// Per-merchant payment-amount usage for the current limit period
    /// (issue #1649): merchant → amount used in the current period.
    MLU(Address),
    /// Per-merchant rate-limit usage for the current rate-limit window
    /// (issue #1649): merchant → count used in the current window.
    MLR(Address),
    /// Dedup flag for the approaching-limit notification on the payment-amount
    /// limit (issue #1649): merchant → period identifier for which the event
    /// has already been emitted.
    MLUD(Address),
    /// Dedup flag for the approaching-limit notification on the rate limit
    /// (issue #1649): merchant → window start ledger for which the event has
    /// already been emitted.
    MLRD(Address),
    /// Secondary index mapping a normalized (lowercase, trimmed) merchant name
    /// to the merchant's address (issue #1732).
    MerchantNameIndex(String),
    /// Index of all dispute IDs, used for admin review-queue enumeration.
    DisputeIds,
    /// Global emergency flag suspending all merchant activity (issue #1674).
    AllMerchantsSuspended,
    /// Global index of all multisig payment IDs, used for pending-signature queries.
    MultisigIndex,
    /// Pending admin key rotation awaiting multisig quorum approval (issue #1681).
    PendingAdminRotation,
    /// Configurable multisig quorum required to approve an admin key rotation.
    AdminRotationQuorum,
    /// Secondary index mapping (merchant, external_id) → LumenFlow order_id
    /// for external order management system integration (issue #1694).
    ExternalIdIndex(Address, String),
    /// Last self-service merchant category change timestamp (issue #1663).
    MerchantCategoryUpdatedAt(Address),
    /// Self-service merchant deactivation flag (issue #1676).
    MerchantDeactivated(Address),
    /// Pending contract upgrade proposal (Issue #1611).
    UpgradeProposal,
    /// Tracks which admin address has approved the pending upgrade (Issue #1611).
    UpgradeApprovals(Address),
    /// Count of approvals collected for the pending upgrade (Issue #1611).
    UpgradeApprovalCount,
    /// Per-payer rate limit counter: (payer, window_start_ledger) → count (Issue #1613).
    PayerRateLimitCounter(Address, u32),
    /// Configured per-payer rate limit max (payments per window). Default 50 (Issue #1613).
    PayerRateLimitMax,
    /// Per-payer window length in ledgers. Default = ~24h (Issue #1613).
    PayerRateLimitWindow,
    /// Signature expiry window in seconds (Issue #1350). Short code `SEW`.
    SEW,
    /// Maximum active payment requests per merchant.
    MaxActivePaymentRequests,
    /// Count of active (non-expired) payment requests per merchant.
    MerchantActiveRequests(Address),
}
=======

/// The schema version this binary was compiled against.
/// Bump this constant whenever a `#[contracttype]` struct or enum is changed in
/// a way that is not backwards-compatible (field added without `Option`, variant
/// reordered, type changed, etc.).
///
/// v2 (issue #1592): added `DataKey::MPL(Address)` for the per-merchant maximum
/// payment amount.  This is a purely additive variant, so existing entries are
/// unaffected and no data migration is required.
pub const CURRENT_STORAGE_VERSION: u32 = 2;

/// Timelock in ledgers before an upgrade can be executed (~24 h at 5-second ledgers).
pub const UPGRADE_TIMELOCK_LEDGERS: u32 = 17_280;
/// Minimum approvals required to execute an upgrade (multisig threshold).
pub const UPGRADE_REQUIRED_APPROVALS: u32 = 2;

/// Approximate serialised size of `GlobalStats` in bytes (2×u32 + 3×i128 = 56).
/// Soroban host limit is 65,536 bytes. Update this comment when fields are added.
pub const GLOBAL_STATS_APPROX_BYTES: usize = 56;

// ── Admin ─────────────────────────────────────────────────────────────────────

pub fn get_admin(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::Admin)
}

pub fn set_admin(env: &Env, admin: &Address) {
    env.storage().instance().set(&DataKey::Admin, admin);
}

// ── Pause ─────────────────────────────────────────────────────────────────────

pub fn get_paused(env: &Env) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::Paused)
        .unwrap_or(false)
}

pub fn set_paused(env: &Env, paused: bool) {
    env.storage().instance().set(&DataKey::Paused, &paused);
}

// ── Global merchant suspension (issue #1674) ──────────────────────────────────

/// Returns `true` if all merchant activity has been globally suspended.
/// Defaults to `false` when the flag has never been set.
pub fn get_all_merchants_suspended(env: &Env) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::AllMerchantsSuspended)
        .unwrap_or(false)
}

/// Set or clear the global merchant suspension flag and extend the instance TTL.
pub fn set_all_merchants_suspended(env: &Env, suspended: bool) {
    env.storage()
        .instance()
        .set(&DataKey::AllMerchantsSuspended, &suspended);
    extend_instance_ttl(env);
}

// ── Cleanup period ────────────────────────────────────────────────────────────

pub fn get_cleanup_period(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::CP)
        .unwrap_or(DEFAULT_CLEANUP_PERIOD_SECS)
}

pub fn set_cleanup_period(env: &Env, period: u64) {
    env.storage().instance().set(&DataKey::CP, &period);
}

// ── Platform fee ──────────────────────────────────────────────────────────────

pub fn get_platform_fee_bps(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::PFB)
        .unwrap_or(DEFAULT_PLATFORM_FEE_BPS)
}

pub fn set_platform_fee_bps(env: &Env, fee_bps: u32) {
    env.storage().instance().set(&DataKey::PFB, &fee_bps);
}

pub fn get_fee_recipient(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::FR)
}

pub fn set_fee_recipient(env: &Env, recipient: &Address) {
    env.storage().instance().set(&DataKey::FR, recipient);
}

// ── Fee module config (issue #1518) ───────────────────────────────────────────

/// TTL for the fee config entry — 2 years, matching other config singletons.
pub const FEE_CONFIG_TTL_LEDGERS: u32 = 12_614_400;

/// Return the stored fee module configuration `(recipient, bps)`, if any.
///
/// A missing entry (or a stored `bps` of 0) means the fee module is disabled.
pub fn get_fee_config(env: &Env) -> Option<(Address, u32)> {
    env.storage().instance().get(&DataKey::FeeConfig)
}

/// Persist the fee module configuration `(recipient, bps)`.
///
/// Callers are responsible for validating `bps <= MAX_FEE_BPS` and for
/// admin authorization before invoking this function.
pub fn set_fee_config(env: &Env, recipient: &Address, bps: u32) {
    let key = DataKey::FeeConfig;
    env.storage().instance().set(&key, &(recipient.clone(), bps));
    env.storage()
        .instance()
        .extend_ttl(FEE_CONFIG_TTL_LEDGERS, FEE_CONFIG_TTL_LEDGERS);
}

// ── Refund window ─────────────────────────────────────────────────────────────

pub fn get_refund_window(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::RW)
        .unwrap_or(DEFAULT_REFUND_WINDOW_SECS)
}

pub fn set_refund_window(env: &Env, window_secs: u64) {
    env.storage().instance().set(&DataKey::RW, &window_secs);
}

/// How long (seconds) a refund record is retained after it reaches a terminal
/// state (Completed or Rejected).  Defaults to 90 days.
pub fn get_refund_retention_period(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::RefundRetentionPeriod)
        .unwrap_or(90 * 24 * 3600)
}

pub fn set_refund_retention_period(env: &Env, period: u64) {
    env.storage()
        .instance()
        .set(&DataKey::RefundRetentionPeriod, &period);
}

// ── Suspicious Activity Thresholds ────────────────────────────────────────────

pub fn get_large_payment_threshold(env: &Env) -> i128 {
    env.storage()
        .instance()
        .get(&DataKey::LPT)
        .unwrap_or(DEFAULT_LARGE_PAYMENT_THRESHOLD)
}

pub fn set_large_payment_threshold(env: &Env, threshold: i128) {
    env.storage().instance().set(&DataKey::LPT, &threshold);
}

pub fn get_min_refund_amount(env: &Env) -> i128 {
    env.storage()
        .instance()
        .get(&DataKey::MRA)
        .unwrap_or(MIN_REFUND_AMOUNT)
}

pub fn set_min_refund_amount(env: &Env, amount: i128) {
    env.storage().instance().set(&DataKey::MRA, &amount);
}

// ── Global stats ──────────────────────────────────────────────────────────────

pub fn get_global_stats(env: &Env) -> GlobalStats {
    env.storage()
        .instance()
        .get(&DataKey::GlobalStats)
        .unwrap_or(GlobalStats {
            total_payments: 0,
            total_volume: 0,
            total_refunds: 0,
            total_refund_volume: 0,
            active_merchants: 0,
        })
}

pub fn set_global_stats(env: &Env, stats: &GlobalStats) {
    env.storage().instance().set(&DataKey::GlobalStats, stats);
}

// ── Merchant stats ─────────────────────────────────────────────────────────────

pub fn get_merchant_stats(env: &Env, merchant: &Address) -> MerchantStats {
    env.storage()
        .instance()
        .get(&DataKey::MS(merchant.clone()))
        .unwrap_or(MerchantStats {
            total_payments: 0,
            total_volume: 0,
            total_refunds: 0,
            total_refund_volume: 0,
            total_refunded: 0,
            refund_count: 0,
            resolved_dispute_count: 0,
        })
}

pub fn set_merchant_stats(env: &Env, merchant: &Address, stats: &MerchantStats) {
    env.storage()
        .instance()
        .set(&DataKey::MS(merchant.clone()), stats);
}

/// Record a refund against `merchant`'s stats: increments `total_refunded` by
/// `amount` and `refund_count` by 1, then persists the updated stats.
pub fn record_merchant_refund(env: &Env, merchant: &Address, amount: i128) {
    let mut stats = get_merchant_stats(env, merchant);
    stats.total_refunded = stats.total_refunded.saturating_add(amount);
    stats.refund_count = stats.refund_count.saturating_add(1);
    set_merchant_stats(env, merchant, &stats);
}

/// Record a resolved dispute against `merchant`'s stats: increments
/// `resolved_dispute_count` by 1, then persists the updated stats.
pub fn record_merchant_dispute_resolved(env: &Env, merchant: &Address) {
    let mut stats = get_merchant_stats(env, merchant);
    stats.resolved_dispute_count = stats.resolved_dispute_count.saturating_add(1);
    set_merchant_stats(env, merchant, &stats);
}

// NOTE: `MS` (merchant stats) and `GlobalStats` live in *instance* storage, whose
// TTL is extended once per invocation by the contract entrypoints via
// `extend_instance_ttl`. They are not persistent entries and therefore do not
// require per-key `extend_ttl` calls here.

// ── Merchant ──────────────────────────────────────────────────────────────────

pub fn get_merchant(env: &Env, address: &Address) -> Option<Merchant> {
    let key = DataKey::Merchant(address.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

/// Return the merchant-specific refund window in seconds, if the merchant has
/// configured one.  `None` means the caller should fall back to the global
/// default via [`get_refund_window`].
pub fn get_merchant_refund_window(env: &Env, address: &Address) -> Option<u64> {
    get_merchant(env, address).and_then(|m| m.refund_window_secs)
}

/// Persist a merchant-specific refund window on the merchant profile.
///
/// Returns `PaymentError::MerchantNotFound` if the merchant is not registered.
/// The caller is responsible for authorization (merchant only) and for
/// validating the window against [`MIN_REFUND_WINDOW_SECS`].
pub fn set_merchant_refund_window(
    env: &Env,
    address: &Address,
    window_secs: u64,
) -> Result<(), PaymentError> {
    let mut merchant = get_merchant(env, address).ok_or(PaymentError::MerchantNotFound)?;
    merchant.refund_window_secs = Some(window_secs);
    set_merchant(env, &merchant);
    Ok(())
}

/// Resolve the effective refund window for `merchant`: the merchant-specific
/// value when set, otherwise the global default.
pub fn get_effective_refund_window(env: &Env, merchant: &Address) -> u64 {
    get_merchant_refund_window(env, merchant).unwrap_or_else(|| get_refund_window(env))
}

pub fn set_merchant(env: &Env, merchant: &Merchant) {
    let key = DataKey::Merchant(merchant.address.clone());
    env.storage().persistent().set(&key, merchant);
    // Extend TTL so the merchant profile remains accessible for 2 years from
    // the last write. This prevents silent expiry of active merchant accounts.
    env.storage()
        .persistent()
        .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
}

/// Return the merchant's configured payout address override, if any.
///
/// When `Some`, payment token transfers should be sent to this address instead
/// of the merchant's registered wallet address (issue #1698).
pub fn get_merchant_payout_address(env: &Env, address: &Address) -> Option<Address> {
    get_merchant(env, address).and_then(|m| m.payout_address)
}

/// Persist a payout address override on the merchant profile.
///
/// Returns `PaymentError::MerchantNotFound` if the merchant is not registered.
/// The caller is responsible for authorization (merchant only).
pub fn set_merchant_payout_address(
    env: &Env,
    address: &Address,
    payout_address: Option<Address>,
) -> Result<(), PaymentError> {
    let mut merchant = get_merchant(env, address).ok_or(PaymentError::MerchantNotFound)?;
    merchant.payout_address = payout_address;
    set_merchant(env, &merchant);
    Ok(())
}

/// Resolve the effective payout destination for `merchant`: the configured
/// `payout_address` override when set, otherwise the merchant's own address.
pub fn get_effective_payout_address(env: &Env, merchant: &Address) -> Address {
    get_merchant_payout_address(env, merchant).unwrap_or_else(|| merchant.clone())
}

/// Extend the TTL of an existing merchant profile without rewriting it.
/// Called on merchant activity (e.g. new payments) so an active merchant's
/// profile never archives between explicit profile updates.
pub fn extend_merchant_ttl(env: &Env, address: &Address) {
    let key = DataKey::Merchant(address.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, MERCHANT_TTL_LEDGERS, MERCHANT_TTL_LEDGERS);
    }
}

/// Returns `true` if the merchant account has been deactivated via the
/// self-service deactivation flow (issue #1676).
///
/// The flag is stored in instance storage alongside the other merchant
/// configuration singletons so it is cheap to read on every payment path.
pub fn is_merchant_deactivated(env: &Env, address: &Address) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::MerchantDeactivated(address.clone()))
        .unwrap_or(false)
}

/// Persist the merchant deactivation flag.  Callers are responsible for
/// authorization and for validating that no pending payments or locked
/// escrows remain before setting this to `true`.
pub fn set_merchant_deactivated(env: &Env, address: &Address, deactivated: bool) {
    if deactivated {
        env.storage()
            .instance()
            .set(&DataKey::MerchantDeactivated(address.clone()), &true);
    } else {
        env.storage()
            .instance()
            .remove(&DataKey::MerchantDeactivated(address.clone()));
    }
}

/// Returns `true` if the merchant has any payment in `Pending` state.
///
/// Iterates the merchant's payment index (`MP(Address)`) and inspects each
/// referenced payment record.  Missing records (e.g. archived) are skipped.
pub fn merchant_has_pending_payments(env: &Env, merchant: &Address) -> bool {
    let ids = get_merchant_payment_ids(env, merchant);
    for id in ids.iter() {
        if let Some(payment) = get_payment(env, &id) {
            if payment.status == crate::types::PaymentStatus::Pending {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if the merchant has any escrow in `Locked` state.
///
/// Iterates the merchant's payment index (`MP(Address)`) and looks up the
/// escrow record (`Escrow(String)`) keyed by the same order id.  Missing
/// escrow records are skipped.
pub fn merchant_has_locked_escrows(env: &Env, merchant: &Address) -> bool {
    let ids = get_merchant_payment_ids(env, merchant);
    for id in ids.iter() {
        if let Some(escrow) = get_escrow(env, &id) {
            if escrow.status == crate::types::EscrowStatus::Locked {
                return true;
            }
        }
    }
    false
}

pub fn get_merchant_list(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::ML)
        .unwrap_or(Vec::new(env))
}

pub fn add_to_merchant_list(env: &Env, address: &Address) {
    let mut list = get_merchant_list(env);
    list.push_back(address.clone());
    env.storage().instance().set(&DataKey::ML, &list);
}

// ── Merchant name secondary index (issue #1732) ───────────────────────────────

/// Look up the merchant address indexed under `normalized_name`.
///
/// `normalized_name` must already be lowercase and trimmed (see
/// [`crate::normalize_merchant_name`]).  Extends the entry TTL on a hit.
pub fn get_merchant_by_name_index(env: &Env, normalized_name: &String) -> Option<Address> {
    let key = DataKey::MerchantNameIndex(normalized_name.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

/// Persist the `normalized_name → merchant address` index entry.
pub fn set_merchant_by_name_index(env: &Env, normalized_name: &String, address: &Address) {
    let key = DataKey::MerchantNameIndex(normalized_name.clone());
    env.storage().persistent().set(&key, address);
    env.storage()
        .persistent()
        .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
}

/// Remove the `normalized_name` index entry, if present.
pub fn remove_merchant_by_name_index(env: &Env, normalized_name: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::MerchantNameIndex(normalized_name.clone()));
}

// ── Instance TTL ──────────────────────────────────────────────────────────────
//
// All instance-storage keys (Admin, Paused, config singletons, GlobalStats,
// MerchantStats, MerchantList, …) share a single instance entry whose TTL is
// extended together. Entrypoints call `extend_instance_ttl` on every mutating
// invocation so the instance entry never archives while the contract is in use.

/// TTL applied to the contract instance entry (2 years, matching the longest
/// persistent TTL). The host caps each extension at `max_entry_ttl`.
pub const INSTANCE_TTL_LEDGERS: u32 = 12_614_400; // 2 years

const _INSTANCE_TTL_CHECK: () = assert!(
    INSTANCE_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
    "INSTANCE_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
);

/// Extend the TTL of the contract instance entry. Call from every mutating
/// entrypoint so instance-storage configuration keys never archive.
pub fn extend_instance_ttl(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(INSTANCE_TTL_LEDGERS, INSTANCE_TTL_LEDGERS);
}

// ── Payment ───────────────────────────────────────────────────────────────────

pub fn get_payment(env: &Env, order_id: &String) -> Option<PaymentOrder> {
    let key = DataKey::Payment(order_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

pub fn set_payment(env: &Env, payment: &PaymentOrder) {
    let key = DataKey::Payment(payment.order_id.clone());
    env.storage().persistent().set(&key, payment);
    // Extend TTL to 2 years on every write so payment records survive audits,
    // refund windows (30 days), and dispute resolution periods.
    env.storage()
        .persistent()
        .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
}

/// Persist an updated payment status for `order_id` in a single atomic write
/// and refresh the payment TTL.
///
/// Returns `PaymentError::PaymentNotFound` if no payment record exists for
/// `order_id`.  Callers are responsible for authorization and for validating
/// the status transition before invoking this helper.
pub fn update_payment_status(
    env: &Env,
    order_id: &String,
    status: crate::types::PaymentStatus,
) -> Result<PaymentOrder, PaymentError> {
    let mut payment = get_payment(env, order_id).ok_or(PaymentError::PaymentNotFound)?;
    payment.status = status;
    set_payment(env, &payment);
    Ok(payment)
}

/// Extend the TTL of an existing payment record without rewriting it.
/// Used by refund/dispute flows that reference a payment but do not modify it.
pub fn extend_payment_ttl(env: &Env, order_id: &String) {
    let key = DataKey::Payment(order_id.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, PAYMENT_TTL_LEDGERS, PAYMENT_TTL_LEDGERS);
    }
}

pub fn remove_payment(env: &Env, order_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::Payment(order_id.clone()));
}

// ── External ID secondary index (issue #1694) ─────────────────────────────────

/// Look up the LumenFlow `order_id` previously indexed for
/// `(merchant, external_id)`, if any.
pub fn get_external_id_index(
    env: &Env,
    merchant: &Address,
    external_id: &String,
) -> Option<String> {
    let key = DataKey::ExternalIdIndex(merchant.clone(), external_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

/// Persist the `(merchant, external_id) → order_id` mapping.
pub fn set_external_id_index(
    env: &Env,
    merchant: &Address,
    external_id: &String,
    order_id: &String,
) {
    let key = DataKey::ExternalIdIndex(merchant.clone(), external_id.clone());
    env.storage().persistent().set(&key, order_id);
    env.storage()
        .persistent()
        .extend_ttl(&key, PAYMENT_INDEX_TTL_LEDGERS, PAYMENT_INDEX_TTL_LEDGERS);
}

/// Remove the `(merchant, external_id)` index entry, if present.
pub fn remove_external_id_index(env: &Env, merchant: &Address, external_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::ExternalIdIndex(merchant.clone(), external_id.clone()));
}

pub fn get_merchant_payment_ids(env: &Env, merchant: &Address) -> Vec<String> {
    let key = DataKey::MP(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(Vec::new(env))
}

/// Current number of payment IDs indexed for `merchant`.
pub fn get_merchant_payment_count(env: &Env, merchant: &Address) -> u32 {
    get_merchant_payment_ids(env, merchant).len()
}

pub fn add_merchant_payment_id(
    env: &Env,
    merchant: &Address,
    order_id: &String,
) -> Result<(), PaymentError> {
    let mut ids = get_merchant_payment_ids(env, merchant);
    let old_len = ids.len();
    if old_len >= MAX_PAYMENT_IDS_PER_ACCOUNT {
        return Err(PaymentError::PaymentHistoryLimitExceeded);
    }
    ids.push_back(order_id.clone());
    let new_len = ids.len();
    let key = DataKey::MP(merchant.clone());
    env.storage().persistent().set(&key, &ids);
    env.storage()
        .persistent()
        .extend_ttl(&key, PAYMENT_INDEX_TTL_LEDGERS, PAYMENT_INDEX_TTL_LEDGERS);

    if old_len < PAYMENT_HISTORY_WARNING_THRESHOLD && new_len >= PAYMENT_HISTORY_WARNING_THRESHOLD {
        env.events().publish(
            ("lumenflow", "payment_history_near_limit", merchant.clone()),
            (new_len, MAX_PAYMENT_IDS_PER_ACCOUNT),
        );
    }
    Ok(())
}

pub fn get_payer_payment_ids(env: &Env, payer: &Address) -> Vec<String> {
    let key = DataKey::PP(payer.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(Vec::new(env))
}

/// Current number of payment IDs indexed for `payer`.
pub fn get_payer_payment_count(env: &Env, payer: &Address) -> u32 {
    get_payer_payment_ids(env, payer).len()
}

pub fn add_payer_payment_id(
    env: &Env,
    payer: &Address,
    order_id: &String,
) -> Result<(), PaymentError> {
    let mut ids = get_payer_payment_ids(env, payer);
    let old_len = ids.len();
    if old_len >= MAX_PAYMENT_IDS_PER_ACCOUNT {
        return Err(PaymentError::PaymentHistoryLimitExceeded);
    }
    ids.push_back(order_id.clone());
    let new_len = ids.len();
    let key = DataKey::PP(payer.clone());
    env.storage().persistent().set(&key, &ids);
    env.storage()
        .persistent()
        .extend_ttl(&key, PAYMENT_INDEX_TTL_LEDGERS, PAYMENT_INDEX_TTL_LEDGERS);

    if old_len < PAYMENT_HISTORY_WARNING_THRESHOLD && new_len >= PAYMENT_HISTORY_WARNING_THRESHOLD {
        env.events().publish(
            ("lumenflow", "payment_history_near_limit", payer.clone()),
            (new_len, MAX_PAYMENT_IDS_PER_ACCOUNT),
        );
    }
    Ok(())
}

// ── Refund ────────────────────────────────────────────────────────────────────

pub fn get_refund(env: &Env, refund_id: &String) -> Option<RefundRecord> {
    let key = DataKey::Refund(refund_id.clone());
    let value: Option<RefundRecord> = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    // Legacy refund records written before issue #1640 do not carry
    // `payment_created_at`.  Because the field is `Option<u64>`, Soroban's
    // deserializer leaves it as `None` for such entries; normalize explicitly
    // so readers always observe a well-formed record.
    value.map(|mut record| {
        if record.payment_created_at.is_none() {
            record.payment_created_at = None;
        }
        record
    })
}

pub fn set_refund(env: &Env, refund: &RefundRecord) {
    let key = DataKey::Refund(refund.refund_id.clone());
    // Normalize the optional audit field before persisting so that records
    // written by older callers (which may leave it unset) remain compatible
    // with newer readers.
    let mut normalized = refund.clone();
    if normalized.payment_created_at.is_none() {
        normalized.payment_created_at = None;
    }
    env.storage().persistent().set(&key, &normalized);
    // Extend TTL to 1 year; the full refund lifecycle (initiate → approve →
    // execute) completes well within this window.
    env.storage()
        .persistent()
        .extend_ttl(&key, REFUND_TTL_LEDGERS, REFUND_TTL_LEDGERS);
}

/// Extend the TTL of an existing refund record without rewriting it.
pub fn extend_refund_ttl(env: &Env, refund_id: &String) {
    let key = DataKey::Refund(refund_id.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, REFUND_TTL_LEDGERS, REFUND_TTL_LEDGERS);
    }
}

/// Append a status transition entry to the refund's `status_history` vec and
/// persist the updated record (issue #1701).
///
/// Returns `PaymentError::RefundNotFound` if the refund does not exist.
/// The refund record's TTL is extended on write, matching [`set_refund`].
pub fn append_refund_status_history(
    env: &Env,
    refund_id: &String,
    entry: &crate::types::RefundStatusHistoryEntry,
) -> Result<(), PaymentError> {
    let mut refund = get_refund(env, refund_id).ok_or(PaymentError::RefundNotFound)?;
    refund.status_history.push_back(entry.clone());
    set_refund(env, &refund);
    Ok(())
}

/// Return the recorded status-transition history for `refund_id`.
///
/// Legacy refund records written before issue #1701 have no history and
/// return an empty `Vec`.  Extends the refund record's TTL on read, matching
/// [`get_refund`].
pub fn get_refund_status_history(
    env: &Env,
    refund_id: &String,
) -> Vec<crate::types::RefundStatusHistoryEntry> {
    match get_refund(env, refund_id) {
        Some(refund) => refund.status_history,
        None => Vec::new(env),
    }
}

pub fn get_order_refund_ids(env: &Env, order_id: &String) -> Vec<String> {
    let key = DataKey::OR(order_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(Vec::new(env))
}

pub fn add_order_refund_id(env: &Env, order_id: &String, refund_id: &String) {
    let mut ids = get_order_refund_ids(env, order_id);
    ids.push_back(refund_id.clone());
    let key = DataKey::OR(order_id.clone());
    env.storage().persistent().set(&key, &ids);
    // Extend TTL so the refund index survives as long as the refund records it
    // references (1-year window).
    env.storage()
        .persistent()
        .extend_ttl(&key, REFUND_INDEX_TTL_LEDGERS, REFUND_INDEX_TTL_LEDGERS);
}

pub fn remove_order_refund_index(env: &Env, order_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::OR(order_id.clone()));
}

// ── Dispute ───────────────────────────────────────────────────────────────────

pub fn get_dispute(env: &Env, dispute_id: &String) -> Option<DisputeRecord> {
    let key = DataKey::Dispute(dispute_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, DISPUTE_TTL_LEDGERS, DISPUTE_TTL_LEDGERS);
    }
    value
}

/// Look up a dispute by ID, returning `PaymentError::DisputeNotFound` when the
/// record does not exist.  TTL extension matches [`get_dispute`].
pub fn get_dispute_or_err(env: &Env, dispute_id: &String) -> Result<DisputeRecord, PaymentError> {
    get_dispute(env, dispute_id).ok_or(PaymentError::DisputeNotFound)
}

/// Resolve the payment associated with a dispute's `order_id`, returning
/// `PaymentError::PaymentNotFound` when the payment record is missing.
/// TTL extension matches [`get_payment`].
pub fn get_dispute_payment(
    env: &Env,
    dispute: &DisputeRecord,
) -> Result<PaymentOrder, PaymentError> {
    get_payment(env, &dispute.order_id).ok_or(PaymentError::PaymentNotFound)
}

pub fn set_dispute(env: &Env, dispute: &DisputeRecord) {
    let key = DataKey::Dispute(dispute.dispute_id.clone());
    env.storage().persistent().set(&key, dispute);
    // Extend TTL to 1 year so dispute records outlive the refund window.
    env.storage()
        .persistent()
        .extend_ttl(&key, DISPUTE_TTL_LEDGERS, DISPUTE_TTL_LEDGERS);

    // Maintain the dispute ID index so admins can enumerate disputes.
    // Push only on first insert to avoid duplicates.
    let mut ids = get_dispute_ids(env);
    if !ids.contains(&dispute.dispute_id) {
        if ids.len() < MAX_PAYMENT_IDS_PER_ACCOUNT {
            ids.push_back(dispute.dispute_id.clone());
            let index_key = DataKey::DisputeIds;
            env.storage().persistent().set(&index_key, &ids);
            env.storage().persistent().extend_ttl(
                &index_key,
                DISPUTE_TTL_LEDGERS,
                DISPUTE_TTL_LEDGERS,
            );
        }
    }
}

/// Return the list of all dispute IDs recorded in the dispute index.
pub fn get_dispute_ids(env: &Env) -> Vec<String> {
    let key = DataKey::DisputeIds;
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(Vec::new(env))
}

/// Return all dispute records referenced by the dispute index, in index order.
/// Each record is read via [`get_dispute`], which also extends its TTL.
pub fn get_all_disputes(env: &Env) -> Vec<DisputeRecord> {
    let ids = get_dispute_ids(env);
    let mut disputes = Vec::new(env);
    for id in ids.iter() {
        if let Some(dispute) = get_dispute(env, &id) {
            disputes.push_back(dispute);
        }
    }
    disputes
}

pub fn remove_refund(env: &Env, refund_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::Refund(refund_id.clone()));
}

// ── Dispute arbiter (Issue #1575) ─────────────────────────────────────────────

/// TTL for arbiter assignment and vote records — 1 year, matching dispute
/// records so the resolution trail outlives the refund window.
pub const ARBITER_TTL_LEDGERS: u32 = REFUND_TTL_LEDGERS;

const _ARBITER_TTL_CHECK: () = assert!(
    ARBITER_TTL_LEDGERS <= SOROBAN_MAX_ENTRY_TTL * 5,
    "ARBITER_TTL_LEDGERS exceeds safe range (5 × max_entry_ttl)"
);

/// Return the arbiter currently assigned to `dispute_id`, if any.
pub fn get_arbiter(env: &Env, dispute_id: &String) -> Option<Address> {
    env.storage()
        .persistent()
        .get(&DataKey::Arbiter(dispute_id.clone()))
}

/// Assign (or replace) the arbiter for `dispute_id`.
///
/// Callers are responsible for authorization and for recording the change in
/// the admin audit log via [`append_admin_audit_entry`].
pub fn set_arbiter(env: &Env, dispute_id: &String, arbiter: &Address) {
    let key = DataKey::Arbiter(dispute_id.clone());
    env.storage().persistent().set(&key, arbiter);
    env.storage()
        .persistent()
        .extend_ttl(&key, ARBITER_TTL_LEDGERS, ARBITER_TTL_LEDGERS);
}

/// Remove the arbiter assignment for `dispute_id`, if present.
pub fn remove_arbiter(env: &Env, dispute_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::Arbiter(dispute_id.clone()));
}

/// Return the recorded arbiter vote for `dispute_id`, if any.
pub fn get_arbiter_vote(env: &Env, dispute_id: &String) -> Option<crate::types::ArbiterVote> {
    env.storage()
        .persistent()
        .get(&DataKey::ArbiterVote(dispute_id.clone()))
}

/// Persist the binding arbiter vote for `dispute_id`.
pub fn set_arbiter_vote(env: &Env, vote: &crate::types::ArbiterVote) {
    let key = DataKey::ArbiterVote(vote.dispute_id.clone());
    env.storage().persistent().set(&key, vote);
    env.storage()
        .persistent()
        .extend_ttl(&key, ARBITER_TTL_LEDGERS, ARBITER_TTL_LEDGERS);
}

// ── Multisig ──────────────────────────────────────────────────────────────────

pub fn get_multisig(env: &Env, payment_id: &String) -> Option<MultisigPayment> {
    let key = DataKey::Multisig(payment_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

pub fn set_multisig(env: &Env, ms: &MultisigPayment) {
    let key = DataKey::Multisig(ms.payment_id.clone());
    env.storage().persistent().set(&key, ms);
    // Extend TTL to 1 year; multisig payments are typically executed quickly
    // but the record is kept for history and potential refund initiation.
    env.storage()
        .persistent()
        .extend_ttl(&key, MULTISIG_TTL_LEDGERS, MULTISIG_TTL_LEDGERS);
    add_multisig_id(env, &ms.payment_id);
}

/// Extend the TTL of an existing multisig payment without rewriting it.
/// Called on each signature approval so a slow-to-approve payment never
/// archives mid-collection.
pub fn extend_multisig_ttl(env: &Env, payment_id: &String) {
    let key = DataKey::Multisig(payment_id.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, MULTISIG_TTL_LEDGERS, MULTISIG_TTL_LEDGERS);
    }
}

pub fn remove_multisig(env: &Env, payment_id: &String) {
    env.storage()
        .persistent()
        .remove(&DataKey::Multisig(payment_id.clone()));
    remove_multisig_id(env, payment_id);
}

/// Return the IDs of all multisig payments currently tracked in the index.
pub fn get_all_multisig_ids(env: &Env) -> Vec<String> {
    let key = DataKey::MultisigIndex;
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(Vec::new(env))
}

/// Record a multisig payment ID in the global multisig index (idempotent).
pub fn add_multisig_id(env: &Env, payment_id: &String) {
    let mut ids = get_all_multisig_ids(env);
    if !ids.contains(payment_id) {
        ids.push_back(payment_id.clone());
        let key = DataKey::MultisigIndex;
        env.storage().persistent().set(&key, &ids);
        env.storage()
            .persistent()
            .extend_ttl(&key, MULTISIG_TTL_LEDGERS, MULTISIG_TTL_LEDGERS);
    }
}

/// Remove a multisig payment ID from the global multisig index.
pub fn remove_multisig_id(env: &Env, payment_id: &String) {
    let ids = get_all_multisig_ids(env);
    if ids.contains(payment_id) {
        let mut kept = Vec::new(env);
        for id in ids.iter() {
            if &id != payment_id {
                kept.push_back(id);
            }
        }
        let key = DataKey::MultisigIndex;
        env.storage().persistent().set(&key, &kept);
        env.storage()
            .persistent()
            .extend_ttl(&key, MULTISIG_TTL_LEDGERS, MULTISIG_TTL_LEDGERS);
    }
}

/// Iterate over all stored multisig payments, invoking `f` for each record
/// that still exists in storage.  Stops early if `f` returns `false`.
pub fn iter_multisig_payments<F>(env: &Env, mut f: F)
where
    F: FnMut(&String, &MultisigPayment) -> bool,
{
    let ids = get_all_multisig_ids(env);
    for id in ids.iter() {
        if let Some(ms) = get_multisig(env, &id) {
            if !f(&id, &ms) {
                break;
            }
        }
    }
}

/// Result of a cursor-based pending-multisig query.
pub struct PendingMultisigPage {
    /// Matching payments for this page (up to `limit`).
    pub items: Vec<MultisigPayment>,
    /// Cursor to pass to the next call, or `None` when no more pages remain.
    pub next_cursor: Option<u32>,
    /// Total number of payments matching the filter across all pages.
    pub total_matching: u32,
}

/// Return a page of multisig payments awaiting `signer`'s approval.
///
/// A payment matches when `signer` is in its `signers` list and is not yet in
/// its `collected` list.  Payments that are executed, cancelled, or expired
/// (per `get_multisig_expiry_duration`) are skipped.
///
/// `cursor` is the index into the multisig ID index at which to resume;
/// `limit` caps the number of returned items (0 is treated as 1).
pub fn get_pending_multisig_payments_page(
    env: &Env,
    signer: &Address,
    cursor: u32,
    limit: u32,
) -> PendingMultisigPage {
    let limit = if limit == 0 { 1 } else { limit };
    let ids = get_all_multisig_ids(env);
    let expiry_duration = get_multisig_expiry_duration(env);
    let now = env.ledger().timestamp();

    let mut items = Vec::new(env);
    let mut total_matching: u32 = 0;
    let mut next_cursor: Option<u32> = None;

    let len = ids.len();
    let mut i = cursor;
    while i < len {
        let id = ids.get(i).unwrap();
        i += 1;

        if let Some(ms) = get_multisig(env, &id) {
            let is_terminal = ms.executed || ms.cancelled;
            let is_expired = expiry_duration > 0
                && ms.created_at > 0
                && now > ms.created_at.saturating_add(expiry_duration);
            if is_terminal || is_expired {
                continue;
            }
            if !ms.signers.contains(signer) || ms.collected.contains(signer) {
                continue;
            }
            total_matching = total_matching.saturating_add(1);
            if items.len() < limit {
                items.push_back(ms);
            } else if next_cursor.is_none() {
                next_cursor = Some(i);
            }
        }
    }

    PendingMultisigPage {
        items,
        next_cursor,
        total_matching,
    }
}

// ── Payment Request ───────────────────────────────────────────────────────────

pub fn get_payment_request(env: &Env, request_id: &String) -> Option<PaymentRequest> {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get(&DataKey::PaymentRequest(request_id.clone()))
}

pub fn set_payment_request(env: &Env, pr: &PaymentRequest) {
    let key = DataKey::PaymentRequest(pr.request_id.clone());
    env.storage().temporary().set(&key, pr);
    // Extend TTL so an outstanding request remains claimable for a full
    // payment window rather than archiving prematurely.
    env.storage()
        .temporary()
        .extend_ttl(&key, PAYMENT_TTL_LEDGERS, PAYMENT_TTL_LEDGERS);

    let mut ids = get_payment_request_ids(env);
    if !ids.contains(&pr.request_id) {
        ids.push_back(pr.request_id.clone());
        let index_key = DataKey::PaymentRequestIndex;
        env.storage().temporary().set(&index_key, &ids);
        env.storage()
            .temporary()
            .extend_ttl(&index_key, PAYMENT_TTL_LEDGERS, PAYMENT_TTL_LEDGERS);
    }
}

pub fn remove_payment_request(env: &Env, request_id: &String) {
    env.storage()
        .temporary()
        .remove(&DataKey::PaymentRequest(request_id.clone()));

    let ids = get_payment_request_ids(env);
    if ids.contains(request_id) {
        let mut kept = Vec::new(env);
        for id in ids.iter() {
            if &id != request_id {
                kept.push_back(id);
            }
        }
        let index_key = DataKey::PaymentRequestIndex;
        env.storage().temporary().set(&index_key, &kept);
        env.storage()
            .temporary()
            .extend_ttl(&index_key, PAYMENT_TTL_LEDGERS, PAYMENT_TTL_LEDGERS);
    }
}

/// Return the IDs of all outstanding (unpaid) payment requests.
pub fn get_payment_request_ids(env: &Env) -> Vec<String> {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get(&DataKey::PaymentRequestIndex)
        .unwrap_or_else(|| Vec::new(env))
}

// ── Nonce (replay protection) ─────────────────────────────────────────────────

/// Return the current (next expected) nonce for `payer`. Starts at 0.
pub fn get_nonce(env: &Env, payer: &Address) -> u64 {
    let key = DataKey::Nonce(payer.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(0u64)
}

/// Increment the stored nonce for `payer` by 1.
///
/// Must be called *before* any external token transfers to follow the
/// checks-effects-interactions pattern and prevent reentrancy-style replay.
pub fn increment_nonce(env: &Env, payer: &Address) {
    let current = get_nonce(env, payer);
    let key = DataKey::Nonce(payer.clone());
    env.storage()
        .persistent()
        .set(&key, &current.saturating_add(1));
    // Extend TTL alongside payment records so the nonce stays live as long
    // as the account is making payments (2-year window, same as payments).
    env.storage()
        .persistent()
        .extend_ttl(&key, NONCE_TTL_LEDGERS, NONCE_TTL_LEDGERS);
}

// ── Merchant Nonce (replay protection per merchant) ───────────────────────────

/// Return the current nonce for `merchant`. Starts at 0.
///
/// Callers should pass `nonce = get_merchant_nonce(...) + 1` when constructing
/// a payment so that the contract can verify the signature includes a fresh,
/// never-reused value.
pub fn get_merchant_nonce(env: &Env, merchant: &Address) -> u64 {
    let key = DataKey::MerchantNonce(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(0u64)
}

/// Increment the stored nonce for `merchant` by 1.
///
/// Must be called after successful signature verification but before any
/// external token transfers (checks-effects-interactions pattern).
pub fn increment_merchant_nonce(env: &Env, merchant: &Address) {
    let current = get_merchant_nonce(env, merchant);
    let key = DataKey::MerchantNonce(merchant.clone());
    env.storage()
        .persistent()
        .set(&key, &current.saturating_add(1));
    env.storage()
        .persistent()
        .extend_ttl(&key, NONCE_TTL_LEDGERS, NONCE_TTL_LEDGERS);
}

// ── Payment Request Rate Limiting ─────────────────────────────────────────────

/// Default maximum number of active (non-expired) payment requests per merchant.
pub const DEFAULT_MAX_ACTIVE_PAYMENT_REQUESTS: u32 = 100;

/// Returns the admin-configured cap on active payment requests per merchant.
pub fn get_max_active_payment_requests(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::MaxActivePaymentRequests)
        .unwrap_or(DEFAULT_MAX_ACTIVE_PAYMENT_REQUESTS)
}

/// Sets the admin-configured cap on active payment requests per merchant.
pub fn set_max_active_payment_requests(env: &Env, limit: u32) {
    env.storage()
        .instance()
        .set(&DataKey::MaxActivePaymentRequests, &limit);
}

/// Returns how many active (non-expired) payment requests the merchant currently holds.
pub fn get_merchant_active_request_count(env: &Env, merchant: &Address) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::MerchantActiveRequests(merchant.clone()))
        .unwrap_or(0u32)
}

/// Increments the active request counter for the given merchant.
pub fn increment_merchant_active_requests(env: &Env, merchant: &Address) {
    let count = get_merchant_active_request_count(env, merchant);
    env.storage()
        .instance()
        .set(&DataKey::MerchantActiveRequests(merchant.clone()), &(count + 1));
}

/// Decrements the active request counter for the given merchant (clamped at 0).
pub fn decrement_merchant_active_requests(env: &Env, merchant: &Address) {
    let count = get_merchant_active_request_count(env, merchant);
    env.storage()
        .instance()
        .set(
            &DataKey::MerchantActiveRequests(merchant.clone()),
            &count.saturating_sub(1),
        );
}

// ── Allowed Tokens ────────────────────────────────────────────────────────────

/// Maximum number of allowed-token addresses returned by a single
/// `get_allowed_tokens` page. Larger `limit` values are clamped to this cap.
pub const MAX_ALLOWED_TOKENS_PAGE_LIMIT: u32 = 100;

pub fn is_token_allowed(env: &Env, token: &Address) -> bool {
    env.storage().instance().has(&DataKey::AT(token.clone()))
}

pub fn set_token_allowed(env: &Env, token: &Address, allowed: bool) {
    if allowed {
        env.storage()
            .instance()
            .set(&DataKey::AT(token.clone()), &());
    } else {
        env.storage().instance().remove(&DataKey::AT(token.clone()));
    }
}

/// Return the full list of allowed token addresses in insertion order.
///
/// The allowlist is maintained as a `Vec<Address>` under `DataKey::ATL` so it
/// can be paginated without scanning raw storage.  Entries written by older
/// deployments via `set_token_allowed` (which only set the per-token `AT` key)
/// are not represented here; `set_token_allowed` keeps both in sync.
pub fn get_allowed_token_list(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::ATL)
        .unwrap_or_else(|| Vec::new(env))
}

/// Persist the allowlist index.  Callers are responsible for authorization.
pub fn set_allowed_token_list(env: &Env, list: &Vec<Address>) {
    env.storage().instance().set(&DataKey::ATL, list);
}

/// Return a page of allowed token addresses.
///
/// `page` is zero-based and `limit` is the maximum number of addresses to
/// return; `limit` is clamped to [`MAX_ALLOWED_TOKENS_PAGE_LIMIT`].  A `limit`
/// of 0, or a `page` beyond the end of the list, yields an empty vector.
///
/// No authorization is required — the allowlist is public information.
pub fn get_allowed_tokens(env: &Env, page: u32, limit: u32) -> Vec<Address> {
    let mut result = Vec::new(env);
    let effective_limit = if limit > MAX_ALLOWED_TOKENS_PAGE_LIMIT {
        MAX_ALLOWED_TOKENS_PAGE_LIMIT
    } else {
        limit
    };
    if effective_limit == 0 {
        return result;
    }

    let list = get_allowed_token_list(env);
    let total = list.len();
    let start = match page.checked_mul(effective_limit) {
        Some(v) => v,
        None => return result,
    };
    if start >= total {
        return result;
    }

    let end = start.saturating_add(effective_limit).min(total);
    let mut i = start;
    while i < end {
        if let Some(token) = list.get(i) {
            result.push_back(token);
        }
        i += 1;
    }
    result
}

// ── Multisig Expiry ───────────────────────────────────────────────────────────

pub const DEFAULT_MULTISIG_EXPIRY: u64 = 7 * 24 * 3600; // 7 days

pub fn get_multisig_expiry_duration(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::MED)
        .unwrap_or(DEFAULT_MULTISIG_EXPIRY)
}

pub fn set_multisig_expiry_duration(env: &Env, duration: u64) {
    env.storage().instance().set(&DataKey::MED, &duration);
}

// ── Multisig Signers Limit (issue #1269) ──────────────────────────────────────

/// Default maximum number of signers allowed per multisig payment.
pub const DEFAULT_MAX_MULTISIG_SIGNERS: u32 = 10;

/// Returns the currently configured maximum signers limit.
pub fn get_max_multisig_signers(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::MSL)
        .unwrap_or(DEFAULT_MAX_MULTISIG_SIGNERS)
}

/// Persists a new maximum signers limit.
pub fn set_max_multisig_signers(env: &Env, limit: u32) {
    env.storage().instance().set(&DataKey::MSL, &limit);
}

// -- Subscriptions -------------------------------------------------------------

pub fn get_subscription_plan(env: &Env, plan_id: &String) -> Option<SubscriptionPlan> {
    let key = DataKey::SP(plan_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

pub fn set_subscription_plan(env: &Env, plan: &SubscriptionPlan) {
    let key = DataKey::SP(plan.plan_id.clone());
    env.storage().persistent().set(&key, plan);
    env.storage()
        .persistent()
        .extend_ttl(&key, SUBSCRIPTION_TTL_LEDGERS, SUBSCRIPTION_TTL_LEDGERS);
    // Keep the legacy `SubscriptionPlan` alias key alive in lockstep so older
    // readers never observe an archived entry.
    let legacy_key = DataKey::SubscriptionPlan(plan.plan_id.clone());
    if env.storage().persistent().has(&legacy_key) {
        env.storage().persistent().extend_ttl(
            &legacy_key,
            SUBSCRIPTION_TTL_LEDGERS,
            SUBSCRIPTION_TTL_LEDGERS,
        );
    }
}

pub fn get_subscription(env: &Env, subscription_id: &String) -> Option<Subscription> {
    let key = DataKey::Sub(subscription_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

pub fn set_subscription(env: &Env, sub: &Subscription) {
    let key = DataKey::Sub(sub.subscription_id.clone());
    env.storage().persistent().set(&key, sub);
    // Extend TTL on every write so an actively charged subscription never
    // silently expires between billing cycles.
    env.storage()
        .persistent()
        .extend_ttl(&key, SUBSCRIPTION_TTL_LEDGERS, SUBSCRIPTION_TTL_LEDGERS);
    // Keep the legacy `Subscription` alias key alive in lockstep.
    let legacy_key = DataKey::Subscription(sub.subscription_id.clone());
    if env.storage().persistent().has(&legacy_key) {
        env.storage().persistent().extend_ttl(
            &legacy_key,
            SUBSCRIPTION_TTL_LEDGERS,
            SUBSCRIPTION_TTL_LEDGERS,
        );
    }
}

/// Atomically update the mutable billing fields of an existing subscription.
///
/// Persists `next_due_at` and `status` together in a single write so a charge
/// can never leave the record half-updated (e.g. advanced due date but stale
/// status). Returns the updated subscription, or `None` if it does not exist.
pub fn update_subscription_billing(
    env: &Env,
    subscription_id: &String,
    next_due_at: u64,
    status: crate::types::SubscriptionStatus,
) -> Option<Subscription> {
    let mut sub = get_subscription(env, subscription_id)?;
    sub.next_due_at = next_due_at;
    sub.status = status;
    set_subscription(env, &sub);
    Some(sub)
}

/// Total amount still chargeable across `subscriber`'s active subscriptions in
/// `token`; the token allowance granted to the contract must cover this sum.
pub fn get_subscription_reserve(env: &Env, subscriber: &Address, token: &Address) -> i128 {
    let key = DataKey::SR(subscriber.clone(), token.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value.unwrap_or(0)
}

pub fn set_subscription_reserve(env: &Env, subscriber: &Address, token: &Address, amount: i128) {
    let key = DataKey::SR(subscriber.clone(), token.clone());
    let legacy_key = DataKey::SubscriptionReserve(subscriber.clone(), token.clone());
    if amount <= 0 {
        env.storage().persistent().remove(&key);
        env.storage().persistent().remove(&legacy_key);
    } else {
        env.storage().persistent().set(&key, &amount);
        env.storage().persistent().extend_ttl(
            &key,
            SUBSCRIPTION_TTL_LEDGERS,
            SUBSCRIPTION_TTL_LEDGERS,
        );
        // Keep the legacy `SubscriptionReserve` alias key alive in lockstep.
        if env.storage().persistent().has(&legacy_key) {
            env.storage().persistent().extend_ttl(
                &legacy_key,
                SUBSCRIPTION_TTL_LEDGERS,
                SUBSCRIPTION_TTL_LEDGERS,
            );
        }
    }
}

// ── Escrow ────────────────────────────────────────────────────────────────────

/// Look up a time-locked escrow record by its `order_id` (escrow ID).
///
/// Reads from persistent storage and extends the entry's TTL on a successful
/// read, mirroring [`get_escrow_hold`]. Returns `None` if no escrow exists for
/// the given ID.
pub fn get_escrow(env: &Env, order_id: &String) -> Option<EscrowRecord> {
    let key = DataKey::Escrow(order_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, ESCROW_TTL_LEDGERS, ESCROW_TTL_LEDGERS);
    }
    value
}

pub fn set_escrow(env: &Env, escrow: &EscrowRecord) {
    let key = DataKey::Escrow(escrow.order_id.clone());
    env.storage().persistent().set(&key, escrow);
    env.storage()
        .persistent()
        .extend_ttl(&key, ESCROW_TTL_LEDGERS, ESCROW_TTL_LEDGERS);
}

/// Extend the TTL of an existing escrow record without rewriting it.
/// Used by escrow lifecycle transitions (release/refund) to keep the record
/// alive for a full window from the most recent state change.
pub fn extend_escrow_ttl(env: &Env, order_id: &String) {
    let key = DataKey::Escrow(order_id.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, ESCROW_TTL_LEDGERS, ESCROW_TTL_LEDGERS);
    }
}

// ── Rate limiting ─────────────────────────────────────────────────────────────

/// Default max payments per merchant per rate-limit window (300 ledgers).
pub const DEFAULT_RATE_LIMIT_PER_WINDOW: u32 = 100;
/// Window size in ledgers (300 ledgers ≈ 25 minutes at 5 s/ledger).
pub const RATE_LIMIT_WINDOW_LEDGERS: u32 = 300;

pub fn set_payment_rate_limit(env: &Env, limit: u32) {
    env.storage()
        .instance()
        .set(&DataKey::RateLimitPerWindow, &limit);
}

pub fn set_payment_rate_window(env: &Env, window_secs: u64) {
    env.storage().instance().set(&DataKey::RW, &window_secs);
}

pub fn get_rate_limit_per_window(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::RateLimitPerWindow)
        .unwrap_or(DEFAULT_RATE_LIMIT_PER_WINDOW)
}

pub fn set_rate_limit_per_window(env: &Env, limit: u32) {
    env.storage()
        .instance()
        .set(&DataKey::RateLimitPerWindow, &limit);
}

/// Returns the ledger number of the start of the current window.
pub fn current_window_start(env: &Env) -> u32 {
    let seq = env.ledger().sequence();
    (seq / RATE_LIMIT_WINDOW_LEDGERS) * RATE_LIMIT_WINDOW_LEDGERS
}

pub fn get_rate_limit_counter(env: &Env, merchant: &Address, window_start: u32) -> u32 {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get(&DataKey::RateLimitCounter(merchant.clone(), window_start))
        .unwrap_or(0u32)
}

pub fn increment_rate_limit_counter(env: &Env, merchant: &Address, window_start: u32) {
    let count = get_rate_limit_counter(env, merchant, window_start) + 1;
    let key = DataKey::RateLimitCounter(merchant.clone(), window_start);
    env.storage().temporary().set(&key, &count);
    // Extend TTL so the counter outlives its window by a safe margin.
    env.storage()
        .temporary()
        .extend_ttl(&key, RATE_LIMIT_TTL_LEDGERS, RATE_LIMIT_TTL_LEDGERS);
}

// ── Contract version ──────────────────────────────────────────────────────────

/// Retrieve the on-chain stored contract version string, if set.
pub fn get_stored_version(env: &Env) -> Option<String> {
    env.storage().instance().get(&DataKey::SV)
}

/// Persist the contract version string on-chain.
pub fn set_stored_version(env: &Env, version: &String) {
    env.storage().instance().set(&DataKey::SV, version);
}

// ── Emergency pause timelock ──────────────────────────────────────────────────

/// Retrieve the pause reason string, if set.
pub fn get_pause_reason(env: &Env) -> Option<String> {
    env.storage().instance().get(&DataKey::PR)
}

/// Persist the pause reason string on-chain.
pub fn set_pause_reason(env: &Env, reason: &String) {
    env.storage().instance().set(&DataKey::PR, reason);
}

/// Clear the pause reason from storage.
pub fn clear_pause_reason(env: &Env) {
    env.storage().instance().remove(&DataKey::PR);
}

/// Retrieve the timestamp (seconds) when the unpause timelock expires, if set.
pub fn get_unpause_lock_until(env: &Env) -> Option<u64> {
    env.storage().instance().get(&DataKey::ULU)
}

/// Persist the unpause timelock expiry timestamp.
pub fn set_unpause_lock_until(env: &Env, timestamp: u64) {
    env.storage().instance().set(&DataKey::ULU, &timestamp);
}

/// Clear the unpause timelock from storage.
pub fn clear_unpause_lock_until(env: &Env) {
    env.storage().instance().remove(&DataKey::ULU);
}

/// Retrieve the list of authorized pause guardians.
pub fn get_pause_guardians(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::PG)
        .unwrap_or(Vec::new(env))
}

/// Persist the list of authorized pause guardians.
pub fn set_pause_guardians(env: &Env, guardians: &Vec<Address>) {
    env.storage().instance().set(&DataKey::PG, guardians);
}

/// Retrieve the list of guardians who have approved the current early unpause.
pub fn get_early_unpause_approvals(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::EPA)
        .unwrap_or(Vec::new(env))
}

/// Persist the list of guardians who have approved the current early unpause.
pub fn set_early_unpause_approvals(env: &Env, approvals: &Vec<Address>) {
    env.storage().instance().set(&DataKey::EPA, approvals);
}

/// Clear the early unpause approval list from storage.
pub fn clear_early_unpause_approvals(env: &Env) {
    env.storage().instance().remove(&DataKey::EPA);
}

// ── Storage key migration (v1 → v2) ──────────────────────────────────────────
//
// In v1 the `DataKey` variants used verbose names serialised as long XDR
// symbols (e.g. `MerchantPayments`, `LargePaymentThreshold`).  In v2 each
// key was shortened to a 2–4-character code (e.g. `MP`, `LPT`) to reduce
// per-ledger-entry overhead.
//
// `migrate_storage_keys` is called once during a contract upgrade.  For each
// **instance-storage** key that may have been written by v1 code it reads the
// value under the old name and, if present, writes it under the new name and
// removes the old entry.  Persistent and temporary keys (Payment, Merchant,
// Refund, …) are keyed by dynamic arguments so they are unaffected — the
// migration only covers the configuration/singleton instance keys.

/// One-time migration that remaps verbose v1 instance-storage keys to the
/// compact v2 short codes introduced in storage key optimisation #566.
///
/// Safe to call multiple times: if the old key no longer exists (already
/// migrated) the function is a no-op for that entry.
///
/// # Old → New mapping (instance storage only)
///
/// | Old variant           | New short code |
/// |-----------------------|----------------|
/// | `CleanupPeriod`       | `CP`           |
/// | `PlatformFeeBps`      | `PFB`          |
/// | `FeeRecipient`        | `FR`           |
/// | `RefundWindow`        | `RW`           |
/// | `LargePaymentThreshold` | `LPT`        |
/// | `MinRefundAmount`     | `MRA`          |
/// | `MultisigExpiryDuration` | `MED`       |
/// | `StoredVersion`       | `SV`           |
/// | `MerchantList`        | `ML`           |
pub fn migrate_storage_keys(env: &Env) {
    // Helper: migrate a single instance key from an old #[contracttype] symbol
    // to the new short code.  We can't use the enum variants for the old names
    // because they no longer exist in the v2 enum.  Instead we construct the
    // raw symbol keys inline using soroban_sdk::Symbol.

    use soroban_sdk::Symbol;

    macro_rules! migrate_instance {
        ($old_sym:expr, $new_key:expr, $ty:ty) => {{
            let old_key = Symbol::new(env, $old_sym);
            let store = env.storage().instance();
            if let Some(val) = store.get::<_, $ty>(&old_key) {
                store.set(&$new_key, &val);
                store.remove(&old_key);
            }
        }};
    }

    migrate_instance!("CleanupPeriod", DataKey::CP, u64);
    migrate_instance!("PlatformFeeBps", DataKey::PFB, u32);
    migrate_instance!("RefundWindow", DataKey::RW, u64);
    migrate_instance!("LargePaymentThreshold", DataKey::LPT, i128);
    migrate_instance!("MinRefundAmount", DataKey::MRA, i128);
    migrate_instance!("MultisigExpiryDuration", DataKey::MED, u64);
    migrate_instance!("StoredVersion", DataKey::SV, soroban_sdk::String);
    // MerchantList migration — value type is Vec<Address>
    {
        let old_key = Symbol::new(env, "MerchantList");
        let store = env.storage().instance();
        if let Some(val) = store.get::<_, Vec<Address>>(&old_key) {
            store.set(&DataKey::ML, &val);
            store.remove(&old_key);
        }
    }
    // FeeRecipient migration — value type is Address
    {
        let old_key = Symbol::new(env, "FeeRecipient");
        let store = env.storage().instance();
        if let Some(val) = store.get::<_, Address>(&old_key) {
            store.set(&DataKey::FR, &val);
            store.remove(&old_key);
        }
    }
}

// ── GDPR Data Deletion Requests ───────────────────────────────────────────────

/// Returns the Unix timestamp (seconds) at which the merchant submitted their
/// data-deletion request, or `None` if no pending request exists.
pub fn get_deletion_request(env: &Env, merchant: &Address) -> Option<u64> {
    let key = DataKey::DeletionRequest(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

/// Records a pending data-deletion request for the given merchant address.
pub fn set_deletion_request(env: &Env, merchant: &Address, requested_at: u64) {
    let key = DataKey::DeletionRequest(merchant.clone());
    env.storage().persistent().set(&key, &requested_at);
    // Keep for up to 1 year so the admin can process it well within the 30-day window.
    env.storage()
        .persistent()
        .extend_ttl(&key, DELETION_REQUEST_TTL_LEDGERS, DELETION_REQUEST_TTL_LEDGERS);
}

/// Removes the pending data-deletion request once it has been processed.
pub fn remove_deletion_request(env: &Env, merchant: &Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::DeletionRequest(merchant.clone()));
}

// ── Referral fee ──────────────────────────────────────────────────────────────

/// Global referral reward in basis points (e.g. 50 = 0.5 % fee reduction).
/// Returns 0 if not configured by admin.
pub fn get_referral_fee_bps(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::ReferralFeeBps)
        .unwrap_or(0u32)
}

/// Persist the global referral fee reward (basis points). Admin only — caller
/// is responsible for authorization before invoking this function.
pub fn set_referral_fee_bps(env: &Env, fee_bps: u32) {
    env.storage()
        .instance()
        .set(&DataKey::ReferralFeeBps, &fee_bps);
}

// ── Auth failure rate limiting (Issue #628) ───────────────────────────────────
//
// To prevent brute-force probing of admin-restricted functions, a per-address
// failure counter is maintained. After AUTH_MAX_FAILURES consecutive failures
// within AUTH_FAILURE_WINDOW_LEDGERS, the address is temporarily locked out for
// AUTH_LOCKOUT_LEDGERS.
//
// Ledger-time approximations (5 s/ledger):
//   100 ledgers  ≈  8.3 minutes  (failure counting window)
//   1000 ledgers ≈ 83 minutes    (lockout duration)

/// Maximum auth failures within AUTH_FAILURE_WINDOW_LEDGERS before lockout.
pub const AUTH_MAX_FAILURES: u32 = 10;
/// Sliding-window width in ledgers for failure counting.
pub const AUTH_FAILURE_WINDOW_LEDGERS: u32 = 100;
/// Lockout duration in ledgers once the threshold is exceeded.
pub const AUTH_LOCKOUT_LEDGERS: u32 = 1_000;

/// (failure_count, window_start_ledger) stored per address.
#[derive(Clone, Copy)]
pub struct AuthFailRecord {
    pub failure_count: u32,
    pub window_start: u32,
}

/// Returns the current auth failure record for `address`, or a zeroed record.
pub fn get_auth_fail_count(env: &Env, address: &Address) -> (u32, u32) {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get::<_, (u32, u32)>(&DataKey::AuthFailCount(address.clone()))
        .unwrap_or((0u32, 0u32))
}

/// Persists the auth failure record `(count, window_start)` for `address`.
fn set_auth_fail_count(env: &Env, address: &Address, count: u32, window_start: u32) {
    let key = DataKey::AuthFailCount(address.clone());
    env.storage().temporary().set(&key, &(count, window_start));
    env.storage()
        .temporary()
        .extend_ttl(&key, AUTH_TTL_LEDGERS, AUTH_TTL_LEDGERS);
}

/// Clears the auth failure counter for `address` (called on successful auth or after reset).
pub fn clear_auth_fail_count(env: &Env, address: &Address) {
    env.storage()
        .temporary()
        .remove(&DataKey::AuthFailCount(address.clone()));
}

/// Returns the lockout-expiry ledger for `address`, or `0` if not locked out.
pub fn get_auth_lockout_until(env: &Env, address: &Address) -> u32 {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get::<_, u32>(&DataKey::AuthLockoutUntil(address.clone()))
        .unwrap_or(0u32)
}

/// Sets the lockout-expiry ledger for `address` to
/// `current_ledger + AUTH_LOCKOUT_LEDGERS`.
fn set_auth_lockout(env: &Env, address: &Address) {
    let until = env.ledger().sequence() + AUTH_LOCKOUT_LEDGERS;
    let key = DataKey::AuthLockoutUntil(address.clone());
    env.storage().temporary().set(&key, &until);
    env.storage()
        .temporary()
        .extend_ttl(&key, AUTH_TTL_LEDGERS, AUTH_TTL_LEDGERS);
}

/// Clears the lockout for `address` (used by `reset_auth_lockout`).
pub fn clear_auth_lockout(env: &Env, address: &Address) {
    env.storage()
        .temporary()
        .remove(&DataKey::AuthLockoutUntil(address.clone()));
    clear_auth_fail_count(env, address);
}

/// Returns `true` if `address` is currently locked out.
pub fn is_auth_locked_out(env: &Env, address: &Address) -> bool {
    let until = get_auth_lockout_until(env, address);
    until > 0 && env.ledger().sequence() < until
}

/// Records one auth failure for `address`. Increments the counter within the
/// current window and returns `true` if this failure triggers a lockout (i.e.
/// the count just hit AUTH_MAX_FAILURES).
///
/// Window resets if the most recent failure is outside AUTH_FAILURE_WINDOW_LEDGERS.
pub fn record_auth_failure(env: &Env, address: &Address) -> bool {
    let seq = env.ledger().sequence();
    let (count, window_start) = get_auth_fail_count(env, address);

    let (new_count, new_window) =
        if window_start == 0 || seq >= window_start + AUTH_FAILURE_WINDOW_LEDGERS {
            // First failure or window expired — start a fresh window.
            (1u32, seq)
        } else {
            // Still within the current window.
            (count + 1, window_start)
        };

    set_auth_fail_count(env, address, new_count, new_window);

    if new_count >= AUTH_MAX_FAILURES {
        set_auth_lockout(env, address);
        true
    } else {
        false
    }
}

// ── Allowed Issuers ───────────────────────────────────────────────────────────

/// Returns true if the issuer has been registered as an approved token issuer.
pub fn is_issuer_allowed(env: &Env, issuer: &Address) -> bool {
    env.storage()
        .instance()
        .has(&DataKey::AllowedIssuer(issuer.clone()))
}

/// Register or deregister an issuer address.
pub fn set_issuer_allowed(env: &Env, issuer: &Address, allowed: bool) {
    if allowed {
        env.storage()
            .instance()
            .set(&DataKey::AllowedIssuer(issuer.clone()), &());
    } else {
        env.storage()
            .instance()
            .remove(&DataKey::AllowedIssuer(issuer.clone()));
    }
}

// ── Storage version / upgrade compatibility ───────────────────────────────────

/// Return the schema version written into storage, or 0 if it has never been
/// written (i.e. the contract was deployed before versioning was introduced).
pub fn get_storage_version(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::StorageVersion)
        .unwrap_or(0)
}

/// Persist the supplied schema version.
pub fn set_storage_version(env: &Env, version: u32) {
    env.storage()
        .instance()
        .set(&DataKey::StorageVersion, &version);
}

// ── Merchant registration commitments (commit-reveal, issue #614) ─────────────

pub fn get_merchant_commitment(env: &Env, address: &Address) -> Option<MerchantCommitment> {
    // Temporary storage key — TTL is intentionally not extended on read.
    env.storage()
        .temporary()
        .get(&DataKey::MerchantCommitment(address.clone()))
}

pub fn set_merchant_commitment(env: &Env, commitment: &MerchantCommitment) {
    env.storage().temporary().set(
        &DataKey::MerchantCommitment(commitment.merchant_address.clone()),
        commitment,
    );
    env.storage().temporary().extend_ttl(
        &DataKey::MerchantCommitment(commitment.merchant_address.clone()),
        COMMITMENT_TTL_LEDGERS,
        COMMITMENT_TTL_LEDGERS,
    );
}

pub fn remove_merchant_commitment(env: &Env, address: &Address) {
    env.storage()
        .temporary()
        .remove(&DataKey::MerchantCommitment(address.clone()));
}

// ── Conditional Escrow Hold (Issue #1111) ─────────────────────────────────────

pub fn get_escrow_hold(env: &Env, escrow_id: &String) -> Option<EscrowHold> {
    let key = DataKey::EscrowHold(escrow_id.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

pub fn set_escrow_hold(env: &Env, hold: &EscrowHold) {
    let key = DataKey::EscrowHold(hold.escrow_id.clone());
    env.storage().persistent().set(&key, hold);
    env.storage()
        .persistent()
        .extend_ttl(&key, ESCROW_HOLD_TTL_LEDGERS, ESCROW_HOLD_TTL_LEDGERS);
}

/// Extend the TTL of an existing escrow hold without rewriting it.
pub fn extend_escrow_hold_ttl(env: &Env, escrow_id: &String) {
    let key = DataKey::EscrowHold(escrow_id.clone());
    if env.storage().persistent().has(&key) {
        env.storage()
            .persistent()
            .extend_ttl(&key, ESCROW_HOLD_TTL_LEDGERS, ESCROW_HOLD_TTL_LEDGERS);
    }
}

// ── Admin Audit Log (Issue #1115) ─────────────────────────────────────────────
//
// The audit log is append-only: entries are written at indices 0, 1, 2, …
// and are never modified after writing.  The total entry count is stored
// separately.  When the log exceeds the configurable maximum the oldest
// entries (lowest indices) are evicted first.

/// Default maximum number of admin audit log entries retained in persistent
/// storage.  Oldest-first eviction kicks in beyond this cap.
pub const DEFAULT_ADMIN_AUDIT_MAX_ENTRIES: u32 = 10_000;

/// Return the total number of audit log entries ever written.
pub fn get_admin_audit_count(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::AdminAuditCount)
        .unwrap_or(0u32)
}

fn set_admin_audit_count(env: &Env, count: u32) {
    env.storage()
        .instance()
        .set(&DataKey::AdminAuditCount, &count);
}

/// Configured maximum audit log entries before eviction. Admin-configurable.
pub fn get_admin_audit_max_entries(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::AdminAuditMaxEntries)
        .unwrap_or(DEFAULT_ADMIN_AUDIT_MAX_ENTRIES)
}

/// Set the maximum number of audit log entries to retain.  Admin-only; caller
/// is responsible for authorization.
pub fn set_admin_audit_max_entries(env: &Env, max: u32) {
    env.storage()
        .instance()
        .set(&DataKey::AdminAuditMaxEntries, &max);
}

/// Read a single audit log entry by its 0-based index.
pub fn get_admin_audit_entry(env: &Env, index: u32) -> Option<AdminAuditEntry> {
    let key = DataKey::AdminAuditEntry(index);
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGERS_TO_LIVE, LEDGERS_TO_LIVE);
    }
    value
}

/// Append a new entry to the audit log (append-only, never mutated after write).
///
/// When the total entry count exceeds the configured maximum, the oldest entry
/// (lowest index) is removed before the new one is written.
pub fn append_admin_audit_entry(env: &Env, entry: &AdminAuditEntry) {
    let max = get_admin_audit_max_entries(env);
    let count = get_admin_audit_count(env);

    // Evict the oldest entry when at capacity.
    if count >= max {
        let oldest_index = count.saturating_sub(max);
        env.storage()
            .persistent()
            .remove(&DataKey::AdminAuditEntry(oldest_index));
    }

    let key = DataKey::AdminAuditEntry(entry.index);
    env.storage().persistent().set(&key, entry);
    env.storage()
        .persistent()
        .extend_ttl(&key, ADMIN_AUDIT_TTL_LEDGERS, ADMIN_AUDIT_TTL_LEDGERS);

    set_admin_audit_count(env, count + 1);
}

/// Record an arbiter selection or removal in the admin audit log (Issue #1575).
///
/// `action` should be a short, stable identifier such as `"assign_arbiter"` or
/// `"remove_arbiter"`; `details` carries the dispute id and arbiter address so
/// the change can be reconstructed from the audit trail alone.
pub fn log_arbiter_audit(
    env: &Env,
    admin: &Address,
    action: &String,
    details: &String,
) {
    let index = get_admin_audit_count(env);
    let entry = AdminAuditEntry {
        index,
        admin: admin.clone(),
        action: action.clone(),
        details: details.clone(),
        ledger_sequence: env.ledger().sequence(),
    };
    append_admin_audit_entry(env, &entry);
}

// ── Signature expiry window (Issue #1350) ─────────────────────────────────────

/// Default signature expiry window: 5 minutes in seconds.
pub const DEFAULT_SIGNATURE_EXPIRY_WINDOW_SECS: u64 = 5 * 60;

/// Return the configured signature expiry window in seconds.
/// Defaults to [`DEFAULT_SIGNATURE_EXPIRY_WINDOW_SECS`] (300 s = 5 minutes).
pub fn get_signature_expiry_window(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::SEW)
        .unwrap_or(DEFAULT_SIGNATURE_EXPIRY_WINDOW_SECS)
}

/// Persist the signature expiry window in seconds.
/// Admin only — caller is responsible for authorization before invoking.
pub fn set_signature_expiry_window(env: &Env, window_secs: u64) {
    env.storage().instance().set(&DataKey::SEW, &window_secs);
}

/// Return audit log entries whose index falls within `[from_index, to_index]`,
/// up to `limit` results.  Entries that have been evicted return `None` and are
/// skipped.
pub fn query_admin_audit_log(
    env: &Env,
    from_ledger: u32,
    to_ledger: u32,
    limit: u32,
) -> soroban_sdk::Vec<AdminAuditEntry> {
    let count = get_admin_audit_count(env);
    let mut results = soroban_sdk::Vec::new(env);
    let mut collected: u32 = 0;

    // Iterate from newest to oldest (highest index first) for efficient range queries.
    let mut i = count;
    while i > 0 && collected < limit {
        i -= 1;
        if let Some(entry) = get_admin_audit_entry(env, i) {
            if entry.ledger_sequence >= from_ledger && entry.ledger_sequence <= to_ledger {
                results.push_back(entry);
                collected += 1;
            }
            // Stop early if we've gone past the from_ledger range.
            if entry.ledger_sequence < from_ledger {
                break;
            }
        }
    }

    results
}

// ── Emergency withdrawal (Issue #1511) ───────────────────────────────────────

/// Default emergency lock period: 90 days in seconds.
pub const DEFAULT_EMERGENCY_LOCK_PERIOD_SECS: u64 = 90 * 24 * 3600;

/// Minimum number of admin co-approvals required to execute an emergency
/// withdrawal. The initiating admin counts as one approval, so at least two
/// additional admins must call `approve_emergency_withdrawal` before the
/// withdrawal can proceed (3-of-N multisig confirmation).
pub const EMERGENCY_WITHDRAWAL_REQUIRED_APPROVALS: u32 = 3;

pub fn get_treasury_address(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::TreasuryAddress)
}

pub fn set_treasury_address(env: &Env, address: &Address) {
    env.storage().instance().set(&DataKey::TreasuryAddress, address);
}

pub fn get_emergency_lock_period(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::EmergencyLockPeriod)
        .unwrap_or(DEFAULT_EMERGENCY_LOCK_PERIOD_SECS)
}

pub fn set_emergency_lock_period(env: &Env, secs: u64) {
    env.storage().instance().set(&DataKey::EmergencyLockPeriod, &secs);
}

/// Return the list of admin addresses that have approved an emergency
/// withdrawal for `escrow_id`.
pub fn get_emergency_withdrawal_approvals(env: &Env, escrow_id: &String) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::EWA(escrow_id.clone()))
        .unwrap_or_else(|| Vec::new(env))
}

pub fn set_emergency_withdrawal_approvals(env: &Env, escrow_id: &String, approvals: &Vec<Address>) {
    env.storage()
        .instance()
        .set(&DataKey::EWA(escrow_id.clone()), approvals);
}

pub fn clear_emergency_withdrawal_approvals(env: &Env, escrow_id: &String) {
    env.storage()
        .instance()
        .remove(&DataKey::EWA(escrow_id.clone()));
}

// ── Merchant limit usage tracking (Issue #1649) ───────────────────────────────
//
// Tracks per-merchant usage against configured limits (`max_payment_amount`
// and the rate-limit quota) so the contract can emit a
// `MerchantLimitApproachingEvent` once usage reaches 80 % of a limit.  Dedup
// flags ensure the event is emitted at most once per limit period.

/// Return the payment amount used by `merchant` in the current limit period.
pub fn get_merchant_payment_amount_usage(env: &Env, merchant: &Address) -> i128 {
    let key = DataKey::MLU(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage().persistent().extend_ttl(
            &key,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        );
    }
    value.unwrap_or(0i128)
}

/// Persist the payment amount used by `merchant` in the current limit period.
pub fn set_merchant_payment_amount_usage(env: &Env, merchant: &Address, amount: i128) {
    let key = DataKey::MLU(merchant.clone());
    env.storage().persistent().set(&key, &amount);
    env.storage().persistent().extend_ttl(
        &key,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
    );
}

/// Return the rate-limit usage count for `merchant` in the current window.
pub fn get_merchant_rate_limit_usage(env: &Env, merchant: &Address) -> u32 {
    let key = DataKey::MLR(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage().persistent().extend_ttl(
            &key,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        );
    }
    value.unwrap_or(0u32)
}

/// Persist the rate-limit usage count for `merchant` in the current window.
pub fn set_merchant_rate_limit_usage(env: &Env, merchant: &Address, count: u32) {
    let key = DataKey::MLR(merchant.clone());
    env.storage().persistent().set(&key, &count);
    env.storage().persistent().extend_ttl(
        &key,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
    );
}

/// Return the period identifier for which the payment-amount approaching-limit
/// notification has already been emitted for `merchant`, if any.
pub fn get_merchant_amount_limit_notified_period(env: &Env, merchant: &Address) -> Option<u64> {
    let key = DataKey::MLUD(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage().persistent().extend_ttl(
            &key,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        );
    }
    value
}

/// Record that the payment-amount approaching-limit notification has been
/// emitted for `merchant` in `period`.
pub fn set_merchant_amount_limit_notified_period(env: &Env, merchant: &Address, period: u64) {
    let key = DataKey::MLUD(merchant.clone());
    env.storage().persistent().set(&key, &period);
    env.storage().persistent().extend_ttl(
        &key,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
    );
}

/// Return the rate-limit window start ledger for which the approaching-limit
/// notification has already been emitted for `merchant`, if any.
pub fn get_merchant_rate_limit_notified_window(env: &Env, merchant: &Address) -> Option<u32> {
    let key = DataKey::MLRD(merchant.clone());
    let value = env.storage().persistent().get(&key);
    if value.is_some() {
        env.storage().persistent().extend_ttl(
            &key,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
            MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        );
    }
    value
}

/// Record that the rate-limit approaching-limit notification has been emitted
/// for `merchant` in the window starting at `window_start`.
pub fn set_merchant_rate_limit_notified_window(env: &Env, merchant: &Address, window_start: u32) {
    let key = DataKey::MLRD(merchant.clone());
    env.storage().persistent().set(&key, &window_start);
    env.storage().persistent().extend_ttl(
        &key,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
        MERCHANT_LIMIT_USAGE_TTL_LEDGERS,
    );
}

/// Clear all limit-usage tracking entries for `merchant` (e.g. when a limit
/// period rolls over or the merchant's limits are reconfigured).
pub fn clear_merchant_limit_usage(env: &Env, merchant: &Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::MLU(merchant.clone()));
    env.storage()
        .persistent()
        .remove(&DataKey::MLR(merchant.clone()));
    env.storage()
        .persistent()
        .remove(&DataKey::MLUD(merchant.clone()));
    env.storage()
        .persistent()
        .remove(&DataKey::MLRD(merchant.clone()));
}
// ── Admin key rotation (Issue #1681) ─────────────────────────────────────────

/// Default lifetime of a pending admin key rotation: 48 hours in seconds.
/// If the multisig quorum is not reached within this window the pending
/// rotation expires and must be re-initiated.
pub const ADMIN_ROTATION_EXPIRY_SECS: u64 = 48 * 3600;

/// Default admin rotation quorum: 2-of-3 signers.
pub const DEFAULT_ADMIN_ROTATION_QUORUM: u32 = 2;

/// Default number of admin signers participating in a rotation quorum.
pub const DEFAULT_ADMIN_ROTATION_SIGNERS: u32 = 3;

/// Return the pending admin rotation, if any.
pub fn get_pending_admin_rotation(env: &Env) -> Option<crate::types::PendingAdminRotation> {
    env.storage().instance().get(&DataKey::PendingAdminRotation)
}

/// Persist a pending admin rotation awaiting multisig quorum approval.
pub fn set_pending_admin_rotation(env: &Env, rotation: &crate::types::PendingAdminRotation) {
    env.storage()
        .instance()
        .set(&DataKey::PendingAdminRotation, rotation);
}

/// Clear the pending admin rotation (after execution, cancellation, or expiry).
pub fn clear_pending_admin_rotation(env: &Env) {
    env.storage().instance().remove(&DataKey::PendingAdminRotation);
}

/// Return the configured admin rotation quorum (default 2-of-3).
pub fn get_admin_rotation_quorum(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::AdminRotationQuorum)
        .unwrap_or(DEFAULT_ADMIN_ROTATION_QUORUM)
}

/// Persist the admin rotation quorum. Admin-only; caller is responsible for
/// authorization and validation before invoking.
pub fn set_admin_rotation_quorum(env: &Env, quorum: u32) {
    env.storage()
        .instance()
        .set(&DataKey::AdminRotationQuorum, &quorum);
}

/// Record an admin key rotation event in the admin audit log (Issue #1681).
///
/// `action` should be a short, stable identifier such as `"rotate_admin_init"`,
/// `"rotate_admin_approve"`, `"rotate_admin_execute"`, or
/// `"cancel_admin_rotation"`; `details` carries the new admin address and
/// approval count so the change can be reconstructed from the audit trail.
pub fn log_admin_rotation_audit(
    env: &Env,
    admin: &Address,
    action: &String,
    details: &String,
) {
    let index = get_admin_audit_count(env);
    let entry = AdminAuditEntry {
        index,
        admin: admin.clone(),
        action: action.clone(),
        details: details.clone(),
        ledger_sequence: env.ledger().sequence(),
    };
    append_admin_audit_entry(env, &entry);

// ── Merchant category self-service rate limit (Issue #1663) ───────────────────

pub fn get_merchant_category_updated_at(env: &Env, merchant: &Address) -> Option<u64> {
    env.storage()
        .persistent()
        .get(&DataKey::MerchantCategoryUpdatedAt(merchant.clone()))
}

pub fn set_merchant_category_updated_at(env: &Env, merchant: &Address, ts: u64) {
    let key = DataKey::MerchantCategoryUpdatedAt(merchant.clone());
    env.storage().persistent().set(&key, &ts);
    env.storage()
        .persistent()
        .extend_ttl(&key, MERCHANT_TTL_LEDGERS, MERCHANT_TTL_LEDGERS);
=======
// ── Upgrade proposal (Issue #1611) ───────────────────────────────────────────

pub fn get_upgrade_proposal(env: &Env) -> Option<UpgradeProposal> {
    env.storage().instance().get(&DataKey::UpgradeProposal)
}

pub fn set_upgrade_proposal(env: &Env, proposal: &UpgradeProposal) {
    env.storage().instance().set(&DataKey::UpgradeProposal, proposal);
}

pub fn remove_upgrade_proposal(env: &Env) {
    env.storage().instance().remove(&DataKey::UpgradeProposal);
}

pub fn get_upgrade_approval(env: &Env, admin: &Address) -> bool {
    env.storage()
        .instance()
        .get(&DataKey::UpgradeApprovals(admin.clone()))
        .unwrap_or(false)
}

pub fn set_upgrade_approval(env: &Env, admin: &Address, approved: bool) {
    env.storage()
        .instance()
        .set(&DataKey::UpgradeApprovals(admin.clone()), &approved);
}

pub fn remove_upgrade_approval(env: &Env, admin: &Address) {
    env.storage()
        .instance()
        .remove(&DataKey::UpgradeApprovals(admin.clone()));
}

pub fn get_upgrade_approval_count(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::UpgradeApprovalCount)
        .unwrap_or(0)
}

pub fn set_upgrade_approval_count(env: &Env, count: u32) {
    env.storage()
        .instance()
        .set(&DataKey::UpgradeApprovalCount, &count);
}

pub fn reset_upgrade_approval_count(env: &Env) {
    env.storage().instance().remove(&DataKey::UpgradeApprovalCount);
}

// ── Per-payer rate limiting (Issue #1613) ─────────────────────────────────────

/// Default per-payer max payments per window (50).
pub const DEFAULT_PAYER_RATE_LIMIT: u32 = 50;
/// Default per-payer rate-limit window in ledgers (~24 h at 5-second ledgers).
pub const DEFAULT_PAYER_RATE_LIMIT_WINDOW: u32 = 17_280;

pub fn get_payer_rate_limit_max(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::PayerRateLimitMax)
        .unwrap_or(DEFAULT_PAYER_RATE_LIMIT)
}

pub fn set_payer_rate_limit_max(env: &Env, max: u32) {
    env.storage()
        .instance()
        .set(&DataKey::PayerRateLimitMax, &max);
}

pub fn get_payer_rate_limit_window(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::PayerRateLimitWindow)
        .unwrap_or(DEFAULT_PAYER_RATE_LIMIT_WINDOW)
}

pub fn set_payer_rate_limit_window(env: &Env, window: u32) {
    env.storage()
        .instance()
        .set(&DataKey::PayerRateLimitWindow, &window);
}

pub fn get_payer_rate_limit_counter(env: &Env, payer: &Address, window_start: u32) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::PayerRateLimitCounter(payer.clone(), window_start))
        .unwrap_or(0)
}

pub fn increment_payer_rate_limit_counter(env: &Env, payer: &Address, window_start: u32) {
    let count = get_payer_rate_limit_counter(env, payer, window_start) + 1;
    env.storage()
        .instance()
        .set(&DataKey::PayerRateLimitCounter(payer.clone(), window_start), &count);
}

pub fn reset_payer_rate_limit(env: &Env, payer: &Address, window_start: u32) {
    env.storage()
        .instance()
        .set(&DataKey::PayerRateLimitCounter(payer.clone(), window_start), &0u32);
}

/// Helper to append an audit log entry — convenience wrapper for lib.rs callers.
pub fn append_admin_audit_log(
    env: &Env,
    action: crate::types::AdminActionType,
    caller: &Address,
    params: &soroban_sdk::String,
) {
    let index = get_admin_audit_count(env);
    let entry = crate::types::AdminAuditEntry {
        index,
        action,
        caller: caller.clone(),
        params: params.clone(),
        timestamp: env.ledger().timestamp(),
        ledger_sequence: env.ledger().sequence(),
    };
    append_admin_audit_entry(env, &entry);
}
