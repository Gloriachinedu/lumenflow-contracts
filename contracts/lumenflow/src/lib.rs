#![no_std]

extern crate alloc;

pub mod error;
mod helper;
mod storage;
pub mod types;

pub mod invariant_refund;

#[cfg(test)]
mod test;
#[cfg(test)]
mod test_error_codes;
#[cfg(test)]
mod rate_limit_tests;

use soroban_sdk::{contract, contractimpl, crypto::Hash, token, xdr::ToXdr, Address, Bytes, Env, String, Vec};

use error::PaymentError;
use helper::{
    require_admin, require_admin_or, require_admin_rate_limited, require_bounded_string,
    require_min_refund_amount, require_non_empty_string, require_not_paused, require_positive,
    require_valid_id, require_valid_limit, validate_merchant_category, validate_tags,
    verify_signature, check_payer_rate_limit,
};
use types::{
    BatchPaymentItem, DisputeOutcome, DisputeStatus, EscrowRecord, EscrowStatus, GlobalStats,
    GlobalSuspensionEvent, Merchant, MerchantCategory, MerchantCommitment, MerchantPage,
    MerchantStats, MultisigExecutedEvent, MultisigInitiatedEvent, MultisigPayment, PaymentFilter,
    PaymentOrder, PaymentPage, PaymentRequest, PaymentStatus, PaymentStatusUpdatedEvent,
    PaymentSummary, RefundRecord, RefundStatus, SignatureEntry, SortField, SortOrder, StatusFilter,
    Subscription, SubscriptionPlan, SubscriptionStatus, SuspiciousActivityReason,
    Merchant, MerchantCategory, MerchantCommitment, MerchantPage, MerchantStats,
    MultisigExecutedEvent, MultisigInitiatedEvent, MultisigPayment, MultisigPaymentPage, PaymentFilter, PaymentOrder,
    PaymentPage, PaymentRequest, PaymentStatus, PaymentStatusUpdatedEvent, PaymentSummary,
    RefundRecord, RefundStatus, RefundStatusHistoryEntry, SignatureEntry, SortField, SortOrder,
    StatusFilter, Subscription,
    SubscriptionPlan, SubscriptionStatus, SuspiciousActivityReason,
    AdminActionType, AdminAuditEntry, EscrowHold, EscrowHoldStatus,
    PaymentProcessedDiagnostic, RefundIssuedDiagnostic, BatchPaymentCompletedDiagnostic,
    PaymentCancelledByPayerEvent,
    MerchantLimitApproachingEvent,
    AdminActionType, AdminAuditEntry, EscrowHold, EscrowHoldStatus, UpgradeProposal,
};

// ── Contract ──────────────────────────────────────────────────────────────────

const MAX_REFUNDS_PER_PAYMENT: usize = 10;
const PAUSE_TIMELOCK_SECS: u64 = 7 * 24 * 3600;
const EARLY_UNPAUSE_THRESHOLD: u32 = 3;
const MAX_BATCH_SIZE: u32 = 10;
const MAX_SERIALIZED_PAYLOAD_BYTES: u32 = 4096;
/// Maximum protocol fee, in basis points (10%).
const MAX_FEE_BPS: u32 = 1_000;
/// Basis-point denominator used for fee computation.
const BPS_DENOMINATOR: i128 = 10_000;

/// Compute the number of ledgers elapsed since `start_ledger`, saturating at 0.
///
/// Used to populate the `ledger_sequence_delta` field of diagnostic events so
/// off-chain monitoring can derive duration-equivalent execution metrics.
fn ledger_sequence_delta(env: &Env, start_ledger: u32) -> u32 {
    env.ledger().sequence().saturating_sub(start_ledger)
}

/// Default maximum number of merchants that may be registered (issue #1510).
const DEFAULT_MAX_MERCHANTS: u32 = 10_000;

/// Storage key for the configurable merchant registration cap (issue #1510).
#[soroban_sdk::contracttype]
enum MerchantCapKey {
    MaxMerchants,
}

/// Return the current merchant registration cap, defaulting to
/// [`DEFAULT_MAX_MERCHANTS`] when unset.
fn get_max_merchants(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&MerchantCapKey::MaxMerchants)
        .unwrap_or(DEFAULT_MAX_MERCHANTS)
}

/// Persist a new merchant registration cap.
fn set_max_merchants(env: &Env, cap: u32) {
    env.storage()
        .instance()
        .set(&MerchantCapKey::MaxMerchants, &cap);
}

/// Default minimum lock period (seconds) between escrow creation and release (issue #1624).
pub const MIN_LOCK_SECS: u64 = 3600;
/// Default lead time (seconds) before `unlock_at` at which an expiry warning is emitted (issue #1623).
pub const DEFAULT_WARNING_LEAD_TIME: u64 = 24 * 3600;

/// Default quorum of admin signers required to approve an admin key rotation (issue #1681).
pub const DEFAULT_ADMIN_ROTATION_QUORUM: u32 = 2;
/// Default number of admin signers in the rotation signer set (issue #1681).
pub const DEFAULT_ADMIN_ROTATION_SIGNERS: u32 = 3;
/// Lifetime (seconds) of a pending admin rotation before it expires (issue #1681).
pub const ADMIN_ROTATION_EXPIRY_SECS: u64 = 48 * 3600;

/// Storage keys for multisig-quorum admin rotation state (issue #1681).
#[soroban_sdk::contracttype]
enum AdminRotationKey {
    Signers,
    Quorum,
    Pending,
}

/// A pending admin key rotation awaiting multisig quorum approval.
#[soroban_sdk::contracttype]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingAdminRotation {
    pub new_admin: Address,
    pub proposer: Address,
    pub approvals: Vec<Address>,
    pub created_at: u64,
    pub expires_at: u64,
}

/// Return the configured admin rotation signer set, defaulting to the current
/// admin when no explicit signer set has been configured.
fn get_admin_rotation_signers(env: &Env) -> Vec<Address> {
    if let Some(signers) = env
        .storage()
        .instance()
        .get::<_, Vec<Address>>(&AdminRotationKey::Signers)
    {
        return signers;
    }
    let mut signers = Vec::new(env);
    if let Some(admin) = storage::get_admin(env) {
        signers.push_back(admin);
    }
    signers
}

/// Return the configured admin rotation quorum, defaulting to 2-of-3.
fn get_admin_rotation_quorum(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&AdminRotationKey::Quorum)
        .unwrap_or(DEFAULT_ADMIN_ROTATION_QUORUM)
}

/// Return the currently pending admin rotation, if any.
fn get_pending_admin_rotation(env: &Env) -> Option<PendingAdminRotation> {
    env.storage()
        .instance()
        .get(&AdminRotationKey::Pending)
}

/// Persist (or clear) the pending admin rotation.
fn set_pending_admin_rotation(env: &Env, pending: Option<&PendingAdminRotation>) {
    match pending {
        Some(p) => env
            .storage()
            .instance()
            .set(&AdminRotationKey::Pending, p),
        None => env
            .storage()
            .instance()
            .remove(&AdminRotationKey::Pending),
    }
}

/// Return true when `signer` is a member of the current rotation signer set.
fn is_admin_rotation_signer(env: &Env, signer: &Address) -> bool {
    let signers = get_admin_rotation_signers(env);
    for s in signers.iter() {
        if &s == signer {
            return true;
        }
    }
    false
}

/// Number of ledgers persistent storage entries are extended to live for on
/// every read. Defined once in `storage` and re-exported here so callers and
/// tests can reference the single source of truth.
pub use storage::LEDGERS_TO_LIVE;

#[contract]
pub struct PaymentProcessingContract;

#[contractimpl]
impl PaymentProcessingContract {
    // ── Versioning ────────────────────────────────────────────────────────────

    /// Returns the contract version.
    pub fn get_contract_version(_env: Env) -> String {
        String::from_str(&_env, env!("CARGO_PKG_VERSION"))
    }

    // ── Admin ─────────────────────────────────────────────────────────────────

    /// Internal helper: append an immutable entry to the admin audit log.
    fn append_audit(
        env: &Env,
        action: AdminActionType,
        caller: &Address,
        params: String,
    ) {
        let index = storage::get_admin_audit_count(env);
        let entry = AdminAuditEntry {
            index,
            action,
            caller: caller.clone(),
            params,
            timestamp: env.ledger().timestamp(),
            ledger_sequence: env.ledger().sequence(),
        };
        storage::append_admin_audit_entry(env, &entry);
    }

    /// One-time admin initialisation. Can only be called once; subsequent calls fail.
    ///
    /// # Arguments
    /// * `admin` - The address to designate as the contract administrator.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::AdminAlreadySet`] — an admin has already been configured.
    /// * [`PaymentError::InvalidAdminAddress`] — `admin` is a contract address.
    pub fn set_admin(env: Env, admin: Address) -> Result<(), PaymentError> {
        if storage::get_admin(&env).is_some() {
            return Err(PaymentError::AdminAlreadySet);
        }

        admin.require_auth();
        storage::set_admin(&env, &admin);
        Self::append_audit(&env, AdminActionType::SetAdmin, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "admin_set"), admin);
        Ok(())
    }

    /// Configure the admin rotation signer set and quorum (issue #1681).
    ///
    /// The signer set is the group of addresses that may propose, approve and
    /// cancel an admin key rotation. The quorum is the number of distinct
    /// signer approvals required before a pending rotation is finalized.
    ///
    /// # Arguments
    /// * `admin` - Must be the currently configured administrator. Must sign.
    /// * `signers` - Non-empty list of unique signer addresses.
    /// * `quorum` - Number of approvals required; must be ≥ 1 and ≤ `signers.len()`.
    pub fn set_admin_rotation_config(
        env: Env,
        admin: Address,
        signers: Vec<Address>,
        quorum: u32,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if signers.is_empty() || quorum == 0 || quorum > signers.len() {
            return Err(PaymentError::InvalidInput);
        }
        // Reject duplicate signers.
        for i in 0..signers.len() {
            for j in (i + 1)..signers.len() {
                if signers.get(i) == signers.get(j) {
                    return Err(PaymentError::InvalidInput);
                }
            }
        }
        env.storage()
            .instance()
            .set(&AdminRotationKey::Signers, &signers);
        env.storage()
            .instance()
            .set(&AdminRotationKey::Quorum, &quorum);
        Self::append_audit(
            &env,
            AdminActionType::TransferAdmin,
            &admin,
            String::from_str(&env, "set_admin_rotation_config"),
        );
        Ok(())
    }

    /// Propose or approve an admin key rotation (issue #1681).
    ///
    /// The first call by a current admin signer creates a pending rotation for
    /// `new_admin` and records that signer's approval. Subsequent calls by other
    /// admin signers add their approval. Once the configured quorum (default
    /// 2-of-3) is reached, the rotation is finalized and `new_admin` becomes the
    /// contract administrator.
    ///
    /// Pending rotations expire after 48 hours; an expired rotation is discarded
    /// and the caller must start a new one.
    ///
    /// # Arguments
    /// * `signer` - A current admin signer. Must sign the call.
    /// * `new_admin` - The address to receive admin rights.
    ///
    /// # Returns
    /// `Ok(())` on success (either approval recorded or rotation finalized).
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `signer` is not a current admin signer.
    /// * [`PaymentError::InvalidAdminAddress`] — `new_admin` is the zero address or
    ///   equals the current admin.
    /// * [`PaymentError::InvalidInput`] — a different rotation is already pending.
    pub fn rotate_admin(
        env: Env,
        signer: Address,
        new_admin: Address,
    ) -> Result<(), PaymentError> {
        signer.require_auth();
        if !is_admin_rotation_signer(&env, &signer) {
            return Err(PaymentError::Unauthorized);
        }

        // Block zero address: an all-zeros XDR-encoded public key would permanently
        // lock the contract with no valid admin able to authenticate.
        {
            use soroban_sdk::xdr::ToXdr;
            let raw = new_admin.clone().to_xdr(&env);
            if raw.iter().all(|b| b == 0) {
                return Err(PaymentError::InvalidAdminAddress);
            }
        }
        if let Some(current) = storage::get_admin(&env) {
            if new_admin == current {
                return Err(PaymentError::InvalidAdminAddress);
            }
        }

        let now = env.ledger().timestamp();
        let quorum = get_admin_rotation_quorum(&env);

        let mut pending = match get_pending_admin_rotation(&env) {
            Some(p) if now >= p.expires_at => {
                // Expired: discard and start fresh.
                set_pending_admin_rotation(&env, None);
                PendingAdminRotation {
                    new_admin: new_admin.clone(),
                    proposer: signer.clone(),
                    approvals: Vec::new(&env),
                    created_at: now,
                    expires_at: now.saturating_add(ADMIN_ROTATION_EXPIRY_SECS),
                }
            }
            Some(p) => {
                if p.new_admin != new_admin {
                    return Err(PaymentError::InvalidInput);
                }
                p
            }
            None => PendingAdminRotation {
                new_admin: new_admin.clone(),
                proposer: signer.clone(),
                approvals: Vec::new(&env),
                created_at: now,
                expires_at: now.saturating_add(ADMIN_ROTATION_EXPIRY_SECS),
            },
        };

        // Record approval if not already present.
        let mut already = false;
        for a in pending.approvals.iter() {
            if a == signer {
                already = true;
                break;
            }
        }
        if !already {
            pending.approvals.push_back(signer.clone());
        }

        if pending.approvals.len() >= quorum {
            // Quorum reached: finalize rotation.
            storage::set_admin(&env, &new_admin);
            set_pending_admin_rotation(&env, None);
            env.events().publish(
                ("lumenflow", "admin_transferred"),
                (signer.clone(), new_admin.clone()),
            );
            Self::append_audit(
                &env,
                AdminActionType::TransferAdmin,
                &signer,
                String::from_str(&env, "rotate_admin"),
            );
        } else {
            set_pending_admin_rotation(&env, Some(&pending));
            env.events().publish(
                ("lumenflow", "admin_rotation_pending"),
                (signer.clone(), new_admin.clone(), pending.approvals.len()),
            );
        }
        Ok(())
    }

    /// Cancel a pending admin key rotation (issue #1681).
    ///
    /// Callable by any current admin signer. Clears the pending rotation so a
    /// new one may be proposed.
    pub fn cancel_admin_rotation(env: Env, signer: Address) -> Result<(), PaymentError> {
        signer.require_auth();
        if !is_admin_rotation_signer(&env, &signer) {
            return Err(PaymentError::Unauthorized);
        }
        if get_pending_admin_rotation(&env).is_none() {
            return Err(PaymentError::InvalidInput);
        }
        set_pending_admin_rotation(&env, None);
        Self::append_audit(
            &env,
            AdminActionType::TransferAdmin,
            &signer,
            String::from_str(&env, "cancel_admin_rotation"),
        );
        env.events()
            .publish(("lumenflow", "admin_rotation_cancelled"), signer);
        Ok(())
    }

    /// Transfer admin rights to a new address.
    ///
    /// # Arguments
    /// * `current_admin` - Must be the currently configured administrator. Must sign the call.
    /// * `new_admin` - The address to receive admin rights. Must differ from `current_admin`
    ///   and must not be the zero/all-zeros address.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `current_admin` is not the configured administrator.
    /// * [`PaymentError::InvalidAdminAddress`] — `new_admin` is the zero address or is the
    ///   same address as `current_admin` (self-transfer).
    pub fn transfer_admin(
        env: Env,
        current_admin: Address,
        new_admin: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &current_admin)?;

        if new_admin == current_admin {
            return Err(PaymentError::InvalidAdminAddress);
        }

        // Block zero address: an all-zeros XDR-encoded public key would permanently
        // lock the contract with no valid admin able to authenticate.
        {
            use soroban_sdk::xdr::ToXdr;
            let raw = new_admin.clone().to_xdr(&env);
            if raw.iter().all(|b| b == 0) {
                return Err(PaymentError::InvalidAdminAddress);
            }
        }

        storage::set_admin(&env, &new_admin);
        env.events().publish(
            ("lumenflow", "admin_transferred"),
            (current_admin.clone(), new_admin.clone()),
        );
        Self::append_audit(&env, AdminActionType::TransferAdmin, &current_admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Set how long (seconds) before a payment record is eligible for cleanup.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `period` - Minimum age in seconds a payment must reach before it can be removed
    ///   by [`cleanup_expired_payments`].
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn set_payment_cleanup_period(
        env: Env,
        admin: Address,
        period: u64,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        storage::set_cleanup_period(&env, period);
        Self::append_audit(&env, AdminActionType::SetPaymentCleanupPeriod, &admin, String::from_str(&env, ""));
        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "set_payment_cleanup_period"),
                admin,
                period,
            ),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the platform fee in basis points and the fee recipient address (admin only).
    /// Fee is deducted from each payment processed via `process_payment_with_signature`.
    pub fn set_platform_fee(
        env: Env,
        admin: Address,
        fee_bps: u32,
        fee_recipient: Address,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if fee_bps > storage::MAX_PLATFORM_FEE_BPS {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_platform_fee_bps(&env, fee_bps);
        storage::set_fee_recipient(&env, &fee_recipient);
        Self::append_audit(&env, AdminActionType::SetPlatformFee, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Configure the optional protocol fee module (admin only).
    ///
    /// The fee is expressed in basis points (1 bps = 0.01%) and is deducted from
    /// each payment before the merchant receives funds. A fee of `0` bps disables
    /// the module entirely: no fee transfer is performed.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    /// * `recipient` - Address that receives the protocol fee.
    /// * `bps` - Fee in basis points; must not exceed [`MAX_FEE_BPS`].
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `bps` exceeds [`MAX_FEE_BPS`].
    pub fn set_fee_config(
        env: Env,
        admin: Address,
        recipient: Address,
        bps: u32,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if bps > MAX_FEE_BPS {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_platform_fee_bps(&env, bps);
        storage::set_fee_recipient(&env, &recipient);
        Self::append_audit(&env, AdminActionType::SetPlatformFee, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "fee_config_set"), (recipient, bps));
        Ok(())
    }

    /// Read the current fee configuration.
    ///
    /// # Returns
    /// `(recipient, bps)`. When no recipient has been configured the contract
    /// address is returned with `bps == 0`.
    pub fn get_fee_config(env: Env) -> (Address, u32) {
        let bps = storage::get_platform_fee_bps(&env);
        let recipient = storage::get_fee_recipient(&env)
            .unwrap_or_else(|| env.current_contract_address());
        (recipient, bps)
    }

    /// Internal helper: compute the protocol fee for `amount` at `bps`.
    fn compute_fee(amount: i128, bps: u32) -> i128 {
        if bps == 0 {
            return 0;
        }
        amount.saturating_mul(bps as i128) / BPS_DENOMINATOR
    }

    /// Internal helper: split `amount` into `(fee, net)` and transfer both parts.
    ///
    /// When `bps == 0` the fee module is disabled and a single transfer of the
    /// full amount to the merchant is performed (no extra token transfer).
    fn settle_with_fee(
        env: &Env,
        token: &Address,
        payer: &Address,
        merchant: &Address,
        amount: i128,
    ) {
        let bps = storage::get_platform_fee_bps(env);
        let fee = Self::compute_fee(amount, bps);
        let token_client = token::Client::new(env, token);
        if fee <= 0 || bps == 0 {
            token_client.transfer(payer, merchant, &amount);
            return;
        }
        let recipient = storage::get_fee_recipient(env)
            .unwrap_or_else(|| env.current_contract_address());
        let net = amount - fee;
        // Fee first, then net — both happen in the same invocation (atomic).
        token_client.transfer(payer, &recipient, &fee);
        token_client.transfer(payer, merchant, &net);
    }

    /// Set the threshold for unusually large payments (emits suspicious_activity event).
    ///
    /// Payments whose amount is greater than or equal to `threshold` will cause a
    /// `lumenflow/suspicious_activity` event to be emitted.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `threshold` - Minimum amount (inclusive) that triggers the suspicious-activity event.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidAmount`] — `threshold` is not positive.
    pub fn set_large_payment_threshold(
        env: Env,
        admin: Address,
        threshold: i128,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        require_positive(threshold)?;
        storage::set_large_payment_threshold(&env, threshold);
        Self::append_audit(&env, AdminActionType::SetLargePaymentThreshold, &admin, String::from_str(&env, ""));
        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "set_large_payment_threshold"),
                admin,
                threshold,
            ),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the default expiry duration (seconds) for new multisig payments. Admin only.
    pub fn set_multisig_expiry_duration(
        env: Env,
        admin: Address,
        duration: u64,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if duration == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_multisig_expiry_duration(&env, duration);
        Self::append_audit(&env, AdminActionType::SetMultisigExpiryDuration, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the maximum number of signers allowed per multisig payment (issue #1269).
    ///
    /// Calls to `initiate_multisig_payment` with a `signers` list longer than this
    /// limit will be rejected with [`PaymentError::TooManySigners`].
    ///
    /// # Arguments
    /// * `admin`     - Must be the current contract administrator.
    /// * `max_signers` - New upper bound (must be ≥ 1).
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::InvalidInput`] — `max_signers` is 0.
    pub fn set_max_signers(
        env: Env,
        admin: Address,
        max_signers: u32,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if max_signers == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_max_multisig_signers(&env, max_signers);
        Self::append_audit(&env, AdminActionType::SetMaxSigners, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "max_signers_updated"), max_signers);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set (or clear) the optional maximum payment amount for a merchant (Issue #1592).
    ///
    /// When set, `process_payment`, `process_payment_with_signature` and
    /// `process_payment_with_nonce` reject any payment whose `amount` exceeds
    /// `limit` with [`PaymentError::ExceedsMerchantLimit`]. Passing `None`
    /// removes the limit entirely.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `merchant` - Registered merchant whose limit is being configured.
    /// * `limit` - `Some(max_amount)` with `max_amount >= 0`, or `None` for no limit.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant`.
    /// * [`PaymentError::InvalidAmount`] — `limit` is negative.
    pub fn set_merchant_payment_limit(
        env: Env,
        admin: Address,
        merchant: Address,
        limit: Option<i128>,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if storage::get_merchant(&env, &merchant).is_none() {
            return Err(PaymentError::MerchantNotFound);
        }
        if let Some(max_amount) = limit {
            if max_amount < 0 {
                return Err(PaymentError::InvalidAmount);
            }
        }
        storage::set_merchant_payment_limit(&env, &merchant, &limit);
        Self::append_audit(
            &env,
            AdminActionType::SetMerchantPaymentLimit,
            &admin,
            String::from_str(&env, "set_merchant_payment_limit"),
        );
        env.events().publish(
            ("lumenflow", "merchant_payment_limit_set"),
            (merchant, limit),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the refund window in seconds (default 30 days). Admin only.
    pub fn set_refund_window(
        env: Env,
        admin: Address,
        window_secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if window_secs < storage::MIN_REFUND_WINDOW_SECS {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_refund_window(&env, window_secs);
        Self::append_audit(&env, AdminActionType::SetRefundWindow, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "refund_window_set"), window_secs);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set a merchant-specific refund window in seconds (issue #1517). Merchant only.
    ///
    /// Overrides the global refund window for payments to `merchant`. When unset,
    /// `refund_payment` falls back to the global default configured via
    /// [`set_refund_window`].
    ///
    /// # Arguments
    /// * `merchant` - The merchant whose window is being configured. Must sign.
    /// * `window_secs` - Refund window in seconds. Must be ≥ [`storage::MIN_REFUND_WINDOW_SECS`].
    ///
    /// # Errors
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant`.
    /// * [`PaymentError::MerchantInactive`] — the merchant has been deactivated.
    /// * [`PaymentError::InvalidInput`] — `window_secs` is below the minimum.
    pub fn set_merchant_refund_window(
        env: Env,
        merchant: Address,
        window_secs: u64,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant.require_auth();
        if window_secs < storage::MIN_REFUND_WINDOW_SECS {
            return Err(PaymentError::InvalidInput);
        }
        let mut profile =
            storage::get_merchant(&env, &merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !profile.active {
            return Err(PaymentError::MerchantInactive);
        }
        profile.refund_window_secs = Some(window_secs);
        storage::set_merchant(&env, &profile);
        env.events().publish(
            ("lumenflow", "merchant_refund_window_set"),
            (merchant, window_secs),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Pause the contract. All state-mutating functions will return ContractPaused. Admin only.
    pub fn pause_contract(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        storage::set_paused(&env, true);
        Self::append_audit(&env, AdminActionType::PauseContract, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "contract_paused"), ());
        Ok(())
    }

    /// Unpause the contract. Admin only. Subject to a 7-day timelock when paused via pause_with_reason.
    pub fn unpause_contract(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        // Check timelock
        if let Some(lock_until) = storage::get_unpause_lock_until(&env) {
            if env.ledger().timestamp() < lock_until {
                return Err(PaymentError::TimelockActive);
            }
        }
        // Clear pause state
        storage::clear_unpause_lock_until(&env);
        storage::clear_pause_reason(&env);
        storage::clear_early_unpause_approvals(&env);
        storage::set_paused(&env, false);
        Self::append_audit(&env, AdminActionType::UnpauseContract, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "contract_unpaused"), ());
        Ok(())
    }

    /// Pause the contract with a recorded reason and a 7-day unpause timelock.
    ///
    /// Unlike `pause_contract`, this function stores the human-readable `reason`
    /// on-chain and sets a timelock: `unpause_contract` will be blocked until
    /// 7 days after this call unless overridden by the 3-of-5 multisig guardian
    /// mechanism via `approve_early_unpause`.
    ///
    /// The reason and timelock expiry are emitted in the `contract_paused` event
    /// so that off-chain monitors can surface the pause context immediately.
    ///
    /// # Arguments
    /// * `admin` - Contract administrator. Must sign.
    /// * `reason` - Non-empty human-readable description of the pause cause.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::InvalidInput`] — reason is empty.
    pub fn pause_with_reason(env: Env, admin: Address, reason: String) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        require_non_empty_string(&reason)?;
        storage::set_paused(&env, true);
        storage::set_pause_reason(&env, &reason);
        let lock_until = env.ledger().timestamp() + PAUSE_TIMELOCK_SECS;
        storage::set_unpause_lock_until(&env, lock_until);
        storage::clear_early_unpause_approvals(&env);
        Self::append_audit(&env, AdminActionType::PauseWithReason, &admin, reason.clone());
        env.events()
            .publish(("lumenflow", "contract_paused"), (reason, lock_until));
        Ok(())
    }

    /// Register the 5 authorized pause guardians who can vote for early unpause.
    ///
    /// Exactly 5 guardian addresses must be supplied. Replaces any previous
    /// guardian list. Admin only.
    ///
    /// # Arguments
    /// * `admin` - Contract administrator. Must sign.
    /// * `guardians` - Exactly 5 unique guardian `Address` values.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::InvalidInput`] — list is not exactly 5 addresses.
    pub fn set_pause_guardians(
        env: Env,
        admin: Address,
        guardians: Vec<Address>,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if guardians.len() != 5 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_pause_guardians(&env, &guardians);
        Self::append_audit(&env, AdminActionType::SetPauseGuardians, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Vote to approve an early (pre-timelock) unpause of the contract.
    ///
    /// Each registered pause guardian may call this once per pause event. When
    /// the approval count reaches `EARLY_UNPAUSE_THRESHOLD` (3), the contract is
    /// automatically unpaused and the timelock, reason, and approval list are
    /// cleared.
    ///
    /// # Arguments
    /// * `guardian` - A registered pause guardian. Must sign.
    ///
    /// # Errors
    /// * [`PaymentError::NotAPauseGuardian`] — caller is not in the guardian list.
    /// * [`PaymentError::AlreadyApprovedUnpause`] — caller already voted.
    pub fn approve_early_unpause(env: Env, guardian: Address) -> Result<(), PaymentError> {
        guardian.require_auth();

        // Verify this caller is a registered guardian
        let guardians = storage::get_pause_guardians(&env);
        let mut is_guardian = false;
        for g in guardians.iter() {
            if g == guardian {
                is_guardian = true;
                break;
            }
        }
        if !is_guardian {
            return Err(PaymentError::NotAPauseGuardian);
        }

        // Check for duplicate approval
        let mut approvals = storage::get_early_unpause_approvals(&env);
        for a in approvals.iter() {
            if a == guardian {
                return Err(PaymentError::AlreadyApprovedUnpause);
            }
        }

        approvals.push_back(guardian.clone());
        storage::set_early_unpause_approvals(&env, &approvals);

        // If threshold reached, auto-unpause
        if approvals.len() >= EARLY_UNPAUSE_THRESHOLD {
            storage::set_paused(&env, false);
            storage::clear_unpause_lock_until(&env);
            storage::clear_pause_reason(&env);
            storage::clear_early_unpause_approvals(&env);
            env.events()
                .publish(("lumenflow", "contract_unpaused"), ("multisig_override",));
        }
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the minimum refund amount (default 100 stroops). Admin only.
    pub fn set_min_refund_amount(
        env: Env,
        admin: Address,
        amount: i128,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        require_positive(amount)?;
        storage::set_min_refund_amount(&env, amount);
        Self::append_audit(&env, AdminActionType::SetMinRefundAmount, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the signature expiry window in seconds (default 300 s = 5 minutes). Admin only.
    ///
    /// Signatures submitted to `process_payment_with_signature` must embed a
    /// `timestamp` value (Unix seconds) no older than `window_secs` from the
    /// current ledger time. Older signatures are rejected with
    /// [`PaymentError::SignatureExpired`].
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `window_secs` - Maximum acceptable age of a signature in seconds. Must be > 0.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `window_secs` is zero.
    pub fn set_signature_expiry_window(
        env: Env,
        admin: Address,
        window_secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if window_secs == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_signature_expiry_window(&env, window_secs);
        Self::append_audit(&env, AdminActionType::SetSignatureExpiryWindow, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "signature_expiry_window_set"), window_secs);
        Ok(())
    }


    ///
    /// Clears both the failure counter and the lockout expiry for `address`.
    /// This allows an admin to manually intervene when a legitimate user is
    /// accidentally locked out, or to clear the lockout for an address after
    /// investigation.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `address` - The address whose lockout and failure counter should be cleared.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    ///
    /// # Example
    /// ```ignore
    /// stellar contract invoke \
    ///   --id $CONTRACT_ID \
    ///   --source-account $ADMIN_KEY \
    ///   --network testnet \
    ///   -- reset_auth_lockout \
    ///   --admin $ADMIN_ADDRESS \
    ///   --address $LOCKED_ADDRESS
    /// ```
    pub fn reset_auth_lockout(
        env: Env,
        admin: Address,
        address: Address,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        storage::clear_auth_lockout(&env, &address);
        Self::append_audit(&env, AdminActionType::ResetAuthLockout, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "auth_lockout_reset"), address);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the per-merchant payment rate limit (max payments per 300-ledger window). Admin only.
    ///
    /// The rolling-window counter resets every 300 ledgers (~25 minutes). Once a
    /// merchant reaches the limit within a window all further `process_payment_with_signature`
    /// and `batch_payment` calls for that merchant are rejected with
    /// [`PaymentError::RateLimitExceeded`] until the next window begins.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `limit` - Maximum number of payments accepted per merchant per window. Must be > 0.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `limit` is zero.
    pub fn set_rate_limit(env: Env, admin: Address, limit: u32) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        if limit == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_rate_limit_per_window(&env, limit);
        // Issue #1649: limit reconfigured — allow the approaching-limit
        // notification to fire again for the new limit.
        storage::clear_merchant_limit_approaching_flags(&env);
        Self::append_audit(&env, AdminActionType::SetRateLimit, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "rate_limit_set"), limit);
        Ok(())
    }

    /// Internal helper: evaluate whether `merchant` has reached 80% of either
    /// its `max_payment_amount` or the configured rate-limit quota, and emit a
    /// [`MerchantLimitApproachingEvent`] exactly once per limit period.
    ///
    /// Issue #1649. The deduplication flags are stored per merchant and are
    /// cleared when the rate-limit window rolls over or when the relevant
    /// limit is reconfigured.
    fn check_merchant_limit_approaching(env: &Env, merchant: &Address) {
        const THRESHOLD_PERCENT: i128 = 80;

        // ── max_payment_amount threshold ──
        if let Some(max_amount) = storage::get_merchant_max_payment_amount(env, merchant) {
            if max_amount > 0 {
                let usage = storage::get_merchant_limit_usage(env, merchant);
                if usage.saturating_mul(100) >= max_amount.saturating_mul(THRESHOLD_PERCENT)
                    && !storage::is_merchant_limit_approaching_notified(env, merchant)
                {
                    storage::set_merchant_limit_approaching_notified(env, merchant, true);
                    env.events().publish(
                        ("lumenflow", "merchant_limit_approaching"),
                        MerchantLimitApproachingEvent {
                            merchant: merchant.clone(),
                            limit_type: String::from_str(env, "max_payment_amount"),
                            current_usage: usage,
                            limit: max_amount,
                            threshold_percent: THRESHOLD_PERCENT as u32,
                            timestamp: env.ledger().timestamp(),
                        },
                    );
                }
            }
        }

        // ── rate-limit quota threshold ──
        let rate_limit = storage::get_rate_limit_per_window(env);
        if rate_limit > 0 {
            let window = storage::get_rate_limit_window(env, merchant);
            let current_window = env.ledger().sequence() / storage::RATE_LIMIT_WINDOW_LEDGERS;
            if window == current_window {
                let count = storage::get_rate_limit_count(env, merchant);
                if count.saturating_mul(100) >= rate_limit.saturating_mul(THRESHOLD_PERCENT as u32)
                    && !storage::is_merchant_rate_limit_approaching_notified(env, merchant)
                {
                    storage::set_merchant_rate_limit_approaching_notified(env, merchant, true);
                    env.events().publish(
                        ("lumenflow", "merchant_limit_approaching"),
                        MerchantLimitApproachingEvent {
                            merchant: merchant.clone(),
                            limit_type: String::from_str(env, "rate_limit"),
                            current_usage: count as i128,
                            limit: rate_limit as i128,
                            threshold_percent: THRESHOLD_PERCENT as u32,
                            timestamp: env.ledger().timestamp(),
                        },
                    );
                }
            } else {
                // New window — reset the dedup flag so the notification can
                // fire again once the threshold is reached in this window.
                storage::set_merchant_rate_limit_approaching_notified(env, merchant, false);
            }
        }
    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the maximum number of merchants that may be registered (issue #1510).
    ///
    /// Caps the total merchant index size to prevent storage-exhaustion DoS
    /// attacks. Once the cap is reached, `register_merchant` and
    /// `reveal_merchant_registration` reject new registrations with
    /// [`PaymentError::MerchantLimitExceeded`].
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `cap` - New maximum merchant count. Must be > 0.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `cap` is zero.
    pub fn set_merchant_cap(env: Env, admin: Address, cap: u32) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if cap == 0 {
            return Err(PaymentError::InvalidInput);
        }
        set_max_merchants(&env, cap);
        Self::append_audit(
            &env,
            AdminActionType::SetMerchantCap,
            &admin,
            String::from_str(&env, "set_merchant_cap"),
        );
        env.events()
            .publish(("lumenflow", "merchant_cap_set"), cap);
        Ok(())
    }

    /// Set the per-merchant maximum payment amount used for approaching-limit
    /// notifications (issue #1649). Admin only.
    ///
    /// When a merchant's cumulative usage reaches 80% of this limit a
    /// `merchant_limit_approaching` event is emitted once per limit period.
    /// A value of `0` disables the notification for this merchant.
    pub fn set_merchant_max_payment_amount(
        env: Env,
        admin: Address,
        merchant: Address,
        max_amount: i128,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if max_amount < 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_merchant_max_payment_amount(&env, &merchant, max_amount);
        // Limit reconfigured — reset usage and dedup flag for the new period.
        storage::set_merchant_limit_usage(&env, &merchant, 0);
        storage::set_merchant_limit_approaching_notified(&env, &merchant, false);
        env.events().publish(
            ("lumenflow", "merchant_max_payment_amount_set"),
            (merchant, max_amount),
    /// Emergency admin entrypoint: suspend all merchant activity globally (issue #1674).
    ///
    /// Sets the global `AllMerchantsSuspended` flag so that `process_payment` and
    /// `batch_payment` reject all payments with [`PaymentError::GlobalSuspension`]
    /// until the flag is cleared via [`lift_global_suspension`].
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn suspend_all_merchants(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_all_merchants_suspended(&env, true);
        Self::append_audit(
            &env,
            AdminActionType::SuspendAllMerchants,
            &admin,
            String::from_str(&env, "suspend_all_merchants"),
        );
        env.events().publish(
            ("lumenflow", "global_suspension"),
            GlobalSuspensionEvent {
                timestamp: env.ledger().timestamp(),
                admin,
            },
        );
        Ok(())
    }

    /// Emergency admin entrypoint: lift the global merchant suspension (issue #1674).
    ///
    /// Clears the `AllMerchantsSuspended` flag so payments may resume.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn lift_global_suspension(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_all_merchants_suspended(&env, false);
        Self::append_audit(
            &env,
            AdminActionType::LiftGlobalSuspension,
            &admin,
            String::from_str(&env, "lift_global_suspension"),
        );
        env.events().publish(
            ("lumenflow", "global_suspension"),
            GlobalSuspensionEvent {
                timestamp: env.ledger().timestamp(),
                admin,
            },
        );
        Ok(())
    }

    /// Read-only getter for the global merchant suspension flag (issue #1674).
    pub fn get_all_merchants_suspended(env: Env) -> bool {
        storage::get_all_merchants_suspended(&env)
    }

    // ── Token and issuer allowlist management ─────────────────────────────────

    /// Add a Stellar token address to the contract allowlist (admin only).
    ///
    /// `issuer` — optional issuer address for the token.  When the admin has
    /// registered at least one allowed issuer via `add_allowed_issuer`, this
    /// argument is mandatory and must match a registered issuer; otherwise the
    /// call is rejected with `InvalidIssuer`.  When no issuers have been
    /// registered the argument is ignored and any valid token may be added.
    pub fn add_allowed_token(
        env: Env,
        admin: Address,
        token: Address,
        issuer: Option<Address>,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;

        // If an issuer is supplied, verify it is on the approved-issuer list.
        if let Some(ref iss) = issuer {
            if !storage::is_issuer_allowed(&env, iss) {
                return Err(PaymentError::InvalidIssuer);
            }
        }

        storage::set_token_allowed(&env, &token, true);
        Self::append_audit(&env, AdminActionType::AddAllowedToken, &admin, String::from_str(&env, ""));
        env.events().publish(("lumenflow", "token_allowed"), token);
        Ok(())
    }

    /// Remove a Stellar token address from the contract allowlist (admin only).
    ///
    /// Payments for a removed token will be rejected with `TokenNotAllowed`.
    /// Existing completed payments are not affected.
    pub fn remove_allowed_token(
        env: Env,
        admin: Address,
        token: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_token_allowed(&env, &token, false);
        Self::append_audit(&env, AdminActionType::RemoveAllowedToken, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "token_disallowed"), token);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    ///
    /// # Arguments
    /// * `page` - Zero-based page index.
    /// * `limit` - Maximum number of token addresses to return per page.
    ///
    /// # Returns
    /// A `Vec<Address>` of allowlisted token addresses for the requested page.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Register an issuer address as an approved token issuer (admin only).
    ///
    /// Once at least one issuer is registered, `add_allowed_token` validates
    /// that every new token's issuer is on this list before whitelisting.
    pub fn add_allowed_issuer(
        env: Env,
        admin: Address,
        issuer: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_issuer_allowed(&env, &issuer, true);
        Self::append_audit(&env, AdminActionType::AddAllowedIssuer, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "issuer_allowed"), issuer);
        Ok(())
    }

    /// Remove an issuer address from the approved-issuer list (admin only).
    pub fn remove_allowed_issuer(
        env: Env,
        admin: Address,
        issuer: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_issuer_allowed(&env, &issuer, false);
        Self::append_audit(&env, AdminActionType::RemoveAllowedIssuer, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "issuer_disallowed"), issuer);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the maximum number of payments a merchant may receive within one
    /// rate-limit window.  Admin only.  Default: 100.
    pub fn set_payment_rate_limit(
        env: Env,
        admin: Address,
        limit: u32,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if limit == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_payment_rate_limit(&env, limit);
        // Issue #1649: limit reconfigured — allow the approaching-limit
        // notification to fire again for the new limit.
        storage::clear_merchant_limit_approaching_flags(&env);
        Self::append_audit(&env, AdminActionType::SetPaymentRateLimit, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the duration of the rate-limit window in seconds.  Admin only.
    /// Default: 3600 (1 hour).
    pub fn set_payment_rate_window(
        env: Env,
        admin: Address,
        window_secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if window_secs == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_payment_rate_window(&env, window_secs);
        Self::append_audit(&env, AdminActionType::SetPaymentRateWindow, &admin, String::from_str(&env, ""));
        Ok(())
    }

    /// Set the per-payer payment rate limit (admin only, Issue #1613).
    ///
    /// # Arguments
    /// * `admin` - Must be the administrator.
    /// * `max_per_window` - Maximum payments a single payer may submit per window. Must be > 0.
    /// * `window_ledgers` - Window length in ledgers. Must be > 0.
    pub fn set_payer_rate_limit(
        env: Env,
        admin: Address,
        max_per_window: u32,
        window_ledgers: u32,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if max_per_window == 0 || window_ledgers == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_payer_rate_limit_max(&env, max_per_window);
        storage::set_payer_rate_limit_window(&env, window_ledgers);
        Ok(())
    }

    /// Reset a specific payer's rate limit counter (admin only, Issue #1613).
    ///
    /// Clears the counter for the payer's current window, restoring their ability
    /// to submit payments immediately.
    ///
    /// # Arguments
    /// * `admin` - Must be the administrator.
    /// * `payer` - The payer address whose counter should be reset.
    pub fn reset_payer_rate_limit(
        env: Env,
        admin: Address,
        payer: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        let window = storage::get_payer_rate_limit_window(&env);
        let window_start = (env.ledger().sequence() / window) * window;
        storage::reset_payer_rate_limit(&env, &payer, window_start);
        Ok(())
    }

    /// Add a token to the contract allowed-token list. Admin only.
    pub fn add_allowed_token(
        env: Env,
        admin: Address,
        token: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_token_allowed(&env, &token, true);
        Ok(())
    }

    /// Remove a token from the contract allowed-token list. Admin only.
    pub fn remove_allowed_token(
        env: Env,
        admin: Address,
        token: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_token_allowed(&env, &token, false);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the platform fee in basis points (e.g. 100 = 1%). Admin only.
    /// Emits a `lumenflow/config_updated` event with the old and new values.
    pub fn set_platform_fee(
        env: Env,
        admin: Address,
        fee_bps: u32,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        let old_value = storage::get_platform_fee(&env);
        storage::set_platform_fee(&env, fee_bps);
        env.events().publish(
            ("lumenflow", "config_updated"),
            (
                String::from_str(&env, "platform_fee"),
                old_value as i128,
                fee_bps as i128,
                admin,
                env.ledger().timestamp(),
            ),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the refund window in seconds. Admin only.
    /// Emits a `lumenflow/config_updated` event with the old and new values.
    pub fn set_refund_window(
        env: Env,
        admin: Address,
        window_secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        let old_value = storage::get_refund_window(&env);
        storage::set_refund_window(&env, window_secs);
        env.events().publish(
            ("lumenflow", "config_updated"),
            (
                String::from_str(&env, "refund_window"),
                old_value as i128,
                window_secs as i128,
                admin,
                env.ledger().timestamp(),
            ),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the minimum allowed refund amount. Admin only.
    /// Emits a `lumenflow/config_updated` event with the old and new values.
    pub fn set_min_refund_amount(
        env: Env,
        admin: Address,
        min_amount: i128,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        require_positive(min_amount)?;
        let old_value = storage::get_min_refund_amount(&env);
        storage::set_min_refund_amount(&env, min_amount);
        env.events().publish(
            ("lumenflow", "config_updated"),
            (
                String::from_str(&env, "min_refund_amount"),
                old_value,
                min_amount,
                admin,
                env.ledger().timestamp(),
            ),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the per-merchant minimum escrow lock period in seconds (issue #1624). Admin only.
    ///
    /// Overrides [`MIN_LOCK_SECS`] for escrows created by `merchant`. A value of
    /// `0` clears the override so the global default applies again.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn set_escrow_min_lock(
        env: Env,
        admin: Address,
        merchant: Address,
        secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_escrow_min_lock(&env, &merchant, secs);
        env.events().publish(
            ("lumenflow", "escrow_min_lock_set"),
            (merchant, secs),
        );
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the escrow expiry warning lead time in seconds (issue #1623). Admin only.
    ///
    /// Escrow queries emit an `escrow_expiry_warning` event once an escrow is
    /// within `secs` of its `unlock_at`. Defaults to [`DEFAULT_WARNING_LEAD_TIME`].
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn set_escrow_warning_lead_time(
        env: Env,
        admin: Address,
        secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_escrow_warning_lead_time(&env, secs);
        env.events()
            .publish(("lumenflow", "escrow_warning_lead_time_set"), secs);
        Ok(())
    }

    /// Return a paginated list of allowlisted token addresses (issue #1671).
    ///
    /// Read-only and requires no authentication. `page` is zero-based and
    /// `limit` is clamped to a sane maximum. When `page` is past the end of
    /// the allowlist an empty vector is returned.
    pub fn get_allowed_tokens(env: Env, page: u32, limit: u32) -> Vec<Address> {
        storage::get_allowed_tokens_page(&env, page, limit)
    }

    /// Set the multisig payment expiry duration in seconds. Admin only.
    /// Emits a `lumenflow/config_updated` event with the old and new values.
    pub fn set_multisig_expiry_duration(
        env: Env,
        admin: Address,
        duration_secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        let old_value = storage::get_multisig_expiry_duration(&env);
        storage::set_multisig_expiry_duration(&env, duration_secs);
        env.events().publish(
            ("lumenflow", "config_updated"),
            (
                String::from_str(&env, "multisig_expiry_duration"),
                old_value as i128,
                duration_secs as i128,
                admin,
                env.ledger().timestamp(),
            ),
        );
        Ok(())
    }

    // ── Merchant management ───────────────────────────────────────────────────

    /// Phase 1 of commit-reveal merchant registration (issue #614).
    ///
    /// The caller commits to a registration by submitting a SHA-256 hash of:
    ///   `merchant_address_xdr || name_xdr || nonce_bytes`
    ///
    /// The commitment expires after [`storage::COMMITMENT_TTL_LEDGERS`] ledgers
    /// (100 ledgers ≈ 8 minutes with 5-second ledgers). After expiry the caller
    /// must submit a new commitment.
    ///
    /// # Arguments
    /// * `merchant_address` - The address being registered. Must sign the call.
    /// * `commitment_hash` - SHA-256 hash of the pre-image (see above).
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantAlreadyRegistered`] — already registered.
    /// * [`PaymentError::CommitmentAlreadyExists`] — a pending commitment exists.
    pub fn commit_merchant_registration(
        env: Env,
        merchant_address: Address,
        commitment_hash: Bytes,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant_address.require_auth();

        if storage::get_merchant(&env, &merchant_address).is_some() {
            return Err(PaymentError::MerchantAlreadyRegistered);
        }
        if storage::get_merchant_commitment(&env, &merchant_address).is_some() {
            return Err(PaymentError::CommitmentAlreadyExists);
        }

        let commitment = MerchantCommitment {
            merchant_address: merchant_address.clone(),
            commitment_hash,
            committed_at_ledger: env.ledger().sequence(),
        };
        storage::set_merchant_commitment(&env, &commitment);

        env.events()
            .publish(("lumenflow", "merchant_committed"), merchant_address);
        Ok(())
    }

    /// Phase 2 of commit-reveal merchant registration (issue #614).
    ///
    /// The caller reveals the pre-image committed in [`commit_merchant_registration`].
    /// The contract recomputes the hash and checks it against the stored commitment.
    /// If valid, the merchant is registered and the pending commitment is removed.
    ///
    /// Pre-image layout (all fields XDR-encoded, concatenated):
    ///   `merchant_address_xdr || name_xdr || nonce_bytes`
    ///
    /// # Arguments
    /// * `merchant_address` - The address being registered. Must sign the call.
    /// * `name` - Non-empty display name (must match the committed value).
    /// * `description` - Merchant description.
    /// * `contact_info` - Contact details.
    /// * `category` - Business category.
    /// * `nonce` - Random bytes chosen at commit time to prevent grinding.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::CommitmentNotFound`] — no pending commitment for this address.
    /// * [`PaymentError::CommitmentExpired`] — commitment is older than 100 ledgers.
    /// * [`PaymentError::CommitmentHashMismatch`] — revealed pre-image does not match hash.
    /// * [`PaymentError::MerchantAlreadyRegistered`] — already registered.
    /// * [`PaymentError::InvalidInput`] — `name` is empty.
    pub fn reveal_merchant_registration(
        env: Env,
        merchant_address: Address,
        name: String,
        description: String,
        contact_info: String,
        category: MerchantCategory,
        nonce: Bytes,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant_address.require_auth();
        require_non_empty_string(&name)?;
        validate_merchant_category(&category)?;

        if storage::get_merchant(&env, &merchant_address).is_some() {
            return Err(PaymentError::MerchantAlreadyRegistered);
        }

        // Enforce the configurable merchant registration cap (issue #1510).
        if storage::get_merchant_count(&env) >= get_max_merchants(&env) {
            return Err(PaymentError::MerchantLimitExceeded);
        }

        let commitment = storage::get_merchant_commitment(&env, &merchant_address)
            .ok_or(PaymentError::CommitmentNotFound)?;

        // Check expiry
        let ledger_age = env
            .ledger()
            .sequence()
            .saturating_sub(commitment.committed_at_ledger);
        if ledger_age > storage::COMMITMENT_TTL_LEDGERS {
            storage::remove_merchant_commitment(&env, &merchant_address);
            return Err(PaymentError::CommitmentExpired);
        }

        // Reconstruct and verify the commitment hash
        let mut pre_image = Bytes::new(&env);
        pre_image.append(&merchant_address.clone().to_xdr(&env));
        pre_image.append(&name.clone().to_xdr(&env));
        pre_image.append(&nonce);

        let computed: Hash<32> = env.crypto().sha256(&pre_image);
        let computed_bytes: Bytes = computed.into();

        if computed_bytes != commitment.commitment_hash {
            return Err(PaymentError::CommitmentHashMismatch);
        }

        // Commitment is valid — remove it and register the merchant
        storage::remove_merchant_commitment(&env, &merchant_address);

        let merchant = Merchant {
            address: merchant_address.clone(),
            name,
            description,
            contact_info,
            category,
            active: true,
            verified: false,
            registered_at: env.ledger().timestamp(),
            total_received: 0,
            referral_count: 0,
        };

        storage::set_merchant(&env, &merchant);
        storage::add_to_merchant_list(&env, &merchant_address);

        let mut stats = storage::get_global_stats(&env);
        stats.active_merchants += 1;
        storage::set_global_stats(&env, &stats);

        env.events()
            .publish(("lumenflow", "merchant_registered"), merchant_address);
        Ok(())
    }

    /// Register a new merchant (legacy single-step path).
    ///
    /// # Arguments
    /// * `merchant_address` - The address of the merchant being registered. Must sign the call.
    /// * `name` - Non-empty display name for the merchant.
    /// * `description` - Free-text description of the merchant's business.
    /// * `contact_info` - Contact details (email, URL, etc.).
    /// * `category` - Business category from [`MerchantCategory`].
    /// * `referral_id` - Optional address of the referring merchant. When provided,
    ///   the referrer's `referral_count` is incremented and a
    ///   `lumenflow/merchant_referred` event is emitted.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantAlreadyRegistered`] — the address is already registered.
    /// * [`PaymentError::InvalidInput`] — `name` is empty.
    /// * [`PaymentError::InvalidReferral`] — `referral_id` is the same as `merchant_address`
    ///   (self-referral) or does not belong to a registered merchant.
    pub fn register_merchant(
        env: Env,
        merchant_address: Address,
        name: String,
        description: String,
        contact_info: String,
        category: MerchantCategory,
        referral_id: Option<Address>,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant_address.require_auth();
        require_non_empty_string(&name)?;
        validate_merchant_category(&category)?;

        if storage::get_merchant(&env, &merchant_address).is_some() {
            return Err(PaymentError::MerchantAlreadyRegistered);
        }

        // Enforce the configurable merchant registration cap (issue #1510).
        if storage::get_merchant_count(&env) >= get_max_merchants(&env) {
            return Err(PaymentError::MerchantLimitExceeded);
        }

        // Validate referral_id before any writes so we never commit a partial state.
        if let Some(ref ref_addr) = referral_id {
            if *ref_addr == merchant_address {
                return Err(PaymentError::InvalidReferral);
            }
            if storage::get_merchant(&env, ref_addr).is_none() {
                return Err(PaymentError::InvalidReferral);
            }
        }

        let merchant = Merchant {
            address: merchant_address.clone(),
            name,
            description,
            contact_info,
            category,
            active: true,
            verified: false,
            registered_at: env.ledger().timestamp(),
            total_received: 0,
            referral_count: 0,
        };

        storage::set_merchant(&env, &merchant);
        storage::add_to_merchant_list(&env, &merchant_address);

        let mut stats = storage::get_global_stats(&env);
        stats.active_merchants += 1;
        storage::set_global_stats(&env, &stats);

        // Update referrer's count and emit event (referral already validated above).
        if let Some(ref_addr) = referral_id {
            let mut referrer =
                storage::get_merchant(&env, &ref_addr).ok_or(PaymentError::InvalidReferral)?;
            referrer.referral_count += 1;
            storage::set_merchant(&env, &referrer);
            env.events().publish(
                ("lumenflow", "merchant_referred"),
                (merchant_address.clone(), ref_addr),
            );
        }

        env.events()
            .publish(("lumenflow", "merchant_registered"), merchant_address);
        Ok(())
    }

    /// Update merchant profile (merchant only).
    pub fn update_merchant(
        env: Env,
        merchant_address: Address,
        name: String,
        description: String,
        contact_info: String,
        category: MerchantCategory,
    ) -> Result<(), PaymentError> {
        merchant_address.require_auth();
        require_non_empty_string(&name)?;
        validate_merchant_category(&category)?;

        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;

        if !merchant.active {
            return Err(PaymentError::MerchantInactive);
        }

        merchant.name = name;
        merchant.description = description;
        merchant.contact_info = contact_info;
        merchant.category = category;

        storage::set_merchant(&env, &merchant);

        env.events()
            .publish(("lumenflow", "merchant_updated"), merchant_address);
        Ok(())
    }

    /// Self-service merchant category update (issue #1663).
    ///
    /// Merchants may change their own category, but at most once per 30 days.
    /// An admin may call this at any time (no rate limit) to override the
    /// category on behalf of a merchant.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantNotFound`] — unknown merchant.
    /// * [`PaymentError::MerchantInactive`] — merchant is deactivated.
    /// * [`PaymentError::InvalidInput`] — invalid category.
    /// * [`PaymentError::Unauthorized`] — caller is neither the merchant nor admin.
    /// * [`PaymentError::CategoryUpdateTooSoon`] — merchant self-change within 30 days.
    pub fn update_merchant_category(
        env: Env,
        caller: Address,
        merchant_address: Address,
        category: MerchantCategory,
    ) -> Result<(), PaymentError> {
        caller.require_auth();
        require_not_paused(&env)?;
        validate_merchant_category(&category)?;

        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        if !merchant.active {
            return Err(PaymentError::MerchantInactive);
        }

        let is_admin = storage::get_admin(&env) == Some(caller.clone());
        let is_merchant = caller == merchant_address;
        if !is_admin && !is_merchant {
            return Err(PaymentError::Unauthorized);
        }

        // Merchants are rate-limited to one self-service change per 30 days.
        // Admin overrides are not rate-limited.
        if is_merchant && !is_admin {
            if let Some(last) = storage::get_merchant_category_updated_at(&env, &merchant_address) {
                let now = env.ledger().timestamp();
                const CATEGORY_CHANGE_COOLDOWN_SECS: u64 = 30 * 24 * 60 * 60;
                if now.saturating_sub(last) < CATEGORY_CHANGE_COOLDOWN_SECS {
                    return Err(PaymentError::CategoryUpdateTooSoon);
                }
            }
            storage::set_merchant_category_updated_at(&env, &merchant_address, env.ledger().timestamp());
        }

        merchant.category = category.clone();
        storage::set_merchant(&env, &merchant);

        Self::append_audit(&env, AdminActionType::UpdateMerchantCategory, &caller, String::from_str(&env, ""));
        env.events().publish(
            ("lumenflow", "merchant_category_updated"),
            (merchant_address, caller),
        );
        Ok(())
    }

    /// Deactivate (suspend) a merchant (admin only).
    ///
    /// Deactivated merchants cannot receive new payments. The global active-merchant
    /// count is decremented (saturating at zero).
    ///
    /// A [`MerchantSuspensionRecord`] capturing the typed `reason`, timestamp and
    /// acting admin is persisted for audit purposes and a `lumenflow/merchant_suspended`
    /// event carrying a [`MerchantSuspendedEvent`] payload is emitted.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `merchant_address` - Address of the merchant to deactivate.
    /// * `reason` - Typed reason code for the suspension.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant_address`.
    pub fn deactivate_merchant(
        env: Env,
        admin: Address,
        merchant_address: Address,
        reason: MerchantSuspensionReason,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        merchant.active = false;
        storage::set_merchant(&env, &merchant);

        let mut stats = storage::get_global_stats(&env);
        if stats.active_merchants > 0 {
            stats.active_merchants -= 1;
        }
        storage::set_global_stats(&env, &stats);

        Self::append_audit(&env, AdminActionType::DeactivateMerchant, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "merchant_deactivated"), merchant_address);
        Ok(())
    }

    /// Self-service account deactivation (issue #1676).
    ///
    /// Allows a merchant to close their own account without admin involvement.
    /// All pending payments and locked escrows must be settled first; otherwise
    /// the call is rejected with [`PaymentError::MerchantHasPendingActivity`].
    ///
    /// On success the merchant is marked inactive (preventing new payments),
    /// the global active-merchant count is decremented, and a
    /// `lumenflow/merchant_self_deactivated` event is emitted so off-chain
    /// services can trigger GDPR data deletion.
    ///
    /// # Arguments
    /// * `merchant` - The merchant closing their account. Must sign the call.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant`.
    /// * [`PaymentError::MerchantHasPendingActivity`] — pending payments or locked escrows exist.
    pub fn deactivate_merchant_self(env: Env, merchant: Address) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant.require_auth();

        let mut record =
            storage::get_merchant(&env, &merchant).ok_or(PaymentError::MerchantNotFound)?;

        // Block deactivation while any payment is still Pending.
        let payment_ids = storage::get_merchant_payment_ids(&env, &merchant);
        for id in payment_ids.iter() {
            if let Some(payment) = storage::get_payment(&env, &id) {
                if matches!(payment.status, PaymentStatus::Pending) {
                    return Err(PaymentError::MerchantHasPendingActivity);
                }
            }
        }

        // Block deactivation while any escrow is still Locked.
        let escrow_ids = storage::get_merchant_escrow_ids(&env, &merchant);
        for id in escrow_ids.iter() {
            if let Some(escrow) = storage::get_escrow(&env, &id) {
                if matches!(escrow.status, EscrowStatus::Locked) {
                    return Err(PaymentError::MerchantHasPendingActivity);
                }
            }
        }

        record.active = false;
        storage::set_merchant(&env, &record);

        let mut stats = storage::get_global_stats(&env);
        if stats.active_merchants > 0 {
            stats.active_merchants -= 1;
        }
        storage::set_global_stats(&env, &stats);

        env.events()
            .publish(("lumenflow", "merchant_self_deactivated"), merchant);
        Ok(())
    }

    /// Return the suspension history for a merchant (read-only).
    ///
    /// # Arguments
    /// * `merchant_address` - Address of the merchant whose history is requested.
    ///
    /// # Returns
    /// A `Vec<MerchantSuspensionRecord>` (empty if the merchant was never suspended).
    pub fn get_merchant_suspension_history(
        env: Env,
        merchant_address: Address,
    ) -> Result<Vec<MerchantSuspensionRecord>, PaymentError> {
        Ok(storage::get_merchant_suspension_history(
            &env,
            &merchant_address,
        ))
    }

    /// Reactivate a merchant (admin only).
    pub fn reactivate_merchant(
        env: Env,
        admin: Address,
        merchant_address: Address,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        if merchant.active {
            return Err(PaymentError::InvalidInput);
        }
        merchant.active = true;
        storage::set_merchant(&env, &merchant);

        let mut stats = storage::get_global_stats(&env);
        stats.active_merchants += 1;
        storage::set_global_stats(&env, &stats);

        Self::append_audit(&env, AdminActionType::ReactivateMerchant, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "merchant_reactivated"), merchant_address);
        Ok(())
    }

    /// Verify a merchant (admin only).
    ///
    /// Sets the `verified` flag on the merchant profile and emits a
    /// `lumenflow/merchant_verified` event.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `merchant_address` - Address of the merchant to verify.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant_address`.
    pub fn verify_merchant(
        env: Env,
        admin: Address,
        merchant_address: Address,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        merchant.verified = true;
        storage::set_merchant(&env, &merchant);
        Self::append_audit(&env, AdminActionType::VerifyMerchant, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "merchant_verified"), merchant_address);
        Ok(())
    }

    /// Remove merchant verification (admin only).
    ///
    /// Clears the `verified` flag on the merchant profile and emits a
    /// `lumenflow/merchant_unverified` event.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `merchant_address` - Address of the merchant to unverify.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant_address`.
    pub fn unverify_merchant(
        env: Env,
        admin: Address,
        merchant_address: Address,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        let mut merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        merchant.verified = false;
        storage::set_merchant(&env, &merchant);
        Self::append_audit(&env, AdminActionType::UnverifyMerchant, &admin, String::from_str(&env, ""));
        env.events()
            .publish(("lumenflow", "merchant_unverified"), merchant_address);
        Ok(())
    }

    /// Get merchant details.
    ///
    /// # Arguments
    /// * `merchant_address` - Address of the merchant to look up.
    ///
    /// # Returns
    /// The [`Merchant`] profile on success.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantNotFound`] — no merchant is registered at `merchant_address`.
    pub fn get_merchant(env: Env, merchant_address: Address) -> Result<Merchant, PaymentError> {
        storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)
    }

    /// Check if a merchant address is already registered.
    ///
    /// # Arguments
    /// * `merchant_address` - Address to check.
    ///
    /// # Returns
    /// `true` if a merchant profile exists for `merchant_address`, `false` otherwise.
    pub fn is_registered(env: Env, merchant_address: Address) -> bool {
        storage::get_merchant(&env, &merchant_address).is_some()
    }

    /// Internal helper: reject payment creation for inactive/deactivated merchants.
    fn require_merchant_active(env: &Env, merchant: &Address) -> Result<(), PaymentError> {
        let record =
            storage::get_merchant(env, merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !record.active {
            return Err(PaymentError::MerchantInactive);
        }
        Ok(())
    }

    // ── Payment processing ────────────────────────────────────────────────────

    /// Process a payment with an ed25519 signature from the merchant's key.
    ///
    /// Transfers `amount` tokens from `payer` to `merchant_address` after verifying
    /// the merchant's ed25519 signature over the canonical payload
    /// (`network_id || contract_address_xdr || nonce_be_u64 || order_id_xdr || amount_be_i128 || timestamp_be_u64`).
    /// The `nonce` field must equal `current_merchant_nonce + 1`; on success the
    /// merchant's nonce counter is incremented, permanently invalidating any
    /// previously intercepted signature.
    ///
    /// The `timestamp` field must be within the configured signature expiry window
    /// (default 5 minutes) of the current ledger time. Signatures older than the
    /// window are rejected with [`PaymentError::SignatureExpired`].
    ///
    /// # Arguments
    /// * `payer` - Address funding the payment. Must sign the call.
    /// * `order_id` - Unique, non-empty identifier for this payment.
    /// * `merchant_address` - Registered, active merchant receiving the funds.
    /// * `token_address` - Allowed token contract address.
    /// * `amount` - Positive token amount (in the token's smallest unit).
    /// * `memo` - Optional free-text note; maximum 256 characters.
    /// * `tags` - Optional list of string tags; each tag ≤ 32 characters, max 10 tags.
    /// * `nonce` - Must equal `get_merchant_nonce(merchant_address) + 1`. Prevents replay.
    /// * `timestamp` - Unix timestamp (seconds) at which the signature was produced.
    ///   Must be within the configured expiry window of the current ledger time.
    /// * `signature` - 64-byte ed25519 signature produced by the merchant's private key.
    /// * `merchant_public_key` - 32-byte ed25519 public key corresponding to the signature.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `order_id` is empty, `memo` exceeds 256 chars,
    ///   or tags are invalid.
    /// * [`PaymentError::TokenNotAllowed`] — `token_address` is not on the allow-list.
    /// * [`PaymentError::PaymentAlreadyExists`] — a payment with `order_id` already exists.
    /// * [`PaymentError::MerchantNotFound`] — no merchant registered at `merchant_address`.
    /// * [`PaymentError::MerchantInactive`] — the merchant has been deactivated.
    /// * [`PaymentError::InvalidNonce`] — `nonce` does not equal current merchant nonce + 1.
    /// * [`PaymentError::SignatureExpired`] — the signature `timestamp` is older than the
    ///   configured expiry window.
    /// * [`PaymentError::InvalidSignature`] — the ed25519 signature verification failed.
    pub fn process_payment_with_signature(
        env: Env,
        payer: Address,
        order_id: String,
        merchant_address: Address,
        token_address: Address,
        amount: i128,
        memo: String,
        tags: Option<Vec<String>>,
        nonce: u64,
        timestamp: u64,
        signature: Bytes,
        merchant_public_key: Bytes,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();
        require_positive(amount)?;
        require_valid_id(&order_id)?;
        validate_tags(&tags)?;
        require_valid_memo(&memo)?;

        if !storage::is_token_allowed(&env, &token_address) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if storage::get_payment(&env, &order_id).is_some() {
            return Err(PaymentError::PaymentAlreadyExists);
        }

        let merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        if !merchant.active {
            return Err(PaymentError::MerchantInactive);
        }

        // Replay protection: nonce must be exactly current_merchant_nonce + 1
        let expected_nonce = storage::get_merchant_nonce(&env, &merchant_address).saturating_add(1);
        if nonce != expected_nonce {
            return Err(PaymentError::InvalidNonce);
        }

        // Timestamp expiry check (Issue #1350): reject signatures older than the window.
        let now = env.ledger().timestamp();
        let expiry_window = storage::get_signature_expiry_window(&env);
        if timestamp < now.saturating_sub(expiry_window) {
            return Err(PaymentError::SignatureExpired);
        }

        // Reject disallowed tokens (second check after nonce — keeps token check near top
        // but also guards against re-entrance between the first check and here).
        // The allow-list is the sole gate for cross-asset support: any token the
        // admin has whitelisted may be used, and the token address is bound into
        // the payment record for later refunds/escrow.
        if !storage::is_token_allowed(&env, &token_address) {
            return Err(PaymentError::TokenNotAllowed);
        }

        // Build payload: network_id || contract_address || nonce || order_id || amount || timestamp
        let mut payload = Bytes::new(&env);
        let network_id_bytes: Bytes = env.ledger().network_id().into();
        payload.append(&network_id_bytes);
        payload.append(&env.current_contract_address().to_xdr(&env));
        payload.append(&Bytes::from_slice(&env, &nonce.to_be_bytes()));
        payload.append(&order_id.clone().to_xdr(&env));
        payload.append(&Bytes::from_slice(&env, &amount.to_be_bytes()));
        payload.append(&Bytes::from_slice(&env, &timestamp.to_be_bytes()));
        verify_signature(&env, &merchant_public_key, &payload, &signature)?;

        // Issue #1592: enforce the optional per-merchant maximum payment amount.
        // This check happens before any state write or token transfer.
        if let Some(max_amount) = storage::get_merchant_payment_limit(&env, &merchant_address) {
            if amount > max_amount {
                return Err(PaymentError::ExceedsMerchantLimit);
            }
        }

        // Advance merchant nonce before any external calls (checks-effects-interactions)
        storage::increment_merchant_nonce(&env, &merchant_address);

        // Rate-limit: reject if merchant has exceeded the window limit
        let window_start = storage::current_window_start(&env);
        let current_count = storage::get_rate_limit_counter(&env, &merchant_address, window_start);
        let rate_limit = storage::get_rate_limit_per_window(&env);
        if current_count >= rate_limit {
            return Err(PaymentError::RateLimitExceeded);
        }
        storage::increment_rate_limit_counter(&env, &merchant_address, window_start);

        // Transfer tokens from payer to merchant (minus platform fee).
        // Fee module: `fee_bps` is capped at `storage::MAX_PLATFORM_FEE_BPS` by
        // `set_platform_fee`, so `platform_fee <= amount` and `merchant_amount`
        // cannot underflow. If no fee recipient is configured the fee is simply
        // not collected (merchant still receives the net amount).
        // Per-payer rate limit check (Issue #1613)
        check_payer_rate_limit(&env, &payer)?;

        // Transfer tokens from payer to merchant (minus platform fee)
        let token_client = token::Client::new(&env, &token_address);
        let fee_bps = storage::get_platform_fee_bps(&env);
        let platform_fee: i128 = if fee_bps > 0 {
            amount
                .checked_mul(fee_bps as i128)
                .and_then(|v| v.checked_div(10_000))
                .ok_or(PaymentError::Overflow)?
        } else {
            0
        };
        let merchant_amount = amount - platform_fee;

        // ── Effects: commit all state before the external token transfer ──
        let payment = PaymentOrder {
            order_id: order_id.clone(),
            merchant_address: merchant_address.clone(),
            payer: payer.clone(),
            token: token_address.clone(),
            amount,
            version: 0,
            status: PaymentStatus::Completed,
            paid_at: now,
            refunded_amount: 0,
            memo,
            tags,
            platform_fee,
        };

        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &merchant_address, &order_id)?;
        storage::add_payer_payment_id(&env, &payer, &order_id)?;

        // Update merchant total (net of fee)
        let mut m = merchant;
        m.total_received += merchant_amount;
        storage::set_merchant(&env, &m);

        // Update merchant stats
        let mut merchant_stats = storage::get_merchant_stats(&env, &merchant_address);
        merchant_stats.total_payments += 1;
        merchant_stats.total_volume = merchant_stats.total_volume.saturating_add(amount);
        storage::set_merchant_stats(&env, &merchant_address, &merchant_stats);

        // Update global stats
        let mut stats = storage::get_global_stats(&env);
        stats.total_payments += 1;
        stats.total_volume = stats.total_volume.saturating_add(amount);
        storage::set_global_stats(&env, &stats);

        // ── Interactions: transfer tokens from payer to merchant (minus platform fee) ──
        // Issue #1507: state finalized before external token transfer (CEI)
        let token_client = token::Client::new(&env, &token_address);
        token_client.transfer(&payer, &merchant_address, &merchant_amount);
        if platform_fee > 0 {
            if let Some(recipient) = storage::get_fee_recipient(&env) {
                token_client.transfer(&payer, &recipient, &platform_fee);
            }
        }

        // Check for suspicious activity (Issue #96)
        let threshold = storage::get_large_payment_threshold(&env);
        if amount >= threshold {
            env.events().publish(
                ("lumenflow", "suspicious_activity"),
                (
                    SuspiciousActivityReason::LargePayment,
                    payer.clone(),
                    amount,
                ),
            );
        }

        env.events().publish(
            ("lumenflow", "payment_processed", merchant_address.clone()),
            (order_id, payer, amount),
        );
        Ok(())
    }

    /// Process a payment using a per-payer sequential nonce for replay protection.
    ///
    /// The contract stores the next expected nonce for each payer. A payment is
    /// accepted only when the supplied `nonce` equals the stored value, after which
    /// the stored nonce is incremented. Any other value (replayed or skipped) is
    /// rejected with [`PaymentError::InvalidNonce`].
    ///
    /// # Arguments
    /// * `payer` - Address funding the payment. Must sign the call.
    /// * `order_id` - Unique order identifier.
    /// * `merchant_address` - Registered, active merchant to receive funds.
    /// * `token_address` - Allowed token contract address.
    /// * `amount` - Positive token amount in stroops.
    /// * `memo` - Payment description (max 256 chars).
    /// * `tags` - Optional payment tags.
    /// * `nonce` - Must equal the payer's current stored nonce (starts at 0).
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `order_id` is empty or tags are invalid.
    /// * [`PaymentError::TokenNotAllowed`] — `token_address` is not on the allow-list.
    /// * [`PaymentError::PaymentAlreadyExists`] — a payment with `order_id` already exists.
    /// * [`PaymentError::MerchantNotFound`] — no merchant registered at `merchant_address`.
    /// * [`PaymentError::MerchantInactive`] — the merchant has been deactivated.
    /// * [`PaymentError::InvalidNonce`] — `nonce` does not match the expected value.
    pub fn process_payment_with_nonce(
        env: Env,
        payer: Address,
        order_id: String,
        merchant_address: Address,
        token_address: Address,
        amount: i128,
        memo: String,
        tags: Option<Vec<String>>,
        nonce: u64,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();
        require_positive(amount)?;
        require_valid_id(&order_id)?;
        validate_tags(&tags)?;
        require_valid_memo(&memo)?;

        // Replay-protection: nonce must equal the stored value
        let expected = storage::get_nonce(&env, &payer);
        if nonce != expected {
            return Err(PaymentError::InvalidNonce);
        }

        if !storage::is_token_allowed(&env, &token_address) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if storage::get_payment(&env, &order_id).is_some() {
            return Err(PaymentError::PaymentAlreadyExists);
        }

        let merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        if !merchant.active {
            return Err(PaymentError::MerchantInactive);
        }

        // Issue #1592: enforce the optional per-merchant maximum payment amount.
        // This check happens before any state write or token transfer.
        if let Some(max_amount) = storage::get_merchant_payment_limit(&env, &merchant_address) {
            if amount > max_amount {
                return Err(PaymentError::ExceedsMerchantLimit);
            }
        }

        // Advance nonce before any external calls
        storage::increment_nonce(&env, &payer);

        // Transfer tokens from payer to merchant (minus platform fee).
        // Same fee semantics as `process_payment_with_signature`: `fee_bps` is
        // bounded by `storage::MAX_PLATFORM_FEE_BPS`, so the subtraction is safe.
        // Per-payer rate limit check (Issue #1613)
        check_payer_rate_limit(&env, &payer)?;

        // Transfer tokens from payer to merchant (minus platform fee)
        let token_client = token::Client::new(&env, &token_address);
        let fee_bps = storage::get_platform_fee_bps(&env);
        let platform_fee: i128 = if fee_bps > 0 {
            amount
                .checked_mul(fee_bps as i128)
                .and_then(|v| v.checked_div(10_000))
                .ok_or(PaymentError::Overflow)?
        } else {
            0
        };
        let merchant_amount = amount - platform_fee;

        // ── Effects: commit all state before the external token transfer ──
        let now = env.ledger().timestamp();
        let payment = PaymentOrder {
            order_id: order_id.clone(),
            merchant_address: merchant_address.clone(),
            payer: payer.clone(),
            token: token_address.clone(),
            amount,
            version: 0,
            status: PaymentStatus::Completed,
            paid_at: now,
            refunded_amount: 0,
            memo,
            tags,
            platform_fee,
        };

        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &merchant_address, &order_id)?;
        storage::add_payer_payment_id(&env, &payer, &order_id)?;

        // Update merchant total (net of fee, consistent with
        // `process_payment_with_signature`).
        let mut m = merchant;
        m.total_received += merchant_amount;
        storage::set_merchant(&env, &m);

        // Update merchant stats
        let mut merchant_stats = storage::get_merchant_stats(&env, &merchant_address);
        merchant_stats.total_payments += 1;
        merchant_stats.total_volume = merchant_stats.total_volume.saturating_add(amount);
        storage::set_merchant_stats(&env, &merchant_address, &merchant_stats);

        // Update global stats
        let mut stats = storage::get_global_stats(&env);
        stats.total_payments += 1;
        stats.total_volume = stats.total_volume.saturating_add(amount);
        storage::set_global_stats(&env, &stats);

        // ── Interactions: transfer tokens from payer to merchant (minus platform fee) ──
        // Issue #1507: state finalized before external token transfer (CEI)
        let token_client = token::Client::new(&env, &token_address);
        token_client.transfer(&payer, &merchant_address, &merchant_amount);
        if platform_fee > 0 {
            if let Some(recipient) = storage::get_fee_recipient(&env) {
                token_client.transfer(&payer, &recipient, &platform_fee);
            }
        }

        // Check for suspicious activity
        let threshold = storage::get_large_payment_threshold(&env);
        if amount >= threshold {
            env.events().publish(
                ("lumenflow", "suspicious_activity"),
                (
                    SuspiciousActivityReason::LargePayment,
                    payer.clone(),
                    amount,
                ),
            );
        }

        env.events().publish(
            ("lumenflow", "payment_processed", merchant_address.clone()),
            (order_id, payer, amount),
        );
        Ok(())
    }

    /// Return the current (next expected) nonce for `payer`.
    ///
    /// Payers should call this before constructing a `process_payment_with_nonce`
    /// transaction to obtain the exact nonce value the contract expects. The nonce
    /// starts at 0 for new accounts and increments by 1 on every accepted call.
    ///
    /// # Arguments
    /// * `payer` - The address whose nonce is queried.
    ///
    /// # Returns
    /// The u64 nonce value. Returns 0 if the payer has never submitted a nonce payment.
    pub fn get_payer_nonce(env: Env, payer: Address) -> u64 {
        storage::get_nonce(&env, &payer)
    }

    /// Return the current nonce for `merchant_address`.
    ///
    /// The nonce is embedded in the signature payload to prevent signature replay
    /// across different order IDs. The expected nonce for the next payment is
    /// `get_merchant_nonce(...) + 1`. Starts at 0 for newly registered merchants.
    ///
    /// # Arguments
    /// * `merchant_address` - The merchant address whose nonce is queried.
    ///
    /// # Returns
    /// The current u64 nonce value.
    pub fn get_merchant_nonce(env: Env, merchant_address: Address) -> u64 {
        storage::get_merchant_nonce(&env, &merchant_address)
    }

    /// Pay multiple merchants in one transaction. Maximum 10 items. Atomic.
    ///
    /// All items are validated and signatures verified in a first pass before any
    /// token transfer occurs. Transfers are then **grouped by `(token_address,
    /// merchant_address)` pair**: when multiple items share the same token and
    /// merchant, their amounts are summed and only **one `token.transfer` call**
    /// is made for that pair, reducing the total number of cross-contract calls
    /// from N (one per item) to M (one per unique token+merchant combination).
    ///
    /// # Arguments
    /// * `payer` - Address funding all payments. Must sign the call.
    /// * `payments` - List of up to 10 [`BatchPaymentItem`] entries, each containing
    ///   `order_id`, `merchant_address`, `token_address`, `amount`, `memo`, `tags`,
    ///   `signature`, and `merchant_public_key`.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::BatchSizeExceeded`] — more than 10 items provided.
    /// * [`PaymentError::SerializedPayloadTooLarge`] — an item's serialized payload exceeds 1 024 bytes.
    /// * [`PaymentError::InvalidAmount`] — any item has a non-positive amount.
    /// * [`PaymentError::InvalidInput`] — any item has an empty `order_id` or invalid tags.
    /// * [`PaymentError::TokenNotAllowed`] — any item's token is not on the allow-list.
    /// * [`PaymentError::PaymentAlreadyExists`] — any item's `order_id` already exists
    ///   on-chain or appears more than once within this batch.
    /// * [`PaymentError::MerchantNotFound`] — any item's merchant is not registered.
    /// * [`PaymentError::MerchantInactive`] — any item's merchant is deactivated.
    /// * [`PaymentError::InvalidSignature`] — any item's signature verification fails.
    ///
    /// # Security notes (see `docs/audit/threat-model-batch-payments.md`)
    /// * **Spoofing / Tampering** — every item's signature is verified in Phase 1
    ///   over `network_id || contract_address || order_id || amount`, binding the
    ///   signature to this contract, network and amount. Unlike
    ///   `process_payment_with_signature`, the batch payload carries **no nonce and
    ///   no timestamp**, so replay protection relies solely on the
    ///   `PaymentAlreadyExists` / `DuplicateOrderId` order-id checks.
    /// * **Cross-asset payments** — the token allow-list is enforced per item, so a
    ///   batch may legitimately mix tokens; each `(token, merchant)` group is
    ///   transferred with its own token client. A single disallowed token rejects
    ///   the whole batch atomically.
    /// * **Fee handling** — `batch_payment` does **not** apply the platform fee:
    ///   stored `PaymentOrder.platform_fee` is always `0` and the full amount is
    ///   transferred to the merchant. Fees are only charged by
    ///   `process_payment_with_signature` / `process_payment_with_nonce`.
    /// * **Repudiation** — one `payment_processed` event is emitted per item in
    ///   Phase 5, after all transfers and state writes succeed.
    pub fn batch_payment(
        env: Env,
        payer: Address,
        payments: Vec<BatchPaymentItem>,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();
        if payments.len() > MAX_BATCH_SIZE {
            return Err(PaymentError::BatchSizeExceeded);
        }

        // ── Phase 1: Validate ALL items first — fail fast before any state change ──
        //
        // We also track intra-batch duplicate order IDs with a linear scan (no_std
        // environment: no HashMap/BTreeMap available, only soroban_sdk::Vec).
        let mut seen_ids: Vec<String> = Vec::new(&env);
        for item in payments.iter() {
            require_positive(item.amount)?;
            require_valid_id(&item.order_id)?;
            validate_tags(&item.tags)?;

            // Intra-batch duplicate check (linear scan — max 10 iterations)
            // Returns DuplicateOrderId (55) rather than PaymentAlreadyExists so
            // callers can distinguish intra-batch duplicates from cross-call ones.
            for seen in seen_ids.iter() {
                if seen == item.order_id {
                    return Err(PaymentError::DuplicateOrderId);
                }
            }
            seen_ids.push_back(item.order_id.clone());

            // Whitelist check: each item's token_address must be in the allowed list.
            // If any item uses a disallowed token the entire batch is rejected atomically
            // (no partial payments are made). One storage read per item; callers can
            // reduce cost by grouping items that share the same token.
            if !storage::is_token_allowed(&env, &item.token_address) {
                return Err(PaymentError::TokenNotAllowed);
            }

            if storage::get_payment(&env, &item.order_id).is_some() {
                return Err(PaymentError::PaymentAlreadyExists);
            }

            let merchant = storage::get_merchant(&env, &item.merchant_address)
                .ok_or(PaymentError::MerchantNotFound)?;
            if !merchant.active {
                return Err(PaymentError::MerchantInactive);
            }

            // Rate-limit check per merchant. NOTE: the counter is incremented here,
            // in the validation pass, so a batch that later fails (e.g. on a bad
            // signature) still consumes rate-limit budget for the merchants already
            // visited. This is intentional (fail-closed against probing) and is
            // documented in the threat model under Denial of Service.
            let window_start = storage::current_window_start(&env);
            let current_count =
                storage::get_rate_limit_counter(&env, &item.merchant_address, window_start);
            let rate_limit = storage::get_rate_limit_per_window(&env);
            if current_count >= rate_limit {
                return Err(PaymentError::RateLimitExceeded);
            }
            storage::increment_rate_limit_counter(&env, &item.merchant_address, window_start);

            // Build payload: network_id + contract address + order_id + amount.
            // The payload is deliberately nonce-free and timestamp-free; replay is
            // prevented by the order-id uniqueness checks above, not by the signature.
            // Per-payer rate limit check (Issue #1613)
            check_payer_rate_limit(&env, &payer)?;

            // Build payload: network_id + contract address + order_id + amount
            let mut payload = Bytes::new(&env);
            let network_id_bytes: Bytes = env.ledger().network_id().into();
            payload.append(&network_id_bytes);
            payload.append(&env.current_contract_address().to_xdr(&env));
            payload.append(&item.order_id.clone().to_xdr(&env));
            payload.append(&Bytes::from_slice(&env, &item.amount.to_be_bytes()));

            // Guard against excessively large serialized payloads
            if payload.len() > MAX_SERIALIZED_PAYLOAD_BYTES {
                return Err(PaymentError::SerializedPayloadTooLarge);
            }

            verify_signature(&env, &item.merchant_public_key, &payload, &item.signature)?;
        }

        // ── Phase 2: Group amounts by (token_address, merchant_address) ──
        //
        // We use a Vec of (token, merchant, total_amount) tuples and a linear scan
        // to accumulate sums.  With at most 10 items this is O(n²) in the worst
        // case but n ≤ 10, so it is effectively constant and avoids any std
        // collection type.
        //
        // Each entry is (token_address, merchant_address, grouped_total).
        let mut groups: Vec<(Address, Address, i128)> = Vec::new(&env);

        for item in payments.iter() {
            let mut found = false;
            // Rebuild a new vec accumulating updated entries — soroban_sdk::Vec
            // does not support in-place mutation of interior values.
            let mut updated_groups: Vec<(Address, Address, i128)> = Vec::new(&env);
            for (tok, merch, total) in groups.iter() {
                if tok == item.token_address && merch == item.merchant_address {
                    updated_groups.push_back((tok, merch, total + item.amount));
                    found = true;
                } else {
                    updated_groups.push_back((tok, merch, total));
                }
            }
            if !found {
                updated_groups.push_back((
                    item.token_address.clone(),
                    item.merchant_address.clone(),
                    item.amount,
                ));
            }
            groups = updated_groups;
        }

        // ── Phase 3: Execute one token.transfer per unique (token, merchant) group ──
        //
        // Cross-asset batches are supported: each group carries its own token
        // address, so a single batch may pay different merchants in different
        // allow-listed tokens. No platform fee is deducted here — the full
        // grouped amount is transferred (see the security notes on `batch_payment`).
        for (tok, merch, grouped_total) in groups.iter() {
            let token_client = token::Client::new(&env, &tok);
            token_client.transfer(&payer, &merch, &grouped_total);
        }

        // ── Phase 4: Store payment records and update stats for all items ──
        let now = env.ledger().timestamp();
        let mut global_stats = storage::get_global_stats(&env);

        for item in payments.iter() {
            let payment = PaymentOrder {
                order_id: item.order_id.clone(),
                merchant_address: item.merchant_address.clone(),
                payer: payer.clone(),
                token: item.token_address.clone(),
                amount: item.amount,
                version: 0,
                status: PaymentStatus::Completed,
                paid_at: now,
                refunded_amount: 0,
                memo: item.memo.clone(),
                tags: item.tags.clone(),
                // Batch payments do not charge the platform fee; the fee module
                // only applies to process_payment_with_signature / _with_nonce.
                platform_fee: 0,
            };

            storage::set_payment(&env, &payment);
            storage::add_merchant_payment_id(&env, &item.merchant_address, &item.order_id)?;
            storage::add_payer_payment_id(&env, &payer, &item.order_id)?;

            // Update merchant total_received
            if let Some(mut m) = storage::get_merchant(&env, &item.merchant_address) {
                m.total_received += item.amount;
                storage::set_merchant(&env, &m);
            }

            // Update per-merchant stats
            let mut merchant_stats = storage::get_merchant_stats(&env, &item.merchant_address);
            merchant_stats.total_payments += 1;
            merchant_stats.total_volume = merchant_stats.total_volume.saturating_add(item.amount);
            storage::set_merchant_stats(&env, &item.merchant_address, &merchant_stats);

            // Accumulate into a single global stats update (written once after the loop)
            global_stats.total_payments += 1;
            global_stats.total_volume = global_stats.total_volume.saturating_add(item.amount);
        }

        // Write the accumulated global stats once
        storage::set_global_stats(&env, &global_stats);

        // ── Phase 4: Execute one token.transfer per unique (token, merchant) group ──
        // Issue #1507: state finalized before external token transfer (CEI)
        for (tok, merch, grouped_total) in groups.iter() {
            let token_client = token::Client::new(&env, &tok);
            token_client.transfer(&payer, &merch, &grouped_total);
        }

        // ── Phase 5: Emit per-item payment_processed events ──
        for item in payments.iter() {
            env.events().publish(
                (
                    "lumenflow",
                    "payment_processed",
                    item.merchant_address.clone(),
                ),
                (item.order_id, payer.clone(), item.amount),
            );
        }

        // ── Phase 6: Emit batch_payment_completed diagnostic event ──
        env.events().publish(
            ("lumenflow", "batch_payment_completed_diagnostic"),
            BatchPaymentCompletedDiagnostic {
                batch_size: payments.len(),
                ledger_sequence_delta: ledger_sequence_delta(&env, start_ledger),
            },
        );

        Ok(())
    }

    /// Cancel a pending payment request. Payer only.
    ///
    /// Allows the payer to self-cancel a payment that is still in `Pending`
    /// state before the merchant processes it.
    ///
    /// # Arguments
    /// * `order_id` - The unique order identifier of the pending payment.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    /// * [`PaymentError::AlreadyProcessed`] — payment status is not `Pending`.
    pub fn cancel_pending_payment(env: Env, order_id: String) -> Result<(), PaymentError> {
        let mut payment =
            storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        payment.payer.require_auth();

        if payment.status != PaymentStatus::Pending {
            return Err(PaymentError::AlreadyProcessed);
        }

        payment.status = PaymentStatus::Cancelled;
        storage::set_payment(&env, &payment);

        env.events().publish(
            ("lumenflow", "payment_cancelled_by_payer"),
            PaymentCancelledByPayerEvent {
                order_id,
                payer: payment.payer,
            },
        );
        Ok(())
    }

    /// Get a single payment by order ID. Caller must be payer, merchant, or admin.
    ///
    /// # Arguments
    /// * `caller` - Address requesting the payment. Must sign the call.
    /// * `order_id` - The unique order identifier to look up.
    ///
    /// # Returns
    /// The [`PaymentOrder`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the payer, merchant, or admin.
    pub fn get_payment_by_id(
        env: Env,
        caller: Address,
        order_id: String,
    ) -> Result<PaymentOrder, PaymentError> {
        caller.require_auth();
        let payment = storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if !is_admin && caller != payment.payer && caller != payment.merchant_address {
            return Err(PaymentError::Unauthorized);
        }
        Ok(payment)
    }

    /// Get a public summary of a payment by order ID. No auth required.
    ///
    /// This is a read-only entrypoint intended for third-party explorers and
    /// dashboards: it performs no `require_auth` call, so it can be invoked
    /// without a payer or merchant wallet signature.
    ///
    /// The returned [`PaymentSummary`] deliberately omits sensitive fields such
    /// as the payer address; it contains only `order_id`, `merchant`, `amount`,
    /// `status`, and `created_at`.
    ///
    /// # Arguments
    /// * `order_id` - The unique order identifier to look up.
    ///
    /// # Returns
    /// The public [`PaymentSummary`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    pub fn get_payment_summary(env: Env, order_id: String) -> Result<PaymentSummary, PaymentError> {
        let payment = storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        Ok(PaymentSummary {
            order_id: payment.order_id,
            merchant: payment.merchant_address,
            amount: payment.amount,
            status: payment.status,
            created_at: payment.paid_at,
        })
    }

    /// Update payment status after a partial refund.
    ///
    /// Sets `refunded_amount` and transitions the payment status to
    /// [`PaymentStatus::PartiallyRefunded`] or [`PaymentStatus::FullyRefunded`].
    ///
    /// # Arguments
    /// * `caller` - Must be the admin or the payment's merchant. Must sign the call.
    /// * `order_id` - The order to update.
    /// * `refunded_amount` - Cumulative refunded amount so far.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the admin or the payment's merchant.
    pub fn update_payment_status(
        env: Env,
        caller: Address,
        order_id: String,
        refunded_amount: i128,
        expected_version: Option<u32>,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        let mut payment =
            storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        require_admin_or(&env, &caller, &payment.merchant_address.clone())?;

        // Optimistic concurrency check
        if let Some(ev) = expected_version {
            if payment.version != ev {
                return Err(PaymentError::VersionMismatch);
            }
        }

        payment.refunded_amount = refunded_amount;
        payment.version = payment.version.saturating_add(1);
        payment.status = if refunded_amount >= payment.amount {
            PaymentStatus::FullyRefunded
        } else {
            PaymentStatus::PartiallyRefunded
        };
        let original_amount = payment.amount;
        storage::set_payment(&env, &payment);
        env.events().publish(
            ("lumenflow", "payment_status_updated"),
            PaymentStatusUpdatedEvent {
                order_id,
                status: payment.status,
                refunded_amount: payment.refunded_amount,
                original_amount,
            },
        );
        Ok(())
    }

    /// Archive (remove) a payment record. Admin only.
    ///
    /// Removes the payment from storage and from the merchant and payer index lists,
    /// then emits a `lumenflow/payment_archived` event.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `order_id` - The order to archive.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    pub fn archive_payment_record(
        env: Env,
        admin: Address,
        order_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        if storage::get_payment(&env, &order_id).is_none() {
            return Err(PaymentError::PaymentNotFound);
        }
        storage::remove_payment(&env, &order_id);
        env.events()
            .publish(("lumenflow", "payment_archived"), order_id.clone());
        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "archive_payment_record"),
                admin,
                order_id,
            ),
        );
        Ok(())
    }

    /// Remove payments older than the cleanup period. Admin only.
    ///
    /// Iterates all merchant payment indexes and deletes any payment whose `paid_at`
    /// timestamp is older than `now - cleanup_period`. Also removes the payment from
    /// the corresponding payer index.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    ///
    /// # Returns
    /// A [`CleanupResult`] with the number of records removed and a `has_more` flag.
    ///
    /// # Arguments
    /// * `admin`      - Must be the configured administrator address.
    /// * `batch_size` - Optional limit on how many records to remove per call.
    ///   When `None` the function uses a default cap of `100` to stay within
    ///   Soroban instruction limits. The accepted range is `1..=100`; values
    ///   outside this range are clamped to the nearest bound.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn cleanup_expired_payments(
        env: Env,
        admin: Address,
        batch_size: Option<u32>,
    ) -> Result<CleanupResult, PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        let cutoff = env
            .ledger()
            .timestamp()
            .saturating_sub(storage::get_cleanup_period(&env));

        let merchant_list = storage::get_merchant_list(&env);
        let mut cleaned: u32 = 0;
        let mut has_more: bool = false;

        'outer: for merchant_addr in merchant_list.iter() {
            let ids = storage::get_merchant_payment_ids(&env, &merchant_addr);
            for id in ids.iter() {
                if let Some(p) = storage::get_payment(&env, &id) {
                    if p.paid_at < cutoff {
                        // Remove all refund records linked to this payment
                        let refund_ids = storage::get_order_refund_ids(&env, &id);
                        for rid in refund_ids.iter() {
                            storage::remove_refund(&env, &rid);
                        }
                        storage::remove_order_refund_index(&env, &id);

                        storage::remove_payment(&env, &id);
                        cleaned += 1;
                    }
                }
            }
        }

        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "cleanup_expired_payments"),
                admin,
                removed,
            ),
        );
        Ok(removed)
    }

    /// Set how long (seconds) completed/rejected refund records are retained.
    /// Admin only.
    pub fn set_refund_retention_period(
        env: Env,
        admin: Address,
        period: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_refund_retention_period(&env, period);
        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "set_refund_retention_period"),
                admin,
                period,
            ),
        );
        Ok(())
    }

    /// Purge completed or rejected refund records older than the refund
    /// retention period. Admin only. Returns the number of records removed.
    pub fn cleanup_expired_refunds(env: Env, admin: Address) -> Result<u32, PaymentError> {
        require_admin(&env, &admin)?;
        let cutoff = env
            .ledger()
            .timestamp()
            .saturating_sub(storage::get_refund_retention_period(&env));

        let merchant_list = storage::get_merchant_list(&env);
        let mut removed: u32 = 0;

        for merchant_addr in merchant_list.iter() {
            let payment_ids = storage::get_merchant_payment_ids(&env, &merchant_addr);
            for pid in payment_ids.iter() {
                let refund_ids = storage::get_order_refund_ids(&env, &pid);
                for rid in refund_ids.iter() {
                    if let Some(r) = storage::get_refund(&env, &rid) {
                        let is_terminal =
                            matches!(r.status, RefundStatus::Completed | RefundStatus::Rejected);
                        if is_terminal && r.created_at < cutoff {
                            storage::remove_refund(&env, &rid);
                            removed += 1;
                        }
                    }
                }
            }
        }

        env.events().publish(
            ("lumenflow", "admin_action"),
            (
                String::from_str(&env, "cleanup_expired_refunds"),
                admin,
                removed,
            ),
        );
        Ok(removed)
    }

    // ── Payment history queries ───────────────────────────────────────────────

    /// Paginated payment history for a merchant.
    ///
    /// Returns a page of payments received by `merchant`, optionally filtered and sorted.
    /// Pagination is cursor-based: pass the `next_cursor` from the previous page to
    /// retrieve the next one.
    ///
    /// # Arguments
    /// * `merchant` - Merchant address. Must sign the call.
    /// * `cursor` - Optional `order_id` to start after (exclusive). `None` starts from
    ///   the beginning.
    /// * `limit` - Number of results per page; must be between 1 and 100 inclusive.
    /// * `filter` - Optional [`PaymentFilter`] to restrict results by date, amount,
    ///   token, status, or tag.
    /// * `sort_field` - [`SortField::Date`] or [`SortField::Amount`].
    /// * `sort_order` - [`SortOrder::Ascending`] or [`SortOrder::Descending`].
    ///
    /// # Returns
    /// A [`PaymentPage`] containing the matching payments, a `next_cursor` if more
    /// results exist, and the total count of matching payments.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidInput`] — `limit` is 0 or exceeds 100.
    pub fn get_merchant_payment_history(
        env: Env,
        merchant: Address,
        cursor: Option<String>,
        limit: u32,
        filter: Option<PaymentFilter>,
        sort_field: SortField,
        sort_order: SortOrder,
    ) -> Result<PaymentPage, PaymentError> {
        merchant.require_auth();
        require_valid_limit(limit)?;

        let ids = storage::get_merchant_payment_ids(&env, &merchant);
        Self::build_page(&env, ids, cursor, limit, filter, sort_field, sort_order)
    }

    /// Paginated payment history for a payer.
    ///
    /// Returns a page of payments made by `payer`, optionally filtered and sorted.
    /// Pagination is cursor-based: pass the `next_cursor` from the previous page to
    /// retrieve the next one.
    ///
    /// # Arguments
    /// * `payer` - Payer address. Must sign the call.
    /// * `cursor` - Optional `order_id` to start after (exclusive). `None` starts from
    ///   the beginning.
    /// * `limit` - Number of results per page; must be between 1 and 100 inclusive.
    /// * `filter` - Optional [`PaymentFilter`] to restrict results by date, amount,
    ///   token, status, or tag.
    /// * `sort_field` - [`SortField::Date`] or [`SortField::Amount`].
    /// * `sort_order` - [`SortOrder::Ascending`] or [`SortOrder::Descending`].
    ///
    /// # Returns
    /// A [`PaymentPage`] containing the matching payments, a `next_cursor` if more
    /// results exist, and the total count of matching payments.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidInput`] — `limit` is 0 or exceeds 100.
    pub fn get_payer_payment_history(
        env: Env,
        payer: Address,
        cursor: Option<String>,
        limit: u32,
        filter: Option<PaymentFilter>,
        sort_field: SortField,
        sort_order: SortOrder,
    ) -> Result<PaymentPage, PaymentError> {
        payer.require_auth();
        require_valid_limit(limit)?;

        let ids = storage::get_payer_payment_ids(&env, &payer);
        Self::build_page(&env, ids, cursor, limit, filter, sort_field, sort_order)
    }

    /// Global payment statistics. Admin only.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address.
    /// * `_date_start` - Reserved for future date-range filtering (currently unused).
    /// * `_date_end` - Reserved for future date-range filtering (currently unused).
    ///
    /// # Returns
    /// A [`GlobalStats`] snapshot with `total_payments`, `total_volume`,
    /// `total_refunds`, `total_refund_volume`, and `active_merchants`.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn get_global_payment_stats(
        env: Env,
        admin: Address,
        date_start: Option<u64>,
        date_end: Option<u64>,
    ) -> Result<GlobalStats, PaymentError> {
        require_admin_rate_limited(&env, &admin)?;

        // Validate bounds when both are present.
        if let (Some(start), Some(end)) = (date_start, date_end) {
            if start > end {
                return Err(PaymentError::InvalidInput);
            }
        }

        // No filter → return cached all-time stats (fast path).
        if date_start.is_none() && date_end.is_none() {
            return Ok(storage::get_global_stats(&env));
        }

        // Filtered path: iterate every payment and aggregate within the window.
        let mut stats = GlobalStats {
            total_payments: 0,
            total_volume: 0,
            total_refunds: 0,
            total_refund_volume: 0,
            active_merchants: storage::get_global_stats(&env).active_merchants,
        };

        for merchant_addr in storage::get_merchant_list(&env).iter() {
            for order_id in storage::get_merchant_payment_ids(&env, &merchant_addr).iter() {
                if let Some(payment) = storage::get_payment(&env, &order_id) {
                    let ts = payment.paid_at;
                    if date_start.map_or(true, |s| ts >= s) && date_end.map_or(true, |e| ts <= e) {
                        stats.total_payments += 1;
                        stats.total_volume = stats.total_volume.saturating_add(payment.amount);
                        if payment.refunded_amount > 0 {
                            stats.total_refunds += 1;
                            stats.total_refund_volume = stats
                                .total_refund_volume
                                .saturating_add(payment.refunded_amount);
                        }
                    }
                }
            }
        }

        Ok(stats)
    }

    /// Returns global statistics. The optional `page_size` and `cursor` parameters
    /// are reserved for future sharding support (Issue #1612); they are accepted but
    /// ignored while the stats fit within a single storage entry.
    ///
    /// # Arguments
    /// * `page_size` - Reserved. Pass `None`.
    /// * `cursor` - Reserved. Pass `None`.
    pub fn get_global_stats_page(
        env: Env,
        _page_size: Option<u32>,
        _cursor: Option<u32>,
    ) -> Result<GlobalStats, PaymentError> {
        Ok(storage::get_global_stats(&env))
    }

    /// Get payment statistics for a specific merchant.
    pub fn get_merchant_stats(env: Env, merchant: Address) -> Result<MerchantStats, PaymentError> {
        merchant.require_auth();
        Ok(storage::get_merchant_stats(&env, &merchant))
    }

    /// Returns the current payment-ID index count for `address`, as either a
    /// merchant or a payer — whichever is higher, since each index independently
    /// enforces `storage::MAX_PAYMENT_IDS_PER_ACCOUNT`.
    pub fn get_account_payment_count(env: Env, address: Address) -> u32 {
        storage::get_merchant_payment_count(&env, &address)
            .max(storage::get_payer_payment_count(&env, &address))
    }

    // ── Refunds ───────────────────────────────────────────────────────────────

    /// Initiate a refund request.
    ///
    /// Creates a [`RefundRecord`] in `Pending` state. The refund must subsequently be
    /// approved by the merchant or admin before it can be executed.
    ///
    /// # Arguments
    /// * `caller` - Must be the payer or merchant of the original payment. Must sign.
    /// * `refund_id` - Unique, non-empty identifier for this refund request.
    /// * `order_id` - The order being refunded.
    /// * `amount` - Positive amount to refund; cumulative refunded amount must not
    ///   exceed the original payment amount.
    /// * `reason` - Human-readable reason; maximum 256 characters.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `refund_id` is empty or `reason` exceeds 256 chars.
    /// * [`PaymentError::RefundAlreadyExists`] — a refund with `refund_id` already exists.
    /// * [`PaymentError::PaymentNotFound`] — no payment exists with `order_id`.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the payer or merchant.
    /// * [`PaymentError::RefundWindowExpired`] — more than 30 days have passed since payment.
    /// * [`PaymentError::RefundExceedsOriginal`] — cumulative refund would exceed the
    ///   original payment amount.
    /// * [`PaymentError::RefundLimitExceeded`] — the per-order refund limit has been reached.
    pub fn initiate_refund(
        env: Env,
        caller: Address,
        refund_id: String,
        order_id: String,
        amount: i128,
        reason: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();
        require_positive(amount)?;
        require_min_refund_amount(&env, amount)?;
        require_valid_id(&refund_id)?;

        if storage::get_refund(&env, &refund_id).is_some() {
            return Err(PaymentError::RefundAlreadyExists);
        }

        let payment = storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        let existing_refund_ids = storage::get_order_refund_ids(&env, &order_id);
        if existing_refund_ids.len() as usize >= MAX_REFUNDS_PER_PAYMENT {
            return Err(PaymentError::RefundLimitExceeded);
        }

        // Only payer or merchant may initiate
        if caller != payment.payer && caller != payment.merchant_address {
            return Err(PaymentError::Unauthorized);
        }

        // Refund window check
        let now = env.ledger().timestamp();
        let refund_window = storage::get_refund_window(&env);
        if now > payment.paid_at + refund_window {
            return Err(PaymentError::RefundWindowExpired);
        }

        // Amount check
        if payment.refunded_amount + amount > payment.amount {
            return Err(PaymentError::RefundExceedsOriginal);
        }

        // Minimum refund amount check
        let min_refund = storage::get_min_refund_amount(&env);
        if min_refund > 0 && amount < min_refund {
            return Err(PaymentError::RefundBelowMinimum);
        }

        let mut status_history: Vec<RefundStatusHistoryEntry> = Vec::new(&env);
        status_history.push_back(RefundStatusHistoryEntry {
            from_status: RefundStatus::Pending,
            to_status: RefundStatus::Pending,
            timestamp: now,
            actor: caller.clone(),
        });
        let refund = RefundRecord {
            refund_id: refund_id.clone(),
            order_id: order_id.clone(),
            initiator: caller,
            amount,
            reason,
            status: RefundStatus::Pending,
            created_at: now,
            payment_created_at: Some(payment.paid_at),
            status_history,
        };
        storage::set_refund(&env, &refund);
        storage::add_order_refund_id(&env, &order_id, &refund_id);

        env.events().publish(
            (
                "lumenflow",
                "refund_initiated",
                payment.merchant_address.clone(),
            ),
            (refund_id.clone(), order_id.clone()),
        );
        Ok(())
    }

    /// List all refunds for an order. Caller must be payer, merchant, or admin.
    pub fn get_refunds_for_order(
        env: Env,
        caller: Address,
        order_id: String,
    ) -> Result<Vec<RefundRecord>, PaymentError> {
        caller.require_auth();
        let payment = storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if !is_admin && caller != payment.payer && caller != payment.merchant_address {
            return Err(PaymentError::Unauthorized);
        }

        let refund_ids = storage::get_order_refund_ids(&env, &order_id);
        let mut refunds: Vec<RefundRecord> = Vec::new(&env);
        for id in refund_ids.iter() {
            if let Some(refund) = storage::get_refund(&env, &id) {
                refunds.push_back(refund);
            }
        }
        Ok(refunds)
    }

    /// Approve a refund. Merchant or admin only.
    ///
    /// Transitions the refund from `Pending` to `Approved`. The refund can then be
    /// executed by the merchant via [`execute_refund`].
    ///
    /// # Arguments
    /// * `caller` - Must be the payment's merchant or the admin. Must sign the call.
    /// * `refund_id` - The refund to approve.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::RefundNotFound`] — no refund exists with `refund_id`.
    /// * [`PaymentError::PaymentNotFound`] — the associated payment no longer exists.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the merchant or admin.
    /// * [`PaymentError::RefundAlreadyCompleted`] — the refund is not in `Pending` state.
    pub fn approve_refund(
        env: Env,
        caller: Address,
        refund_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        let refund = storage::get_refund(&env, &refund_id).ok_or(PaymentError::RefundNotFound)?;
        let payment =
            storage::get_payment(&env, &refund.order_id).ok_or(PaymentError::PaymentNotFound)?;

        require_admin_or(&env, &caller, &payment.merchant_address)?;

        if !matches!(refund.status, RefundStatus::Pending) {
            return Err(PaymentError::RefundAlreadyCompleted);
        }

        let mut r = refund;
        let from_status = r.status.clone();
        r.status = RefundStatus::Approved;
        let mut history = r.status_history.clone();
        history.push_back(RefundStatusHistoryEntry {
            from_status,
            to_status: RefundStatus::Approved,
            timestamp: env.ledger().timestamp(),
            actor: caller.clone(),
        });
        r.status_history = history;
        storage::set_refund(&env, &r);

        env.events().publish(
            (
                "lumenflow",
                "refund_approved",
                payment.merchant_address.clone(),
            ),
            (refund_id.clone(), r.order_id.clone()),
        );
        Ok(())
    }

    /// Reject a refund. Merchant or admin only.
    pub fn reject_refund(env: Env, caller: Address, refund_id: String) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        let refund = storage::get_refund(&env, &refund_id).ok_or(PaymentError::RefundNotFound)?;
        let payment =
            storage::get_payment(&env, &refund.order_id).ok_or(PaymentError::PaymentNotFound)?;

        require_admin_or(&env, &caller, &payment.merchant_address)?;

        if !matches!(refund.status, RefundStatus::Pending) {
            return Err(PaymentError::RefundAlreadyCompleted);
        }

        let mut r = refund;
        let from_status = r.status.clone();
        r.status = RefundStatus::Rejected;
        let mut history = r.status_history.clone();
        history.push_back(RefundStatusHistoryEntry {
            from_status,
            to_status: RefundStatus::Rejected,
            timestamp: env.ledger().timestamp(),
            actor: caller.clone(),
        });
        r.status_history = history;
        storage::set_refund(&env, &r);

        env.events().publish(
            (
                "lumenflow",
                "refund_rejected",
                payment.merchant_address.clone(),
            ),
            (refund_id.clone(), r.order_id.clone()),
        );
        Ok(())
    }

    /// Execute an approved refund — transfers tokens from merchant to payer.
    ///
    /// The merchant must authorise the token transfer. On success the refund status
    /// transitions to `Completed`, the payment's `refunded_amount` is updated, and
    /// global refund statistics are incremented.
    ///
    /// # Arguments
    /// * `refund_id` - The refund to execute. Must be in `Approved` state.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::RefundNotFound`] — no refund exists with `refund_id`.
    /// * [`PaymentError::RefundNotApproved`] — the refund is not in `Approved` state.
    /// * [`PaymentError::PaymentNotFound`] — the associated payment no longer exists.
    pub fn execute_refund(env: Env, refund_id: String) -> Result<(), PaymentError> {
        let start_ledger = env.ledger().sequence();
        require_not_paused(&env)?;
        let refund = storage::get_refund(&env, &refund_id).ok_or(PaymentError::RefundNotFound)?;

        if !matches!(refund.status, RefundStatus::Approved) {
            return Err(PaymentError::RefundNotApproved);
        }

        let mut payment =
            storage::get_payment(&env, &refund.order_id).ok_or(PaymentError::PaymentNotFound)?;

        // Merchant must authorise the transfer
        payment.merchant_address.require_auth();

        // Effects: update all internal state before external interaction (checks-effects-interactions)
        let refund_amount = refund.amount;

        payment.refunded_amount += refund_amount;
        payment.status = if payment.refunded_amount >= payment.amount {
            PaymentStatus::FullyRefunded
        } else {
            PaymentStatus::PartiallyRefunded
        };
        payment.version += 1;
        storage::set_payment(&env, &payment);

        let mut r = refund;
        let from_status = r.status.clone();
        r.status = RefundStatus::Completed;
        let mut history = r.status_history.clone();
        history.push_back(RefundStatusHistoryEntry {
            from_status,
            to_status: RefundStatus::Completed,
            timestamp: env.ledger().timestamp(),
            actor: payment.merchant_address.clone(),
        });
        r.status_history = history;
        storage::set_refund(&env, &r);

        // Update merchant stats (issue #1651): total_refunded / refund_count
        let mut merchant_stats = storage::get_merchant_stats(&env, &payment.merchant_address);
        merchant_stats.total_refunds += 1;
        merchant_stats.total_refund_volume =
            merchant_stats.total_refund_volume.saturating_add(r.amount);
        merchant_stats.total_refunded = merchant_stats
            .total_refunded
            .saturating_add(refund_amount);
        merchant_stats.refund_count = merchant_stats.refund_count.saturating_add(1);
        storage::set_merchant_stats(&env, &payment.merchant_address, &merchant_stats);

        let mut stats = storage::get_global_stats(&env);
        stats.total_refunds += 1;
        stats.total_refund_volume = stats.total_refund_volume.saturating_add(refund_amount);
        storage::set_global_stats(&env, &stats);

        // Interaction: external token transfer happens after all state changes
        let token_client = token::Client::new(&env, &payment.token);
        token_client.transfer(&payment.merchant_address, &payment.payer, &refund_amount);

        env.events().publish(
            (
                "lumenflow",
                "refund_executed",
                payment.merchant_address.clone(),
            ),
            (refund_id, r.order_id.clone()),
        );

        // Diagnostic event for off-chain observability (issue #1589).
        env.events().publish(
            ("lumenflow", "refund_issued_diagnostic"),
            RefundIssuedDiagnostic {
                amount: refund_amount,
                ledger_sequence_delta: ledger_sequence_delta(&env, start_ledger),
            },
        );
        Ok(())
    }

    /// Get refund status.
    ///
    /// Access is restricted to the payer, the payment's merchant, or the admin.
    ///
    /// # Arguments
    /// * `caller` - Address of the requester. Must be the payer, merchant, or admin.
    /// * `refund_id` - The refund identifier to look up.
    ///
    /// # Returns
    /// The [`RefundRecord`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::RefundNotFound`] — no refund exists with `refund_id`.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the payer, merchant, or admin.
    pub fn get_refund(
        env: Env,
        caller: Address,
        refund_id: String,
    ) -> Result<RefundRecord, PaymentError> {
        caller.require_auth();
        let refund = storage::get_refund(&env, &refund_id).ok_or(PaymentError::RefundNotFound)?;
        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if !is_admin {
            // Verify caller is the initiator of the refund or can access the payment
            if caller != refund.initiator {
                // Fall back to checking payment roles
                if let Some(payment) = storage::get_payment(&env, &refund.order_id) {
                    if caller != payment.payer && caller != payment.merchant_address {
                        return Err(PaymentError::Unauthorized);
                    }
                } else {
                    // Payment archived — only the refund initiator or admin may access
                    return Err(PaymentError::Unauthorized);
                }
            }
        }
        Ok(refund)
    }

    // ── Dispute resolution ────────────────────────────────────────────────────

    /// Raise a dispute against a rejected refund (payer only).
    ///
    /// Creates a [`DisputeRecord`] in `Open` state linked to the rejected refund.
    /// The dispute can be resolved by an admin via [`resolve_dispute`].
    ///
    /// # Arguments
    /// * `caller` - Must be the payer of the original payment. Must sign the call.
    /// * `dispute_id` - Unique, non-empty identifier for this dispute (max 64 chars).
    /// * `refund_id` - The refund that was rejected and is being disputed.
    /// * `reason` - Human-readable reason for the dispute; maximum 256 characters.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidInput`] — `dispute_id` empty/too long or `reason` > 256 chars.
    /// * [`PaymentError::DisputeAlreadyExists`] — a dispute with `dispute_id` already exists.
    /// * [`PaymentError::RefundNotFound`] — no refund exists with `refund_id`.
    /// * [`PaymentError::DisputeRefundNotRejected`] — the refund is not in `Rejected` state.
    /// * [`PaymentError::PaymentNotFound`] — the associated payment no longer exists.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the payer of the original payment.
    pub fn raise_dispute(
        env: Env,
        caller: Address,
        dispute_id: String,
        refund_id: String,
        reason: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();
        require_valid_id(&dispute_id)?;

        if reason.len() > 256 {
            return Err(PaymentError::InvalidInput);
        }

        if storage::get_dispute(&env, &dispute_id).is_some() {
            return Err(PaymentError::DisputeAlreadyExists);
        }

        let refund = storage::get_refund(&env, &refund_id).ok_or(PaymentError::RefundNotFound)?;

        // Dispute can only be raised on a rejected refund
        if !matches!(refund.status, RefundStatus::Rejected) {
            return Err(PaymentError::DisputeRefundNotRejected);
        }

        let payment =
            storage::get_payment(&env, &refund.order_id).ok_or(PaymentError::PaymentNotFound)?;

        // Only the payer of the original payment can raise a dispute
        if caller != payment.payer {
            return Err(PaymentError::Unauthorized);
        }

        let now = env.ledger().timestamp();
        let dispute = types::DisputeRecord {
            dispute_id: dispute_id.clone(),
            refund_id: refund_id.clone(),
            order_id: refund.order_id.clone(),
            initiator: caller,
            reason,
            status: types::DisputeStatus::Open,
            outcome: None,
            resolution: None,
            created_at: now,
        };
        storage::set_dispute(&env, &dispute);

        env.events().publish(
            ("lumenflow", "dispute_raised"),
            (dispute_id, refund_id, refund.order_id),
        );
        Ok(())
    }

    /// Resolve a dispute (admin only).
    ///
    /// Marks the dispute resolved. If `force_refund` is `true`, immediately
    /// transfers the refund amount from the merchant to the payer, bypassing
    /// merchant approval.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    /// * `dispute_id` - The dispute to resolve.
    /// * `resolution` - Admin's resolution notes (1–256 characters, required).
    /// * `force_refund` - If `true`, execute the refund immediately.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::DisputeNotFound`] — no dispute exists with `dispute_id`.
    /// * [`PaymentError::DisputeAlreadyResolved`] — the dispute is already resolved.
    /// * [`PaymentError::RefundNotFound`] — the referenced refund no longer exists (force_refund only).
    /// * [`PaymentError::PaymentNotFound`] — the referenced payment no longer exists (force_refund only).
    pub fn resolve_dispute(
        env: Env,
        admin: Address,
        dispute_id: String,
        resolution: String,
        force_refund: bool,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;

        if resolution.len() == 0 || resolution.len() > 256 {
            return Err(PaymentError::InvalidInput);
        }

        let mut dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        Self::validate_dispute_transition(&dispute.status, &DisputeStatus::Resolved)?;

        // Effects: update dispute state before any external calls
        dispute.status = DisputeStatus::Resolved;
        dispute.outcome = Some(if force_refund {
            DisputeOutcome::PayerFavor
        } else {
            DisputeOutcome::MerchantFavor
        });
        dispute.resolution = Some(resolution.clone());
        storage::set_dispute(&env, &dispute);

        // Update merchant stats (issue #1651): resolved_dispute_count, atomically
        // with the dispute status change.
        if let Some(payment) = storage::get_payment(&env, &dispute.order_id) {
            let mut merchant_stats =
                storage::get_merchant_stats(&env, &payment.merchant_address);
            merchant_stats.resolved_dispute_count =
                merchant_stats.resolved_dispute_count.saturating_add(1);
            storage::set_merchant_stats(&env, &payment.merchant_address, &merchant_stats);
        }

        if force_refund {
            let refund = storage::get_refund(&env, &dispute.refund_id)
                .ok_or(PaymentError::RefundNotFound)?;
            let mut payment = storage::get_payment(&env, &refund.order_id)
                .ok_or(PaymentError::PaymentNotFound)?;

            let refund_amount = refund.amount;

            // Update payment state before external call (checks-effects-interactions)
            payment.refunded_amount += refund_amount;
            payment.status = if payment.refunded_amount >= payment.amount {
                PaymentStatus::FullyRefunded
            } else {
                PaymentStatus::PartiallyRefunded
            };
            storage::set_payment(&env, &payment);

            // Transition refund to Completed
            let mut r = refund;
            r.status = RefundStatus::Completed;
            storage::set_refund(&env, &r);

            // Update global stats
            let mut stats = storage::get_global_stats(&env);
            stats.total_refunds += 1;
            stats.total_refund_volume = stats.total_refund_volume.saturating_add(refund_amount);
            storage::set_global_stats(&env, &stats);

            // Update merchant stats (issue #1651): total_refunded / refund_count
            let mut merchant_stats = storage::get_merchant_stats(&env, &payment.merchant_address);
            merchant_stats.total_refunds += 1;
            merchant_stats.total_refund_volume = merchant_stats
                .total_refund_volume
                .saturating_add(refund_amount);
            merchant_stats.total_refunded = merchant_stats
                .total_refunded
                .saturating_add(refund_amount);
            merchant_stats.refund_count = merchant_stats.refund_count.saturating_add(1);
            storage::set_merchant_stats(&env, &payment.merchant_address, &merchant_stats);

            // Interaction: forced token transfer from merchant to payer
            let token_client = token::Client::new(&env, &payment.token);
            token_client.transfer(&payment.merchant_address, &payment.payer, &refund_amount);
        }

        env.events().publish(
            ("lumenflow", "dispute_resolved"),
            (dispute_id, resolution, force_refund),
        );
        Ok(())
    }

    /// Admin: assign a third-party arbiter to a dispute (decentralized dispute resolution v1).
    ///
    /// The assigned arbiter is the only address allowed to call [`arbiter_vote`] for
    /// this dispute. Assignment is recorded in the admin audit log and emits a
    /// `lumenflow/arbiter_assigned` event.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    /// * `dispute_id` - The dispute to assign an arbiter to.
    /// * `arbiter` - The address authorised to cast the binding vote.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::DisputeNotFound`] — no dispute exists with `dispute_id`.
    /// * [`PaymentError::DisputeAlreadyResolved`] — the dispute is already resolved.
    pub fn assign_arbiter(
        env: Env,
        admin: Address,
        dispute_id: String,
        arbiter: Address,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;

        let mut dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        if matches!(dispute.status, DisputeStatus::Resolved) {
            return Err(PaymentError::DisputeAlreadyResolved);
        }

        dispute.arbiter = Some(arbiter.clone());
        storage::set_dispute(&env, &dispute);

        Self::append_audit(
            &env,
            AdminActionType::AssignArbiter,
            &admin,
            dispute_id.clone(),
        );

        env.events().publish(
            ("lumenflow", "arbiter_assigned"),
            (dispute_id, arbiter, admin),
        );
        Ok(())
    }

    /// Arbiter: cast a binding vote resolving a dispute (decentralized dispute resolution v1).
    ///
    /// Only the arbiter assigned via [`assign_arbiter`] may call this. The vote is
    /// binding: `payer_favor = true` immediately refunds the payer, otherwise the
    /// funds are released to the merchant. The dispute is marked `Resolved` and the
    /// outcome recorded.
    ///
    /// # Arguments
    /// * `arbiter` - Must be the arbiter assigned to this dispute. Must sign the call.
    /// * `dispute_id` - The dispute being resolved.
    /// * `payer_favor` - `true` to refund the payer, `false` to release to the merchant.
    /// * `resolution` - Arbiter's resolution notes (1–256 characters, required).
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::DisputeNotFound`] — no dispute exists with `dispute_id`.
    /// * [`PaymentError::Unauthorized`] — caller is not the assigned arbiter.
    /// * [`PaymentError::DisputeAlreadyResolved`] — the dispute is already resolved.
    /// * [`PaymentError::InvalidInput`] — `resolution` is empty or exceeds 256 chars.
    /// * [`PaymentError::PaymentNotFound`] — the referenced payment no longer exists.
    pub fn arbiter_vote(
        env: Env,
        arbiter: Address,
        dispute_id: String,
        payer_favor: bool,
        resolution: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        arbiter.require_auth();

        if resolution.len() == 0 || resolution.len() > 256 {
            return Err(PaymentError::InvalidInput);
        }

        let mut dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        if matches!(dispute.status, DisputeStatus::Resolved) {
            return Err(PaymentError::DisputeAlreadyResolved);
        }

        match dispute.arbiter.clone() {
            Some(assigned) if assigned == arbiter => {}
            _ => return Err(PaymentError::Unauthorized),
        }

        let mut payment = storage::get_payment(&env, &dispute.order_id)
            .ok_or(PaymentError::PaymentNotFound)?;

        // Effects: record the binding vote before any external interaction.
        dispute.status = DisputeStatus::Resolved;
        dispute.outcome = Some(if payer_favor {
            DisputeOutcome::PayerFavor
        } else {
            DisputeOutcome::MerchantFavor
        });
        dispute.resolution = Some(resolution.clone());
        storage::set_dispute(&env, &dispute);

        let token_client = token::Client::new(&env, &payment.token);

        if payer_favor {
            // Refund the payer for any amount not yet refunded.
            let refund_amount = payment.amount.saturating_sub(payment.refunded_amount);
            if refund_amount > 0 {
                payment.refunded_amount = payment.amount;
                payment.status = PaymentStatus::FullyRefunded;
                payment.version += 1;
                storage::set_payment(&env, &payment);

                let mut stats = storage::get_global_stats(&env);
                stats.total_refunds += 1;
                stats.total_refund_volume =
                    stats.total_refund_volume.saturating_add(refund_amount);
                storage::set_global_stats(&env, &stats);

                let mut merchant_stats =
                    storage::get_merchant_stats(&env, &payment.merchant_address);
                merchant_stats.total_refunds += 1;
                merchant_stats.total_refund_volume = merchant_stats
                    .total_refund_volume
                    .saturating_add(refund_amount);
                merchant_stats.total_refunded = merchant_stats
                    .total_refunded
                    .saturating_add(refund_amount);
                merchant_stats.refund_count = merchant_stats.refund_count.saturating_add(1);
                storage::set_merchant_stats(&env, &payment.merchant_address, &merchant_stats);

                token_client.transfer(&payment.merchant_address, &payment.payer, &refund_amount);
            }
        } else {
            // Release the remaining funds to the merchant.
            let release_amount = payment.amount.saturating_sub(payment.refunded_amount);
            if release_amount > 0 {
                payment.status = PaymentStatus::Completed;
                payment.version += 1;
                storage::set_payment(&env, &payment);

                token_client.transfer(
                    &env.current_contract_address(),
                    &payment.merchant_address,
                    &release_amount,
                );
            }
        }

        env.events().publish(
            ("lumenflow", "arbiter_vote_cast"),
            (dispute_id.clone(), arbiter, payer_favor),
        );
        env.events().publish(
            ("lumenflow", "dispute_resolved"),
            (dispute_id, resolution, payer_favor),
        );
        Ok(())
    }

    /// Get a dispute record by ID.
    ///
    /// Read-only entrypoint for querying the status of a specific dispute
    /// without enumerating all disputes (issue #1657).
    ///
    /// # Access rules
    /// * **Authorized parties** — the payer of the associated payment, the
    ///   merchant of the associated payment, or the contract admin — receive
    ///   the full [`DisputeRecord`], including the initiator, reason, and
    ///   resolution notes.
    /// * **Public / unauthenticated callers** — receive a public-safe
    ///   projection of the record: the dispute status and outcome are
    ///   populated, while sensitive fields (`initiator`, `reason`,
    ///   `resolution`) are redacted (empty / `None`).
    ///
    /// No authorization is required for the public status path. Callers that
    /// wish to establish authorized-party identity must authenticate via
    /// [`get_dispute_for_caller`].
    ///
    /// # Arguments
    /// * `dispute_id` - The dispute identifier to look up.
    ///
    /// # Returns
    /// The [`DisputeRecord`] (full for authorized parties, redacted for the
    /// public) on success.
    ///
    /// # Errors
    /// * [`PaymentError::DisputeNotFound`] — no dispute exists with `dispute_id`.
    pub fn get_dispute(env: Env, dispute_id: String) -> Result<types::DisputeRecord, PaymentError> {
        let dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;
        Ok(Self::public_dispute_projection(&env, dispute))
    }

    /// Get a dispute record by ID on behalf of an authenticated caller.
    ///
    /// The caller must sign the invocation. If `caller` is the payer of the
    /// associated payment, the merchant of the associated payment, or the
    /// contract admin, the full [`DisputeRecord`] is returned. Otherwise the
    /// public-safe projection (status and outcome only) is returned.
    ///
    /// # Arguments
    /// * `caller` - The address querying the dispute. Must sign the call.
    /// * `dispute_id` - The dispute identifier to look up.
    ///
    /// # Returns
    /// The full [`DisputeRecord`] for authorized parties, or the redacted
    /// public projection for everyone else.
    ///
    /// # Errors
    /// * [`PaymentError::DisputeNotFound`] — no dispute exists with `dispute_id`.
    pub fn get_dispute_for_caller(
        env: Env,
        caller: Address,
        dispute_id: String,
    ) -> Result<types::DisputeRecord, PaymentError> {
        caller.require_auth();
        let dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if is_admin {
            return Ok(dispute);
        }

        if let Some(payment) = storage::get_payment(&env, &dispute.order_id) {
            if caller == payment.payer || caller == payment.merchant_address {
                return Ok(dispute);
            }
        }

        Ok(Self::public_dispute_projection(&env, dispute))
    }

    /// Internal helper: redact sensitive fields from a dispute record so it
    /// can be safely returned to unauthenticated callers.
    fn public_dispute_projection(env: &Env, dispute: types::DisputeRecord) -> types::DisputeRecord {
        types::DisputeRecord {
            dispute_id: dispute.dispute_id,
            refund_id: dispute.refund_id,
            order_id: dispute.order_id,
            initiator: env.current_contract_address(),
            reason: String::from_str(env, ""),
            status: dispute.status,
            outcome: dispute.outcome,
            resolution: None,
            created_at: dispute.created_at,
        }
    }

    /// Internal helper: single source of truth for dispute state transitions.
    ///
    /// Allowed transitions:
    ///
    /// ```text
    /// Open        → UnderReview | Escalated | Resolved
    /// UnderReview → Escalated   | Resolved
    /// Escalated   → Resolved
    /// Resolved    → (terminal)
    /// ```
    ///
    /// Every other source→target pair is rejected with
    /// [`PaymentError::InvalidDisputeState`].
    fn validate_dispute_transition(
        current: &DisputeStatus,
        target: &DisputeStatus,
    ) -> Result<(), PaymentError> {
        let allowed = match current {
            DisputeStatus::Open => matches!(
                target,
                DisputeStatus::UnderReview | DisputeStatus::Escalated | DisputeStatus::Resolved
            ),
            DisputeStatus::UnderReview => {
                matches!(target, DisputeStatus::Escalated | DisputeStatus::Resolved)
            }
            DisputeStatus::Escalated => matches!(target, DisputeStatus::Resolved),
            DisputeStatus::Resolved => false,
        };
        if allowed {
            Ok(())
        } else {
            Err(PaymentError::InvalidDisputeState)
        }
    }

    /// Initiate a payment dispute on-chain (payer or merchant).
    ///
    /// Creates a [`DisputeRecord`] in `Open` state linked to the given `order_id`.
    /// This is the primary entry point for the dispute flow:
    ///
    /// ```text
    /// Open → UnderReview → Resolved(MerchantFavor | PayerFavor)
    ///      ↘              ↗
    ///        Escalated ──→
    /// ```
    ///
    /// Unlike [`raise_dispute`] (which requires a rejected refund), `initiate_dispute`
    /// can be called at any point by the payer or merchant to flag a payment for
    /// admin attention. The admin is notified via the `lumenflow/dispute_initiated`
    /// event and can subsequently call [`mark_dispute_under_review`],
    /// [`escalate_dispute`], or [`resolve_dispute`].
    ///
    /// # Arguments
    /// * `caller`     - Must be the payer or merchant of `order_id`. Must sign.
    /// * `dispute_id` - Unique, non-empty identifier (max 64 chars).
    /// * `order_id`   - The payment order being disputed. Must exist.
    /// * `reason`     - Human-readable reason; maximum 256 characters.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::ContractPaused`] — contract is paused.
    /// * [`PaymentError::InvalidInput`] — `dispute_id` is empty/too long or `reason` exceeds 256 chars.
    /// * [`PaymentError::DisputeAlreadyExists`] — a dispute with this ID already exists.
    /// * [`PaymentError::PaymentNotFound`] — no payment exists for `order_id`.
    /// * [`PaymentError::Unauthorized`] — caller is neither payer nor merchant of the payment.
    pub fn initiate_dispute(
        env: Env,
        caller: Address,
        dispute_id: String,
        order_id: String,
        reason: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();
        require_valid_id(&dispute_id)?;

        if reason.len() == 0 || reason.len() > 256 {
            return Err(PaymentError::InvalidInput);
        }

        if storage::get_dispute(&env, &dispute_id).is_some() {
            return Err(PaymentError::DisputeAlreadyExists);
        }

        let payment =
            storage::get_payment(&env, &order_id).ok_or(PaymentError::PaymentNotFound)?;

        // Only payer or merchant may open a dispute
        if caller != payment.payer && caller != payment.merchant_address {
            return Err(PaymentError::Unauthorized);
        }

        let now = env.ledger().timestamp();
        let dispute = types::DisputeRecord {
            dispute_id: dispute_id.clone(),
            order_id: order_id.clone(),
            refund_id: String::from_str(&env, ""),   // no specific refund required
            initiator: caller.clone(),
            reason: reason.clone(),
            status: DisputeStatus::Open,
            outcome: None,
            resolution: None,
            created_at: now,
        };
        storage::set_dispute(&env, &dispute);

        // Notify admin via event
        env.events().publish(
            ("lumenflow", "dispute_initiated"),
            (dispute_id, order_id, caller, reason),
        );
        Ok(())
    }

    /// Admin: mark a dispute as under active review.
    ///
    /// Transitions the dispute from `Open` to `UnderReview`. This signals to
    /// both parties that the admin is actively investigating.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::DisputeNotFound`] — no dispute with `dispute_id`.
    /// * [`PaymentError::DisputeNotOpen`] — dispute is not in `Open` state.
    pub fn mark_dispute_under_review(
        env: Env,
        admin: Address,
        dispute_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;

        let mut dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        Self::validate_dispute_transition(&dispute.status, &DisputeStatus::UnderReview)?;

        dispute.status = DisputeStatus::UnderReview;
        storage::set_dispute(&env, &dispute);

        env.events().publish(
            ("lumenflow", "dispute_under_review"),
            (dispute_id,),
        );
        Ok(())
    }

    /// Admin: escalate a dispute that cannot be resolved internally.
    ///
    /// Transitions the dispute from `Open` or `UnderReview` to `Escalated`.
    /// Once escalated, a dispute cannot be escalated again and can only be
    /// finalised via [`resolve_dispute`].
    ///
    /// # Arguments
    /// * `admin`      - Contract administrator. Must sign.
    /// * `dispute_id` - The dispute to escalate.
    /// * `notes`      - Optional escalation notes (max 256 chars).
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::DisputeNotFound`] — no dispute with `dispute_id`.
    /// * [`PaymentError::DisputeAlreadyResolved`] — dispute is already resolved.
    /// * [`PaymentError::DisputeAlreadyEscalated`] — dispute is already escalated.
    pub fn escalate_dispute(
        env: Env,
        admin: Address,
        dispute_id: String,
        notes: Option<String>,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;

        let mut dispute =
            storage::get_dispute(&env, &dispute_id).ok_or(PaymentError::DisputeNotFound)?;

        Self::validate_dispute_transition(&dispute.status, &DisputeStatus::Escalated)?;

        if let Some(ref n) = notes {
            if n.len() > 256 {
                return Err(PaymentError::InvalidInput);
            }
        }

        dispute.status = DisputeStatus::Escalated;
        dispute.resolution = notes.clone();
        storage::set_dispute(&env, &dispute);

        env.events().publish(
            ("lumenflow", "dispute_escalated"),
            (dispute_id, notes),
        );
        Ok(())
    }

    // ── Multi-signature payments ──────────────────────────────────────────────

    /// Initiate a multisig payment requiring `required_signatures` approvals.
    ///
    /// Creates a [`MultisigPayment`] record. Signers must call [`sign_multisig_payment`]
    /// until the threshold is met, then anyone can call [`execute_multisig_payment`].
    ///
    /// # Arguments
    /// * `initiator` - Address creating the multisig payment. Must sign the call.
    /// * `payment_id` - Unique, non-empty identifier for this multisig payment.
    /// * `merchant_address` - Registered, active merchant to receive the funds.
    /// * `token_address` - Allowed token contract address.
    /// * `amount` - Positive token amount.
    /// * `signers` - List of addresses authorised to sign; must contain no duplicates.
    /// * `required_signatures` - Minimum number of signatures needed to execute.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `payment_id` is empty or `signers` contains
    ///   duplicates.
    /// * [`PaymentError::TokenNotAllowed`] — `token_address` is not on the allow-list.
    /// * [`PaymentError::PaymentAlreadyExists`] — a multisig payment with `payment_id`
    ///   already exists.
    /// * [`PaymentError::MerchantNotFound`] — no merchant registered at `merchant_address`.
    /// * [`PaymentError::MerchantInactive`] — the merchant has been deactivated.
    pub fn initiate_multisig_payment(
        env: Env,
        initiator: Address,
        payment_id: String,
        merchant_address: Address,
        token_address: Address,
        amount: i128,
        signers: Vec<Address>,
        required_signatures: u32,
        expires_at: Option<u64>,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        initiator.require_auth();
        require_positive(amount)?;
        require_valid_id(&payment_id)?;

        // Validate multisig configuration
        if signers.len() == 0 {
            return Err(PaymentError::InvalidInput);
        }
        if required_signatures == 0 {
            return Err(PaymentError::InvalidInput);
        }
        if required_signatures > signers.len() {
            return Err(PaymentError::InvalidInput);
        }

        // Enforce configurable maximum signers limit (issue #1269).
        let max_signers = storage::get_max_multisig_signers(&env);
        if signers.len() > max_signers {
            return Err(PaymentError::TooManySigners);
        }

        if !storage::is_token_allowed(&env, &token_address) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if storage::get_multisig(&env, &payment_id).is_some() {
            return Err(PaymentError::PaymentAlreadyExists);
        }

        let merchant =
            storage::get_merchant(&env, &merchant_address).ok_or(PaymentError::MerchantNotFound)?;
        if !merchant.active {
            return Err(PaymentError::MerchantInactive);
        }

        let now = env.ledger().timestamp();
        let resolved_expires_at =
            Some(expires_at.unwrap_or_else(|| {
                now.saturating_add(storage::get_multisig_expiry_duration(&env))
            }));

        let ms = MultisigPayment {
            payment_id: payment_id.clone(),
            initiator: initiator.clone(),
            merchant_address,
            token: token_address,
            amount,
            required_signatures,
            signers,
            collected: Vec::new(&env),
            executed: false,
            cancelled: false,
            created_at: now,
            expires_at: resolved_expires_at,
        };
        storage::set_multisig(&env, &ms);

        env.events().publish(
            ("lumenflow", "multisig_initiated"),
            MultisigInitiatedEvent {
                payment_id,
                merchant: ms.merchant_address,
                token: ms.token,
                amount: ms.amount,
                required_signatures: ms.required_signatures,
            },
        );
        Ok(())
    }

    /// Add a signature to a multisig payment.
    ///
    /// Each listed signer may call this once. Once `required_signatures` signatures
    /// are collected, the payment can be executed.
    ///
    /// # Arguments
    /// * `signer` - Must be in the payment's `signers` list. Must sign the call.
    /// * `payment_id` - The multisig payment to sign.
    /// * `signature` - The signer's signature bytes.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::MultisigNotFound`] — no multisig payment exists with `payment_id`.
    /// * [`PaymentError::MultisigAlreadyExecuted`] — the payment has already been executed.
    /// * [`PaymentError::Unauthorized`] — `signer` is not in the allowed signers list.
    /// * [`PaymentError::MultisigAlreadySigned`] — `signer` has already signed this payment.
    pub fn sign_multisig_payment(
        env: Env,
        signer: Address,
        payment_id: String,
        signature: Bytes,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        signer.require_auth();
        let mut ms =
            storage::get_multisig(&env, &payment_id).ok_or(PaymentError::MultisigNotFound)?;

        if ms.executed {
            return Err(PaymentError::MultisigAlreadyExecuted);
        }

        if ms.cancelled {
            return Err(PaymentError::MultisigCancelled);
        }

        if env.ledger().timestamp() >= ms.expires_at.unwrap_or(u64::MAX) {
            return Err(PaymentError::MultisigExpired);
        }

        // Verify signer is in the allowed list
        if !ms.signers.contains(&signer) {
            return Err(PaymentError::Unauthorized);
        }

        // Prevent double-signing: check if this signer has already signed
        if ms.collected.iter().any(|e| e.signer == signer) {
            return Err(PaymentError::MultisigAlreadySigned);
        }

        ms.collected.push_back(SignatureEntry { signer, signature });
        storage::set_multisig(&env, &ms);
        Ok(())
    }

    /// Cancel a multisig payment. Initiator or admin only.
    pub fn cancel_multisig_payment(
        env: Env,
        caller: Address,
        payment_id: String,
    ) -> Result<(), PaymentError> {
        caller.require_auth();
        let mut ms =
            storage::get_multisig(&env, &payment_id).ok_or(PaymentError::MultisigNotFound)?;

        if ms.executed {
            return Err(PaymentError::MultisigAlreadyExecuted);
        }
        if ms.cancelled {
            return Err(PaymentError::MultisigAlreadyCancelled);
        }

        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if !is_admin && caller != ms.initiator {
            return Err(PaymentError::Unauthorized);
        }

        ms.cancelled = true;
        storage::set_multisig(&env, &ms);
        Ok(())
    }

    /// Get a multisig payment record. Initiator, any listed signer, or admin.
    pub fn get_multisig_payment(
        env: Env,
        caller: Address,
        payment_id: String,
    ) -> Result<MultisigPayment, PaymentError> {
        caller.require_auth();
        let ms = storage::get_multisig(&env, &payment_id).ok_or(PaymentError::MultisigNotFound)?;

        let is_admin = storage::get_admin(&env).map_or(false, |a| a == caller);
        if !is_admin
            && caller != ms.initiator
            && !ms.signers.contains(&caller)
            && caller != ms.merchant_address
        {
            return Err(PaymentError::Unauthorized);
        }
        Ok(ms)
    }

    /// List all multisig payments awaiting `signer`'s approval, paginated.
    ///
    /// Returns only payments where `signer` is in the required signers list and
    /// has not yet signed. Executed, cancelled, and expired payments are excluded.
    ///
    /// # Arguments
    /// * `signer` - The signer whose pending payments are queried. Must sign the call.
    /// * `cursor` - Optional `payment_id` of the last item from the previous page.
    /// * `limit` - Maximum number of records to return.
    ///
    /// # Returns
    /// A [`MultisigPaymentPage`] containing the matching payments.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidInput`] — `limit` is invalid (0 or above the max).
    pub fn get_pending_multisig_payments(
        env: Env,
        signer: Address,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<MultisigPaymentPage, PaymentError> {
        signer.require_auth();
        require_valid_limit(limit)?;

        let now = env.ledger().timestamp();
        let ids = storage::get_multisig_list(&env);

        let mut pending: Vec<MultisigPayment> = Vec::new(&env);
        for id in ids.iter() {
            if let Some(ms) = storage::get_multisig(&env, &id) {
                if ms.executed || ms.cancelled {
                    continue;
                }
                if env.ledger().timestamp() >= ms.expires_at.unwrap_or(u64::MAX) {
                    continue;
                }
                if !ms.signers.contains(&signer) {
                    continue;
                }
                if ms.collected.iter().any(|e| e.signer == signer) {
                    continue;
                }
                pending.push_back(ms);
            }
        }
        let _ = now;

        let total = pending.len();
        let start_idx = if let Some(ref cursor_id) = cursor {
            pending
                .iter()
                .position(|p| p.payment_id == *cursor_id)
                .map(|pos| pos + 1)
                .unwrap_or(0)
        } else {
            0
        };

        let mut result: Vec<MultisigPayment> = Vec::new(&env);
        let mut next_cursor: Option<String> = None;
        for (count, i) in (start_idx..pending.len() as usize).enumerate() {
            if count as u32 >= limit {
                next_cursor = result.last().map(|p| p.payment_id.clone());
                break;
            }
            if let Some(p) = pending.get(i as u32) {
                result.push_back(p);
            }
        }

        Ok(MultisigPaymentPage {
            payments: result,
            next_cursor,
            total,
        })
    }

    /// Execute a multisig payment once enough signatures are collected.
    ///
    /// Transfers `amount` tokens from `payer` to the merchant, records the payment in
    /// history indexes, and emits a `lumenflow/multisig_executed` event.
    ///
    /// # Arguments
    /// * `payer` - Address funding the transfer. Must sign the call.
    /// * `payment_id` - The multisig payment to execute.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::MultisigNotFound`] — no multisig payment exists with `payment_id`.
    /// * [`PaymentError::MultisigAlreadyExecuted`] — the payment has already been executed.
    /// * [`PaymentError::InsufficientSignatures`] — fewer signatures than required.
    pub fn execute_multisig_payment(
        env: Env,
        payer: Address,
        payment_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();
        let mut ms =
            storage::get_multisig(&env, &payment_id).ok_or(PaymentError::MultisigNotFound)?;

        if ms.executed {
            return Err(PaymentError::MultisigAlreadyExecuted);
        }

        if ms.cancelled {
            return Err(PaymentError::MultisigAlreadyCancelled);
        }

        if let Some(expires_at) = ms.expires_at {
            if env.ledger().timestamp() > expires_at {
                return Err(PaymentError::PaymentExpired);
            }
        }

        if ms.collected.len() < ms.required_signatures {
            return Err(PaymentError::InsufficientSignatures);
        }

        let token_client = token::Client::new(&env, &ms.token);
        token_client.transfer(&payer, &ms.merchant_address, &ms.amount);

        ms.executed = true;
        storage::set_multisig(&env, &ms);

        // Record in payment history
        let now = env.ledger().timestamp();
        let payment = PaymentOrder {
            order_id: payment_id.clone(),
            merchant_address: ms.merchant_address.clone(),
            payer: payer.clone(),
            token: ms.token.clone(),
            amount: ms.amount,
            version: 0,
            status: PaymentStatus::Completed,
            paid_at: now,
            refunded_amount: 0,
            memo: String::from_str(&env, ""),
            tags: None,
            platform_fee: 0,
        };
        storage::set_payment(&env, &payment);
        let _ = storage::add_merchant_payment_id(&env, &ms.merchant_address, &payment_id);
        let _ = storage::add_payer_payment_id(&env, &payer, &payment_id);

        let mut stats = storage::get_global_stats(&env);
        stats.total_payments += 1;
        stats.total_volume = stats.total_volume.saturating_add(ms.amount);
        storage::set_global_stats(&env, &stats);

        env.events().publish(
            ("lumenflow", "multisig_executed"),
            MultisigExecutedEvent {
                payment_id,
                payer,
                merchant: ms.merchant_address,
                token: ms.token,
                amount: ms.amount,
            },
        );
        Ok(())
    }

    // ── Versioning ────────────────────────────────────────────────────────────

    /// Admin: record the current binary version on-chain (call once after deploy/upgrade).
    pub fn set_contract_version(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        let version = String::from_str(&env, env!("CARGO_PKG_VERSION"));
        storage::set_stored_version(&env, &version);
        Ok(())
    }

    /// One-time storage migration from v1 verbose key names to v2 short codes.
    ///
    /// Call this function **once** immediately after upgrading to the version
    /// that introduces the shortened `DataKey` variant names (#566). It remaps
    /// all instance-storage singleton keys (e.g. `CleanupPeriod` → `CP`,
    /// `LargePaymentThreshold` → `LPT`) to their new compact representations.
    ///
    /// The migration is idempotent — calling it again after the keys have
    /// already been migrated is safe and has no effect.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    pub fn migrate_storage_keys(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        storage::migrate_storage_keys(&env);
        Ok(())
    }

    /// Admin guard: returns error if stored on-chain version does not match binary version.
    pub fn assert_version_matches(env: Env, admin: Address) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        let current = String::from_str(&env, env!("CARGO_PKG_VERSION"));
        if let Some(stored) = storage::get_stored_version(&env) {
            if stored != current {
                return Err(PaymentError::VersionMismatch);
            }
        }
        Ok(())
    }

    /// Propose a contract WASM upgrade (admin only, step 1 of 3).
    ///
    /// Records the proposed WASM hash and the current ledger as the proposal
    /// start. A second admin must call `approve_upgrade` before `execute_upgrade`
    /// can be called after the timelock elapses.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not admin.
    /// * [`PaymentError::UpgradeAlreadyProposed`] — a pending proposal exists.
    pub fn propose_upgrade(
        env: Env,
        admin: Address,
        new_wasm_hash: soroban_sdk::BytesN<32>,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;

        if storage::get_upgrade_proposal(&env).is_some() {
            return Err(PaymentError::UpgradeAlreadyProposed);
        }

        let proposal = UpgradeProposal {
            new_wasm_hash: new_wasm_hash.clone(),
            proposed_at_ledger: env.ledger().sequence(),
            proposed_by: admin.clone(),
            executed: false,
            cancelled: false,
        };
        storage::set_upgrade_proposal(&env, &proposal);
        // Proposer counts as first approval
        storage::set_upgrade_approval(&env, &admin, true);
        storage::set_upgrade_approval_count(&env, 1);

        storage::append_admin_audit_log(
            &env,
            AdminActionType::UpgradeContract,
            &admin,
            &String::from_str(&env, "action=propose"),
        );

        env.events()
            .publish(("lumenflow", "upgrade_proposed"), new_wasm_hash);
        Ok(())
    }

    /// Approve a pending upgrade proposal (admin only, step 2 of 3).
    ///
    /// Once [`storage::UPGRADE_REQUIRED_APPROVALS`] approvals are collected and the
    /// timelock has elapsed, any signer may call `execute_upgrade`.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not admin.
    /// * [`PaymentError::NoUpgradeProposed`] — no pending proposal.
    /// * [`PaymentError::UpgradeAlreadyApproved`] — this admin already approved.
    /// * [`PaymentError::UpgradeAlreadyFinalised`] — proposal is cancelled or executed.
    pub fn approve_upgrade(
        env: Env,
        admin: Address,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;

        let proposal = storage::get_upgrade_proposal(&env)
            .ok_or(PaymentError::NoUpgradeProposed)?;
        if proposal.executed || proposal.cancelled {
            return Err(PaymentError::UpgradeAlreadyFinalised);
        }
        if storage::get_upgrade_approval(&env, &admin) {
            return Err(PaymentError::UpgradeAlreadyApproved);
        }

        storage::set_upgrade_approval(&env, &admin, true);
        let count = storage::get_upgrade_approval_count(&env) + 1;
        storage::set_upgrade_approval_count(&env, count);

        env.events().publish(("lumenflow", "upgrade_approved"), admin);
        Ok(())
    }

    /// Execute a pending upgrade after the timelock has elapsed (any signer).
    ///
    /// Requirements: a proposal exists, it has at least
    /// [`storage::UPGRADE_REQUIRED_APPROVALS`] approvals, and at least
    /// [`storage::UPGRADE_TIMELOCK_LEDGERS`] ledgers have passed since proposal.
    ///
    /// # Errors
    /// * [`PaymentError::NoUpgradeProposed`] — no pending proposal.
    /// * [`PaymentError::UpgradeAlreadyFinalised`] — already executed/cancelled.
    /// * [`PaymentError::InsufficientUpgradeApprovals`] — not enough approvals.
    /// * [`PaymentError::UpgradeTimelockActive`] — timelock not yet elapsed.
    pub fn execute_upgrade(
        env: Env,
        caller: Address,
    ) -> Result<(), PaymentError> {
        caller.require_auth();

        let proposal = storage::get_upgrade_proposal(&env)
            .ok_or(PaymentError::NoUpgradeProposed)?;
        if proposal.executed || proposal.cancelled {
            return Err(PaymentError::UpgradeAlreadyFinalised);
        }

        let approvals = storage::get_upgrade_approval_count(&env);
        if approvals < storage::UPGRADE_REQUIRED_APPROVALS {
            return Err(PaymentError::InsufficientUpgradeApprovals);
        }

        let elapsed = env
            .ledger()
            .sequence()
            .saturating_sub(proposal.proposed_at_ledger);
        if elapsed < storage::UPGRADE_TIMELOCK_LEDGERS {
            return Err(PaymentError::UpgradeTimelockActive);
        }

        // Mark executed before updating WASM (re-entrancy guard)
        let mut updated = proposal.clone();
        updated.executed = true;
        storage::set_upgrade_proposal(&env, &updated);

        storage::append_admin_audit_log(
            &env,
            AdminActionType::UpgradeContract,
            &caller,
            &String::from_str(&env, "action=execute"),
        );

        env.deployer()
            .update_current_contract_wasm(proposal.new_wasm_hash.clone());
        env.events()
            .publish(("lumenflow", "contract_upgraded"), proposal.new_wasm_hash);
        Ok(())
    }

    /// Cancel a pending upgrade proposal (admin only).
    ///
    /// Can be called at any time before `execute_upgrade` completes.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not admin.
    /// * [`PaymentError::NoUpgradeProposed`] — no pending proposal.
    /// * [`PaymentError::UpgradeAlreadyFinalised`] — already executed/cancelled.
    pub fn cancel_upgrade(
        env: Env,
        admin: Address,
    ) -> Result<(), PaymentError> {
        require_admin_rate_limited(&env, &admin)?;

        let proposal = storage::get_upgrade_proposal(&env)
            .ok_or(PaymentError::NoUpgradeProposed)?;
        if proposal.executed || proposal.cancelled {
            return Err(PaymentError::UpgradeAlreadyFinalised);
        }

        let mut updated = proposal;
        updated.cancelled = true;
        storage::set_upgrade_proposal(&env, &updated);

        storage::reset_upgrade_approval_count(&env);

        storage::append_admin_audit_log(
            &env,
            AdminActionType::UpgradeContract,
            &admin,
            &String::from_str(&env, "action=cancel"),
        );

        env.events().publish(("lumenflow", "upgrade_cancelled"), admin);
        Ok(())
    }

    // ── Upgrade / storage compatibility ───────────────────────────────────────

    /// Initialise (or upgrade) the on-chain storage schema version.
    ///
    /// Call this **once** immediately after deploying a new binary:
    /// 1. If the stored version equals `CURRENT_STORAGE_VERSION` this is a
    ///    no-op (safe to call repeatedly).
    /// 2. If the stored version is less than `CURRENT_STORAGE_VERSION` the
    ///    migration is accepted and the version is bumped.
    /// 3. If the stored version is *greater* than `CURRENT_STORAGE_VERSION` the
    ///    binary is too old for the data on-chain — the call is rejected with
    ///    `StorageVersionTooNew`.
    ///
    /// Admin only.
    pub fn migrate(env: Env, admin: Address) -> Result<u32, PaymentError> {
        require_admin(&env, &admin)?;

        let on_chain = storage::get_storage_version(&env);
        let current = storage::CURRENT_STORAGE_VERSION;

        if on_chain > current {
            // The stored data was written by a *newer* binary.  Refusing to run
            // prevents silent data corruption from field misalignment.
            return Err(PaymentError::StorageVersionTooNew);
        }

        // Accept the migration (including the initial 0 → 1 write-in).
        storage::set_storage_version(&env, current);

        env.events()
            .publish(("lumenflow", "storage_migrated"), (on_chain, current));
        Ok(current)
    }

    /// Read-only check used by off-chain tooling or upgrade scripts to verify
    /// that the binary and the on-chain data are compatible before executing
    /// `migrate`.
    ///
    /// Returns `Ok(version)` when the stored version matches the compiled-in
    /// `CURRENT_STORAGE_VERSION`.  Returns an error otherwise.
    pub fn check_upgrade_compatibility(env: Env) -> Result<u32, PaymentError> {
        let on_chain = storage::get_storage_version(&env);
        let current = storage::CURRENT_STORAGE_VERSION;

        if on_chain > current {
            return Err(PaymentError::StorageVersionTooNew);
        }
        if on_chain < current {
            return Err(PaymentError::StorageMigrationRequired);
        }
        Ok(current)
    }

    // ── Internal helpers ──────────────────────────────────────────────────────

    /// List merchants with cursor-based pagination. Admin only.
    pub fn get_merchants(
        env: Env,
        admin: Address,
        cursor: Option<Address>,
        limit: u32,
    ) -> Result<MerchantPage, PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        require_valid_limit(limit)?;
        let addresses = storage::get_merchant_list(&env);
        Self::build_merchant_page(&env, addresses, cursor, limit)
    }

    fn build_merchant_page(
        env: &Env,
        addresses: Vec<Address>,
        cursor: Option<Address>,
        limit: u32,
    ) -> Result<MerchantPage, PaymentError> {
        let mut merchants: Vec<Merchant> = Vec::new(env);
        let mut skip = cursor.is_some();

        for addr in addresses.iter() {
            if skip {
                if cursor.as_ref() == Some(&addr) {
                    skip = false;
                }
                continue;
            }
            if let Some(m) = storage::get_merchant(env, &addr) {
                merchants.push_back(m);
            }
        }

        let total = merchants.len();
        let mut result: Vec<Merchant> = Vec::new(env);
        let mut next_cursor: Option<Address> = None;

        for (i, m) in merchants.iter().enumerate() {
            if i as u32 >= limit {
                next_cursor = Some(m.address.clone());
                break;
            }
            result.push_back(m.clone());
        }

        Ok(MerchantPage {
            merchants: result,
            next_cursor,
            total,
        })
    }

    fn build_page(
        env: &Env,
        ids: Vec<String>,
        cursor: Option<String>,
        limit: u32,
        filter: Option<PaymentFilter>,
        sort_field: SortField,
        sort_order: SortOrder,
    ) -> Result<PaymentPage, PaymentError> {
        // Single pass: load and filter all candidate payments.
        // Storage reads are the dominant gas cost; we avoid re-reading any record.
        let mut payments: Vec<PaymentOrder> = Vec::new(env);
        for id in ids.iter() {
            if let Some(p) = storage::get_payment(env, &id) {
                if Self::matches_filter(&p, &filter) {
                    payments.push_back(p);
                }
            }
        }

        // Sort — O(n log n) via alloc::vec::Vec::sort_unstable_by.
        //
        // The previous insertion sort was O(n²) in both time and Soroban
        // instruction count: each insertion rebuilt the entire soroban_sdk::Vec,
        // causing O(n) element copies per item. For a merchant with N payments
        // this consumed O(n²) instructions, exhausting Soroban's per-transaction
        // limit for datasets of ~1 000+ entries.
        //
        // The new approach:
        //   1. Collect into a native alloc::vec::Vec (one pass, O(n)).
        //   2. Sort in-place with sort_unstable_by (O(n log n), no extra alloc).
        //   3. Rebuild the soroban_sdk::Vec from the sorted slice (one pass, O(n)).
        //
        // alloc::vec::Vec is available because soroban-sdk is compiled with the
        // "alloc" feature, which re-exports the global allocator for no_std WASM.
        let mut native: alloc::vec::Vec<PaymentOrder> = payments.iter().collect();
        native.sort_unstable_by(|a, b| {
            let primary = match sort_field {
                SortField::Date => a.paid_at.cmp(&b.paid_at),
                SortField::Amount => a.amount.cmp(&b.amount),
            };
            // Ties are broken on `order_id`, which makes the total order
            // deterministic: two records with the same date or amount always
            // come back in the same sequence, so a cursor taken from page N
            // keeps page N+1 consistent (issue #1720).
            let cmp = match primary {
                core::cmp::Ordering::Equal => a.order_id.cmp(&b.order_id),
                other => other,
            };
            match sort_order {
                SortOrder::Ascending => cmp,
                SortOrder::Descending => cmp.reverse(),
            }
        });
        let mut sorted: Vec<PaymentOrder> = Vec::new(env);
        for p in native {
            sorted.push_back(p);
        }

        let total_matching = sorted.len();
        let mut result: Vec<PaymentOrder> = Vec::new(env);
        let mut next_cursor: Option<String> = None;

        // Apply cursor: skip all entries up to and including the cursor record
        let start_idx = if let Some(ref cursor_id) = cursor {
            sorted
                .iter()
                .position(|p| p.order_id == *cursor_id)
                .map(|pos| pos + 1)
                .unwrap_or(0)
        } else {
            0
        };

        for (count, i) in (start_idx..sorted.len() as usize).enumerate() {
            if count as u32 >= limit {
                // There are more results — set next_cursor to the last included id
                next_cursor = result.last().map(|p| p.order_id.clone());
                break;
            }
            if let Some(p) = sorted.get(i as u32) {
                result.push_back(p);
            }
        }

        Ok(PaymentPage {
            payments: result,
            next_cursor,
            total_matching,
        })
    }

    fn matches_filter(payment: &PaymentOrder, filter: &Option<PaymentFilter>) -> bool {
        let f = match filter {
            Some(f) => f,
            None => return true,
        };
        if let Some(start) = f.date_start {
            if payment.paid_at < start {
                return false;
            }
        }
        if let Some(end) = f.date_end {
            if payment.paid_at > end {
                return false;
            }
        }
        if let Some(min) = f.amount_min {
            if payment.amount < min {
                return false;
            }
        }
        if let Some(max) = f.amount_max {
            if payment.amount > max {
                return false;
            }
        }
        if let Some(ref tok) = f.token {
            if payment.token != *tok {
                return false;
            }
        }
        match f.status {
            StatusFilter::Any => {}
            StatusFilter::Completed => {
                if !matches!(payment.status, PaymentStatus::Completed) {
                    return false;
                }
            }
            StatusFilter::PartiallyRefunded => {
                if !matches!(payment.status, PaymentStatus::PartiallyRefunded) {
                    return false;
                }
            }
            StatusFilter::FullyRefunded => {
                if !matches!(payment.status, PaymentStatus::FullyRefunded) {
                    return false;
                }
            }
        }
        if let Some(ref tag) = f.tag {
            match payment.tags {
                Some(ref tags) => {
                    if !tags.contains(tag) {
                        return false;
                    }
                }
                None => return false,
            }
        }
        true
    }

    // ── Payment Requests ──────────────────────────────────────────────────────

    /// Create a payment request that can be shared as a link.
    ///
    /// The request expires after `ttl` seconds. A payer can fulfil it via
    /// [`pay_payment_request`] before expiry.
    ///
    /// # Arguments
    /// * `merchant` - Merchant creating the request. Must sign the call.
    /// * `request_id` - Unique, non-empty identifier for this request.
    /// * `token` - Allowed token contract address.
    /// * `amount` - Positive amount the payer must send.
    /// * `memo` - Optional description attached to the resulting payment record.
    /// * `ttl` - Time-to-live in seconds from the current ledger timestamp.
    ///           Must be greater than zero and must not overflow when added to
    ///           the current ledger timestamp.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `request_id` is empty.
    /// * [`PaymentError::InvalidTtl`] — `ttl` is zero, or `now + ttl` overflows
    ///   `u64`, or the computed expiry is in the past.
    /// * [`PaymentError::TokenNotAllowed`] — `token` is not on the allow-list.
    /// * [`PaymentError::PaymentAlreadyExists`] — a request with `request_id` already exists.
    pub fn create_payment_request(
        env: Env,
        merchant: Address,
        request_id: String,
        token: Address,
        amount: i128,
        memo: String,
        ttl: u64,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant.require_auth();
        require_positive(amount)?;
        require_bounded_string(&request_id, 1, 64)?;

        // ── TTL validation ────────────────────────────────────────────────
        // Reject zero TTL — a zero TTL would create a request that expires
        // at exactly the current ledger timestamp (already expired).
        if ttl == 0 {
            return Err(PaymentError::InvalidTtl);
        }

        let now = env.ledger().timestamp();

        // Reject TTL values that would overflow u64 when added to the current
        // ledger timestamp.  u64::MAX - now gives the maximum safe TTL.
        let expires_at = now.checked_add(ttl).ok_or(PaymentError::InvalidTtl)?;

        // Reject TTL values that produce a computed expiry in the past.
        // This can occur if the ledger clock is ahead of the expiry, or if an
        // extremely small non-zero TTL was supplied.
        if expires_at <= now {
            return Err(PaymentError::InvalidTtl);
        }

        if !storage::is_token_allowed(&env, &token) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if storage::get_payment_request(&env, &request_id).is_some() {
            return Err(PaymentError::PaymentAlreadyExists);
        }

        let pr = PaymentRequest {
            request_id,
            merchant,
            token,
            amount,
            memo,
            expires_at,
        };

        storage::set_payment_request(&env, &pr);
        Ok(())
    }

    /// Pay a previously created payment request.
    ///
    /// Transfers the requested amount from `payer` to the merchant, records the
    /// payment in history indexes, updates global stats, removes the request, and
    /// emits a `lumenflow/payment_request_paid` event.
    ///
    /// # Arguments
    /// * `payer` - Address funding the payment. Must sign the call.
    /// * `request_id` - The payment request to fulfil.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no request exists with `request_id`.
    /// * [`PaymentError::PaymentExpired`] — the request TTL has elapsed (request is removed).
    pub fn pay_payment_request(
        env: Env,
        payer: Address,
        request_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();

        let pr =
            storage::get_payment_request(&env, &request_id).ok_or(PaymentError::PaymentNotFound)?;

        if env.ledger().timestamp() > pr.expires_at {
            storage::remove_payment_request(&env, &request_id);
            return Err(PaymentError::PaymentExpired);
        }

        // Prevent creating a duplicate payment record for this order ID
        if storage::get_payment(&env, &request_id).is_some() {
            return Err(PaymentError::PaymentAlreadyExists);
        }

        // Transfer tokens from payer to merchant
        let token_client = token::Client::new(&env, &pr.token);
        token_client.transfer(&payer, &pr.merchant, &pr.amount);

        // Capture fields for event before pr fields are moved into PaymentOrder
        let event_merchant = pr.merchant.clone();
        let event_token = pr.token.clone();
        let event_amount = pr.amount;

        // Create a PaymentOrder for history
        let now = env.ledger().timestamp();
        let payment = PaymentOrder {
            order_id: pr.request_id.clone(),
            merchant_address: pr.merchant.clone(),
            payer: payer.clone(),
            token: pr.token,
            amount: pr.amount,
            version: 0,
            status: PaymentStatus::Completed,
            paid_at: now,
            refunded_amount: 0,
            memo: pr.memo,
            tags: None,
            platform_fee: 0,
        };

        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &pr.merchant, &pr.request_id)?;
        storage::add_payer_payment_id(&env, &payer, &pr.request_id)?;

        // Update stats
        let mut stats = storage::get_global_stats(&env);
        stats.total_payments += 1;
        stats.total_volume = stats.total_volume.saturating_add(pr.amount);
        storage::set_global_stats(&env, &stats);

        // Remove the request as it's paid
        storage::remove_payment_request(&env, &request_id);

        env.events()
            .publish(("lumenflow", "payment_request_paid"), request_id);
        Ok(())
    }

    /// Cancel a single, not-yet-expired payment request early.
    ///
    /// Only the merchant that created the request may cancel it. Emits a
    /// `lumenflow/payment_request_cancelled` event carrying the request ID.
    ///
    /// # Errors
    /// * [`PaymentError::PaymentNotFound`] — no request exists with `request_id`.
    /// * [`PaymentError::Unauthorized`] — `caller` is not the request's merchant.
    pub fn cancel_payment_request(
        env: Env,
        caller: Address,
        request_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let pr =
            storage::get_payment_request(&env, &request_id).ok_or(PaymentError::PaymentNotFound)?;

        if pr.merchant != caller {
            return Err(PaymentError::Unauthorized);
        }

        storage::remove_payment_request(&env, &request_id);
        env.events()
            .publish(("lumenflow", "payment_request_cancelled"), request_id);
        Ok(())
    }

    /// Remove every payment request whose `expires_at` has elapsed.
    ///
    /// Admin-only maintenance call that reclaims ledger storage held by stale
    /// payment requests. Emits one `lumenflow/payment_request_cancelled` event
    /// per removed request and returns the number of requests removed.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    pub fn cancel_expired_payment_requests(env: Env, admin: Address) -> Result<u32, PaymentError> {
        require_admin(&env, &admin)?;

        let now = env.ledger().timestamp();
        let ids = storage::get_payment_request_ids(&env);
        let mut removed: u32 = 0;

        for request_id in ids.iter() {
            match storage::get_payment_request(&env, &request_id) {
                Some(pr) if now > pr.expires_at => {
                    storage::remove_payment_request(&env, &request_id);
                    env.events().publish(
                        ("lumenflow", "payment_request_cancelled"),
                        request_id.clone(),
                    );
                    removed += 1;
                }
                None => {
                    // Entry already gone from temporary storage; drop the stale index slot.
                    storage::remove_payment_request(&env, &request_id);
                }
                _ => {}
            }
        }

        Ok(removed)
    }

    // -- Subscriptions ---------------------------------------------------------

    /// Create a subscription plan that subscribers can later subscribe to.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address. Must sign the call.
    /// * `plan_id` - Unique, non-empty identifier for the plan (max 64 chars).
    /// * `token` - Allowed token contract address used for recurring charges.
    /// * `amount` - Positive token amount charged per billing cycle.
    /// * `interval_secs` - Seconds that must elapse between charges. Must be non-zero.
    /// * `max_cycles` - Maximum number of charges. Must be non-zero.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] - `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] - `plan_id` is empty or too long, or
    ///   `interval_secs` or `max_cycles` is zero.
    /// * [`PaymentError::InvalidAmount`] - `amount` is not positive.
    /// * [`PaymentError::TokenNotAllowed`] - `token` is not on the allow-list.
    /// * [`PaymentError::SubscriptionPlanAlreadyExists`] - a plan with `plan_id`
    ///   already exists.
    pub fn create_subscription_plan(
        env: Env,
        admin: Address,
        plan_id: String,
        token: Address,
        amount: i128,
        interval_secs: u64,
        max_cycles: u32,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        require_admin_rate_limited(&env, &admin)?;
        require_valid_id(&plan_id)?;
        require_positive(amount)?;
        if interval_secs == 0 || max_cycles == 0 {
            return Err(PaymentError::InvalidInput);
        }
        if !storage::is_token_allowed(&env, &token) {
            return Err(PaymentError::TokenNotAllowed);
        }
        if storage::get_subscription_plan(&env, &plan_id).is_some() {
            return Err(PaymentError::SubscriptionPlanAlreadyExists);
        }

        let plan = SubscriptionPlan {
            plan_id: plan_id.clone(),
            token,
            amount,
            interval_secs,
            max_cycles,
            created_at: env.ledger().timestamp(),
        };
        storage::set_subscription_plan(&env, &plan);

        env.events()
            .publish(("lumenflow", "subscription_plan_created"), plan_id);
        Ok(())
    }

    /// Subscribe `subscriber` to an existing plan, billed to `merchant`.
    ///
    /// The subscriber grants the contract a token allowance up front covering
    /// every remaining cycle of this and any other of their active
    /// subscriptions in the plan's token, so charges normally need no further
    /// subscriber signature. The allowance expiry is capped by the network's
    /// maximum entry TTL, which can be shorter than a long subscription's
    /// lifetime; the subscriber refreshes it with
    /// [`Self::renew_subscription_allowance`]. The first charge becomes due one
    /// full interval after subscribing.
    ///
    /// # Arguments
    /// * `merchant` - Registered, active merchant that will receive the charges.
    /// * `subscriber` - Address to be charged each cycle. Must sign the call.
    /// * `plan_id` - Identifier of an existing subscription plan.
    /// * `subscription_id` - Unique, non-empty identifier for this subscription.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidInput`] - `subscription_id` is empty or too long.
    /// * [`PaymentError::SubscriptionPlanNotFound`] - no plan exists with `plan_id`.
    /// * [`PaymentError::SubscriptionAlreadyExists`] - a subscription with
    ///   `subscription_id` already exists.
    /// * [`PaymentError::MerchantNotFound`] - no merchant registered at `merchant`.
    /// * [`PaymentError::MerchantInactive`] - the merchant has been deactivated.
    pub fn subscribe(
        env: Env,
        merchant: Address,
        subscriber: Address,
        plan_id: String,
        subscription_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        subscriber.require_auth();
        require_valid_id(&subscription_id)?;

        let plan = storage::get_subscription_plan(&env, &plan_id)
            .ok_or(PaymentError::SubscriptionPlanNotFound)?;
        if storage::get_subscription(&env, &subscription_id).is_some() {
            return Err(PaymentError::SubscriptionAlreadyExists);
        }

        let m = storage::get_merchant(&env, &merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !m.active {
            return Err(PaymentError::MerchantInactive);
        }

        let now = env.ledger().timestamp();
        let sub = Subscription {
            subscription_id: subscription_id.clone(),
            plan_id,
            merchant: merchant.clone(),
            subscriber: subscriber.clone(),
            status: SubscriptionStatus::Active,
            cycles_charged: 0,
            last_charged_at: now,
            next_due_at: now.saturating_add(plan.interval_secs),
            created_at: now,
        };
        storage::set_subscription(&env, &sub);

        // SEP-41 approve SETS the (from, spender) allowance rather than adding
        // to it, so the approved amount must cover the combined remaining
        // cycles of every active subscription the subscriber has in this token.
        // That running total is tracked in the reserve key.
        let total = plan.amount.saturating_mul(plan.max_cycles as i128);
        let reserve =
            storage::get_subscription_reserve(&env, &subscriber, &plan.token).saturating_add(total);
        storage::set_subscription_reserve(&env, &subscriber, &plan.token, reserve);
        let token_client = token::Client::new(&env, &plan.token);
        token_client.approve(
            &subscriber,
            &env.current_contract_address(),
            &reserve,
            &env.ledger().max_live_until_ledger(),
        );

        env.events().publish(
            ("lumenflow", "subscription_created"),
            (subscription_id, subscriber, merchant),
        );
        Ok(())
    }

    /// Charge one billing cycle of an active subscription.
    ///
    /// Transfers the plan amount from the subscriber to the merchant only if the
    /// billing interval has elapsed since the last charge (or since subscribing)
    /// and the subscription has cycles remaining. The transfer draws on the
    /// allowance granted at subscribe time. Reaching `max_cycles` marks the
    /// subscription `Completed`.
    ///
    /// # Arguments
    /// * `merchant` - Must be the merchant on the subscription. Must sign the call.
    /// * `subscription_id` - Identifier of the subscription to charge.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::SubscriptionNotFound`] - no subscription exists with
    ///   `subscription_id`.
    /// * [`PaymentError::Unauthorized`] - `merchant` is not the subscription's merchant.
    /// * [`PaymentError::SubscriptionNotActive`] - the subscription was cancelled.
    /// * [`PaymentError::SubscriptionPlanNotFound`] - the underlying plan record
    ///   no longer exists.
    /// * [`PaymentError::TokenNotAllowed`] - the plan's token has since been
    ///   removed from the allow-list.
    /// * [`PaymentError::MerchantNotFound`] - the merchant record no longer exists.
    /// * [`PaymentError::MerchantInactive`] - the merchant has been deactivated.
    /// * [`PaymentError::SubscriptionMaxCyclesReached`] - all cycles have been charged.
    /// * [`PaymentError::SubscriptionNotDue`] - `next_due_at` has not yet passed.
    pub fn charge_subscription(
        env: Env,
        subscription_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;

        let mut sub = storage::get_subscription(&env, &subscription_id)
            .ok_or(PaymentError::SubscriptionNotFound)?;
        if !matches!(sub.status, SubscriptionStatus::Active) {
            return Err(PaymentError::SubscriptionNotActive);
        }

        let now = env.ledger().timestamp();
        if now < sub.next_due_at {
            return Err(PaymentError::SubscriptionNotDue);
        }

        let plan = storage::get_subscription_plan(&env, &sub.plan_id)
            .ok_or(PaymentError::SubscriptionPlanNotFound)?;

        // Re-checked at charge time, matching the one-off payment paths: an
        // admin deactivating the merchant or delisting the token must also
        // stop recurring charges.
        if !storage::is_token_allowed(&env, &plan.token) {
            return Err(PaymentError::TokenNotAllowed);
        }
        let m = storage::get_merchant(&env, &sub.merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !m.active {
            return Err(PaymentError::MerchantInactive);
        }

        // transfer_from consumes the allowance; keep the reserve in step
        let reserve = storage::get_subscription_reserve(&env, &sub.subscriber, &plan.token)
            .saturating_sub(plan.amount);
        storage::set_subscription_reserve(&env, &sub.subscriber, &plan.token, reserve);

        let token_client = token::Client::new(&env, &plan.token);
        let transfer_result = token_client.try_transfer_from(
            &env.current_contract_address(),
            &sub.subscriber,
            &sub.merchant,
            &plan.amount,
        );

        if transfer_result.is_err() {
            // Insufficient balance / allowance: mark the subscription past due
            // so off-chain monitors can surface the failure, then report it.
            sub.status = SubscriptionStatus::PastDue;
            storage::set_subscription(&env, &sub);
            return Err(PaymentError::InsufficientBalance);
        }

        // Effects after a successful interaction.
        sub.cycles_charged += 1;
        sub.last_charged_at = now;
        sub.next_due_at = now.saturating_add(plan.interval_secs);
        if sub.cycles_charged >= plan.max_cycles {
            sub.status = SubscriptionStatus::Completed;
        }
        storage::set_subscription(&env, &sub);

        env.events().publish(
            ("lumenflow", "subscription_charged"),
            (subscription_id, sub.cycles_charged, plan.amount),
        );
        Ok(())
    }

    /// Suspend a subscription while a failed charge is being sorted out.
    ///
    /// Only the merchant can suspend, and only an `Active` or `PastDue`
    /// subscription can be suspended. No billing cycle is charged while the
    /// subscription is `Suspended`.
    ///
    /// # Arguments
    /// * `caller` - The subscription's merchant. Must sign.
    /// * `subscription_id` - ID of the subscription to suspend.
    pub fn suspend_subscription(
        env: Env,
        caller: Address,
        subscription_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let mut sub = storage::get_subscription(&env, &subscription_id)
            .ok_or(PaymentError::SubscriptionNotFound)?;
        if caller != sub.merchant {
            return Err(PaymentError::Unauthorized);
        }
        if !matches!(
            sub.status,
            SubscriptionStatus::Active | SubscriptionStatus::PastDue
        ) {
            return Err(PaymentError::SubscriptionNotActive);
        }

        sub.status = SubscriptionStatus::Suspended;
        storage::set_subscription(&env, &sub);

        env.events().publish(
            ("lumenflow", "subscription_suspended"),
            (subscription_id, sub.merchant, sub.subscriber),
        );
        Ok(())
    }

    /// Resume a suspended subscription.
    ///
    /// Returns the subscription to `Active`, so the next billing cycle is
    /// charged once its due date has passed. Only the merchant can resume, and
    /// only a `Suspended` subscription can be resumed.
    ///
    /// # Arguments
    /// * `caller` - The subscription's merchant. Must sign.
    /// * `subscription_id` - ID of the subscription to resume.
    pub fn resume_subscription(
        env: Env,
        caller: Address,
        subscription_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let mut sub = storage::get_subscription(&env, &subscription_id)
            .ok_or(PaymentError::SubscriptionNotFound)?;
        if caller != sub.merchant {
            return Err(PaymentError::Unauthorized);
        }
        if !matches!(sub.status, SubscriptionStatus::Suspended) {
            return Err(PaymentError::SubscriptionNotActive);
        }

        sub.status = SubscriptionStatus::Active;
        storage::set_subscription(&env, &sub);

        env.events().publish(
            ("lumenflow", "subscription_resumed"),
            (subscription_id, sub.merchant, sub.subscriber),
        );
        Ok(())
    }

    /// Cancel an active subscription. No further charges are possible.
    ///
    /// The uncharged cycles are released from the subscriber's tracked reserve.
    /// When the subscriber is the caller, the token allowance is also
    /// re-approved down to the reserve still backing their other active
    /// subscriptions (zero if none). A merchant-initiated cancel cannot shrink
    /// the allowance (approve needs the subscriber's auth); the subscriber
    /// clears the residual with [`Self::renew_subscription_allowance`].
    ///
    /// # Arguments
    /// * `caller` - Must be the subscription's merchant or subscriber. Must sign
    ///   the call.
    /// * `subscription_id` - Identifier of the subscription to cancel.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::SubscriptionNotFound`] - no subscription exists with
    ///   `subscription_id`.
    /// * [`PaymentError::Unauthorized`] - `caller` is neither the merchant nor
    ///   the subscriber.
    /// * [`PaymentError::SubscriptionNotActive`] - the subscription is already
    ///   cancelled or completed.
    /// * [`PaymentError::SubscriptionPlanNotFound`] - the underlying plan record
    ///   no longer exists.
    /// Cancel an active subscription, applying the merchant's proration policy
    /// if the subscriber requests it (Issue #1610).
    ///
    /// Three policies are supported, configured per-merchant via
    /// `set_proration_policy`:
    ///
    /// - `NoRefund` (default) — no refund issued; subscriber retains access for
    ///   the remainder of the paid cycle.
    /// - `Prorate` — if `request_proration` is `true` and the caller is the
    ///   subscriber, the unused portion of the current cycle is refunded:
    ///   `refund = plan_amount × (remaining_secs / interval_secs)`.
    /// - `GracePeriod(secs)` — no refund, but no further charges for `secs`
    ///   seconds after cancellation.
    ///
    /// # Arguments
    /// * `caller` - Subscriber, merchant, or admin. Must sign.
    /// * `subscription_id` - ID of the subscription to cancel.
    /// * `request_proration` - When `true` and the merchant's policy is
    ///   `Prorate`, a proportional refund is transferred to the subscriber.
    ///   Ignored under `NoRefund` and `GracePeriod` policies.
    pub fn cancel_subscription(
        env: Env,
        caller: Address,
        subscription_id: String,
        request_proration: bool,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let mut sub = storage::get_subscription(&env, &subscription_id)
            .ok_or(PaymentError::SubscriptionNotFound)?;
        if caller != sub.merchant && caller != sub.subscriber {
            return Err(PaymentError::Unauthorized);
        }
        if !matches!(sub.status, SubscriptionStatus::Active) {
            return Err(PaymentError::SubscriptionNotActive);
        }

        let plan = storage::get_subscription_plan(&env, &sub.plan_id)
            .ok_or(PaymentError::SubscriptionPlanNotFound)?;

        // ── Proration logic (Issue #1610) ─────────────────────────────────────
        let policy = storage::get_proration_policy(&env, &sub.merchant);
        let proration_refund: i128 = match &policy {
            ProrationPolicy::Prorate if request_proration && caller == sub.subscriber => {
                // Remaining seconds in the current cycle.
                let now = env.ledger().timestamp();
                let cycle_elapsed = now.saturating_sub(sub.last_charged_at);
                let remaining_secs = plan.interval_secs.saturating_sub(cycle_elapsed);
                if remaining_secs > 0 && plan.interval_secs > 0 {
                    // Integer arithmetic: multiply first to preserve precision.
                    plan.amount
                        .saturating_mul(remaining_secs as i128)
                        / (plan.interval_secs as i128)
                } else {
                    0
                }
            }
            _ => 0,
        };

        sub.status = SubscriptionStatus::Cancelled;
        storage::set_subscription(&env, &sub);

        let remaining = plan
            .amount
            .saturating_mul((plan.max_cycles - sub.cycles_charged) as i128);
        let reserve = storage::get_subscription_reserve(&env, &sub.subscriber, &plan.token)
            .saturating_sub(remaining);
        storage::set_subscription_reserve(&env, &sub.subscriber, &plan.token, reserve);

        // Issue proration refund from the contract's held reserve if applicable.
        if proration_refund > 0 {
            token::Client::new(&env, &plan.token).transfer(
                &env.current_contract_address(),
                &sub.subscriber,
                &proration_refund,
            );
            env.events().publish(
                ("lumenflow", "subscription_prorated"),
                (subscription_id.clone(), sub.subscriber.clone(), proration_refund),
            );
        }

        // Shrinking the allowance needs the subscriber's auth, so it can only
        // happen on subscriber-initiated cancels.
        if caller == sub.subscriber {
            token::Client::new(&env, &plan.token).approve(
                &sub.subscriber,
                &env.current_contract_address(),
                &reserve,
                &env.ledger().max_live_until_ledger(),
            );
        }

        env.events().publish(
            ("lumenflow", "subscription_cancelled"),
            (subscription_id, caller),
        );
        Ok(())
    }

    /// Configure the proration policy applied when subscribers cancel
    /// mid-cycle (Issue #1610).
    ///
    /// Only the merchant that owns the subscriptions may set their own policy.
    ///
    /// # Arguments
    /// * `merchant` - Merchant address (must sign).
    /// * `policy` - One of `NoRefund`, `Prorate`, or `GracePeriod(secs)`.
    ///
    /// # Errors
    /// * [`PaymentError::MerchantNotFound`] — merchant is not registered.
    pub fn set_proration_policy(
        env: Env,
        merchant: Address,
        policy: ProrationPolicy,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        merchant.require_auth();
        storage::get_merchant(&env, &merchant)
            .ok_or(PaymentError::MerchantNotFound)?;
        storage::set_proration_policy(&env, &merchant, &policy);
        env.events()
            .publish(("lumenflow", "proration_policy_set"), (merchant, policy));
        Ok(())
    }

    /// Get the proration policy configured for a merchant.
    ///
    /// Returns `ProrationPolicy::NoRefund` if the merchant has not set a policy.
    pub fn get_proration_policy(
        env: Env,
        merchant: Address,
    ) -> ProrationPolicy {
        storage::get_proration_policy(&env, &merchant)
    }

    /// Re-approve the contract's token allowance to exactly the reserve backing
    /// `subscriber`'s active subscriptions in `token` (zero if none).
    ///
    /// Two uses: refreshing the allowance expiry, which is capped by the
    /// network's maximum entry TTL and can lapse before a long subscription
    /// finishes, and clearing residual allowance left behind by a
    /// merchant-initiated cancel.
    ///
    /// # Arguments
    /// * `subscriber` - Owner of the allowance. Must sign the call.
    /// * `token` - Token contract the allowance is held in.
    ///
    /// # Returns
    /// `Ok(())` on success.
    pub fn renew_subscription_allowance(
        env: Env,
        subscriber: Address,
        token: Address,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        subscriber.require_auth();

        let reserve = storage::get_subscription_reserve(&env, &subscriber, &token);
        token::Client::new(&env, &token).approve(
            &subscriber,
            &env.current_contract_address(),
            &reserve,
            &env.ledger().max_live_until_ledger(),
        );
        Ok(())
    }

    /// Get a subscription plan by ID.
    ///
    /// # Errors
    /// * [`PaymentError::SubscriptionPlanNotFound`] - no plan exists with `plan_id`.
    pub fn get_subscription_plan(
        env: Env,
        plan_id: String,
    ) -> Result<SubscriptionPlan, PaymentError> {
        storage::get_subscription_plan(&env, &plan_id).ok_or(PaymentError::SubscriptionPlanNotFound)
    }

    /// Get a subscription by ID.
    ///
    /// # Errors
    /// * [`PaymentError::SubscriptionNotFound`] - no subscription exists with
    ///   `subscription_id`.
    pub fn get_subscription(
        env: Env,
        subscription_id: String,
    ) -> Result<Subscription, PaymentError> {
        storage::get_subscription(&env, &subscription_id).ok_or(PaymentError::SubscriptionNotFound)
    }

    // ── Escrow ────────────────────────────────────────────────────────────────

    /// Lock funds in a time-locked escrow.
    ///
    /// Transfers `amount` tokens from `payer` into the contract's own address
    /// where they remain frozen until `unlock_at`. The payer may cancel before
    /// `unlock_at`; the merchant may release after it.
    ///
    /// # Arguments
    /// * `payer` - Address funding the escrow. Must sign the call.
    /// * `merchant` - Registered, active merchant that will receive funds on release.
    /// * `amount` - Positive token amount to lock.
    /// * `token` - Allowed token contract address.
    /// * `unlock_at` - Unix timestamp after which the escrow can be released.
    /// * `order_id` - Unique, non-empty identifier for this escrow.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` is not positive.
    /// * [`PaymentError::InvalidInput`] — `order_id` is empty or `unlock_at` is in the past.
    /// * [`PaymentError::TokenNotAllowed`] — `token` is not on the allow-list.
    /// * [`PaymentError::EscrowAlreadyExists`] — an escrow with `order_id` already exists.
    /// * [`PaymentError::MerchantNotFound`] — no merchant registered at `merchant`.
    /// * [`PaymentError::MerchantInactive`] — the merchant has been deactivated.
    pub fn create_escrow(
        env: Env,
        payer: Address,
        merchant: Address,
        amount: i128,
        token: Address,
        unlock_at: u64,
        order_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();
        require_positive(amount)?;
        require_valid_id(&order_id)?;

        let now = env.ledger().timestamp();
        if unlock_at <= now {
            return Err(PaymentError::InvalidInput);
        }

        // Enforce the minimum lock period (issue #1624). A per-merchant override
        // takes precedence over the global default.
        let effective_min_lock = storage::get_escrow_min_lock(&env, &merchant)
            .filter(|secs| *secs > 0)
            .unwrap_or(MIN_LOCK_SECS);
        if unlock_at.saturating_sub(now) < effective_min_lock {
            return Err(PaymentError::LockPeriodTooShort);
        }

        if !storage::is_token_allowed(&env, &token) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if storage::get_escrow(&env, &order_id).is_some() {
            return Err(PaymentError::EscrowAlreadyExists);
        }

        let m = storage::get_merchant(&env, &merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !m.active {
            return Err(PaymentError::MerchantInactive);
        }

        // ── Effects: record the escrow as Locked before moving any funds ──
        let escrow = EscrowRecord {
            order_id: order_id.clone(),
            payer: payer.clone(),
            merchant,
            token: token.clone(),
            amount,
            unlock_at,
            status: EscrowStatus::Locked,
            created_at: now,
        };
        storage::set_escrow(&env, &escrow);

        // ── Interactions: lock funds by transferring from payer into this contract ──
        // Issue #1507: state finalized before external token transfer (CEI)
        let token_client = token::Client::new(&env, &token);
        token_client.transfer(&payer, &env.current_contract_address(), &amount);

        env.events()
            .publish(("lumenflow", "escrow_created"), (order_id, amount));
        Ok(())
    }

    /// Release escrowed funds to the merchant after the unlock time.
    ///
    /// Can be called by anyone once `unlock_at` has passed; funds go to the merchant.
    ///
    /// # Arguments
    /// * `order_id` - The escrow to release.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no escrow exists with `order_id`.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — escrow is not in `Locked` state.
    /// * [`PaymentError::EscrowNotUnlocked`] — `unlock_at` timestamp has not yet passed.
    pub fn release_escrow(env: Env, order_id: String) -> Result<(), PaymentError> {
        require_not_paused(&env)?;

        let mut escrow =
            storage::get_escrow(&env, &order_id).ok_or(PaymentError::EscrowNotFound)?;

        if !matches!(escrow.status, EscrowStatus::Locked) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        let now = env.ledger().timestamp();
        if now < escrow.unlock_at {
            return Err(PaymentError::EscrowNotUnlocked);
        }

        // Reentrancy guard
        let lock_key = soroban_sdk::Symbol::new(&env, "reentrancy_lock");
        if env.storage().instance().get::<_, bool>(&lock_key).unwrap_or(false) {
            return Err(PaymentError::Reentrancy);
        }
        env.storage().instance().set(&lock_key, &true);

        // Effects before interaction
        escrow.status = EscrowStatus::Released;
        storage::set_escrow(&env, &escrow);

        // Transfer funds from contract to merchant
        let token_client = token::Client::new(&env, &escrow.token);
        token_client.transfer(
            &env.current_contract_address(),
            &escrow.merchant,
            &escrow.amount,
        );

        env.storage().instance().set(&soroban_sdk::Symbol::new(&env, "reentrancy_lock"), &false);
        env.events()
            .publish(("lumenflow", "escrow_released"), (order_id, escrow.amount));
        Ok(())
    }

    /// Cancel an escrow and return funds to the payer — only before the unlock time.
    ///
    /// Only the original payer may cancel. After `unlock_at` has passed the
    /// escrow can no longer be cancelled; call `release_escrow` instead.
    ///
    /// # Arguments
    /// * `payer` - Must be the payer who created the escrow. Must sign the call.
    /// * `order_id` - The escrow to cancel.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no escrow exists with `order_id`.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — escrow is not in `Locked` state.
    /// * [`PaymentError::EscrowUnauthorised`] — caller is not the escrow payer.
    /// * [`PaymentError::EscrowLockExpired`] — `unlock_at` has already passed.
    pub fn cancel_escrow_before_lock(
        env: Env,
        payer: Address,
        order_id: String,
    ) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        payer.require_auth();

        let mut escrow =
            storage::get_escrow(&env, &order_id).ok_or(PaymentError::EscrowNotFound)?;

        if !matches!(escrow.status, EscrowStatus::Locked) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        if escrow.payer != payer {
            return Err(PaymentError::EscrowUnauthorised);
        }

        let now = env.ledger().timestamp();
        if now >= escrow.unlock_at {
            return Err(PaymentError::EscrowLockExpired);
        }

        // Effects before interaction
        escrow.status = EscrowStatus::Cancelled;
        storage::set_escrow(&env, &escrow);

        // Return funds to payer
        let token_client = token::Client::new(&env, &escrow.token);
        token_client.transfer(
            &env.current_contract_address(),
            &escrow.payer,
            &escrow.amount,
        );

        env.events()
            .publish(("lumenflow", "escrow_cancelled"), (order_id, escrow.amount));
        Ok(())
    }

    /// Retrieve an escrow record by order ID.
    ///
    /// # Arguments
    /// * `order_id` - The unique escrow identifier.
    ///
    /// # Returns
    /// The [`EscrowRecord`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no escrow exists with `order_id`.
    pub fn get_escrow(env: Env, order_id: String) -> Result<EscrowRecord, PaymentError> {
        let escrow =
            storage::get_escrow(&env, &order_id).ok_or(PaymentError::EscrowNotFound)?;
        Self::maybe_emit_escrow_expiry_warning(&env, &escrow);
        Ok(escrow)
    }

    /// Emit an `escrow_expiry_warning` event once an escrow enters the warning window
    /// (issue #1623). The warning is emitted at most once per escrow.
    fn maybe_emit_escrow_expiry_warning(env: &Env, escrow: &EscrowRecord) {
        if !matches!(escrow.status, EscrowStatus::Locked) {
            return;
        }
        if storage::is_escrow_warning_emitted(env, &escrow.order_id) {
            return;
        }

        let now = env.ledger().timestamp();
        if escrow.unlock_at <= now {
            return;
        }

        let lead_time = storage::get_escrow_warning_lead_time(env)
            .unwrap_or(DEFAULT_WARNING_LEAD_TIME);

        if escrow.unlock_at - now <= lead_time {
            storage::set_escrow_warning_emitted(env, &escrow.order_id);
            let event = EscrowExpiryWarningEvent {
                order_id: escrow.order_id.clone(),
                payer: escrow.payer.clone(),
                merchant: escrow.merchant.clone(),
                amount: escrow.amount,
                unlock_at: escrow.unlock_at,
                warning_lead_time: lead_time,
                timestamp: now,
            };
            env.events()
                .publish(("lumenflow", "escrow_expiry_warning"), event);
        }
    }

    // ── Payer payment summary (Issue #1629) ───────────────────────────────────

    /// Return an aggregated summary of all payments made by `payer`.
    ///
    /// Public read — no authorisation required. Computed from live storage on
    /// every call (never cached).
    ///
    /// # Arguments
    /// * `payer` - The address whose payment history should be summarised.
    ///
    /// # Returns
    /// A [`PayerPaymentSummary`] with total paid, refunded, pending and payment count.
    pub fn get_payer_payment_summary(env: Env, payer: Address) -> PayerPaymentSummary {
        storage::get_payer_payment_summary(&env, &payer)
    }

    /// List all active (locked) escrows, paginated and sorted by `unlock_at` ascending.
    ///
    /// Only escrows whose status is [`EscrowStatus::Locked`] are returned. The
    /// results are ordered so that the soonest-expiring escrows appear first,
    /// which helps operators spot stuck or dormant funds.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator address. Must sign the call.
    /// * `page` - Zero-based page index.
    /// * `limit` - Maximum number of records per page (must be > 0).
    ///
    /// # Returns
    /// A `Vec<EscrowRecord>` containing the requested page of locked escrows.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `limit` is zero.
    pub fn list_active_escrows(
        env: Env,
        admin: Address,
        page: u32,
        limit: u32,
    ) -> Result<Vec<EscrowRecord>, PaymentError> {
        require_admin(&env, &admin)?;
        require_valid_limit(limit)?;

        // Collect all locked escrows.
        let mut active: Vec<EscrowRecord> = Vec::new(&env);
        let order_ids = storage::get_escrow_order_ids(&env);
        for order_id in order_ids.iter() {
            if let Some(escrow) = storage::get_escrow(&env, &order_id) {
                if matches!(escrow.status, EscrowStatus::Locked) {
                    active.push_back(escrow);
                }
            }
        }

        // Insertion sort by `unlock_at` ascending (soonest expiring first).
        let len = active.len();
        let mut i: u32 = 1;
        while i < len {
            let current = active.get(i).unwrap();
            let mut j = i;
            while j > 0 {
                let prev = active.get(j - 1).unwrap();
                if prev.unlock_at > current.unlock_at {
                    active.set(j, prev);
                    j -= 1;
                } else {
                    break;
                }
            }
            active.set(j, current);
            i += 1;
        }

        // Apply pagination.
        let start = (page as u64).saturating_mul(limit as u64);
        let mut result: Vec<EscrowRecord> = Vec::new(&env);
        if start >= active.len() as u64 {
            return Ok(result);
        }
        let start = start as u32;
        let end = core::cmp::min(start.saturating_add(limit), active.len());
        let mut idx = start;
        while idx < end {
            result.push_back(active.get(idx).unwrap());
            idx += 1;
        }

        Ok(result)
    }

    // ── Conditional Escrow (Issue #1111) ──────────────────────────────────────

    /// Lock funds in a conditional escrow hold.
    ///
    /// Funds are transferred from `payer` to the contract and held until the
    /// designated `arbiter` calls [`escrow_release`], or until `timeout_at`
    /// passes (at which point the merchant or anyone can trigger release), or
    /// the `payer` cancels via [`escrow_cancel`] before `timeout_at`.
    ///
    /// The `condition_hash` is a SHA-256 commitment to an off-chain condition
    /// document (e.g. a delivery confirmation hash). It is stored immutably
    /// for auditability but is not evaluated inside the contract.
    ///
    /// # Arguments
    /// * `payer` - The address funding the escrow. Must sign the call.
    /// * `escrow_id` - Unique identifier for this hold. Max 64 characters.
    /// * `merchant` - Registered, active merchant that receives funds on release.
    /// * `token` - Allowed token contract address.
    /// * `amount` - Positive amount in stroops.
    /// * `condition_hash` - SHA-256 hash of the off-chain condition (32 bytes).
    /// * `arbiter` - Address authorised to call `escrow_release` before timeout.
    /// * `timeout_at` - Unix timestamp after which anyone can trigger release.
    ///
    /// # Returns
    /// The created [`EscrowHold`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::InvalidAmount`] — `amount` ≤ 0.
    /// * [`PaymentError::InvalidInput`] — `escrow_id` empty, `timeout_at` in the past,
    ///   or `condition_hash` is not exactly 32 bytes.
    /// * [`PaymentError::TokenNotAllowed`] — `token` not on the allow-list.
    /// * [`PaymentError::ConflictingEscrowId`] — a hold with `escrow_id` already exists
    ///   but was created with different parameters.
    /// * [`PaymentError::MerchantNotFound`] — no merchant at `merchant`.
    /// * [`PaymentError::MerchantInactive`] — merchant is deactivated.
    ///
    /// # Idempotency
    /// Re-submitting the same `escrow_id` with identical parameters returns the
    /// existing [`EscrowHold`] without writing state or transferring funds again.
    pub fn escrow_hold(
        env: Env,
        payer: Address,
        escrow_id: String,
        merchant: Address,
        token: Address,
        amount: i128,
        condition_hash: Bytes,
        arbiter: Address,
        timeout_at: u64,
    ) -> Result<EscrowHold, PaymentError> {
        require_not_paused(&env)?;
        if storage::get_all_merchants_suspended(&env) {
            return Err(PaymentError::GlobalSuspension);
        }
        payer.require_auth();
        require_positive(amount)?;
        require_valid_id(&escrow_id)?;
        Self::require_merchant_active(&env, &merchant)?;

        // condition_hash must be exactly 32 bytes (SHA-256).
        if condition_hash.len() != 32 {
            return Err(PaymentError::InvalidInput);
        }

        let now = env.ledger().timestamp();
        if timeout_at <= now {
            return Err(PaymentError::InvalidInput);
        }

        if !storage::is_token_allowed(&env, &token) {
            return Err(PaymentError::TokenNotAllowed);
        }

        if let Some(existing) = storage::get_escrow_hold(&env, &escrow_id) {
            if existing.payer == payer
                && existing.merchant == merchant
                && existing.token == token
                && existing.amount == amount
                && existing.condition_hash == condition_hash
                && existing.arbiter == arbiter
                && existing.timeout_at == timeout_at
            {
                return Ok(existing);
            }
            return Err(PaymentError::ConflictingEscrowId);
        }

        let m = storage::get_merchant(&env, &merchant).ok_or(PaymentError::MerchantNotFound)?;
        if !m.active {
            return Err(PaymentError::MerchantInactive);
        }

        // ── Effects: record the hold as Held before moving any funds ──
        let hold = EscrowHold {
            escrow_id: escrow_id.clone(),
            payer: payer.clone(),
            merchant: merchant.clone(),
            token: token.clone(),
            amount,
            condition_hash: condition_hash.clone(),
            arbiter,
            timeout_at,
            status: EscrowHoldStatus::Held,
            created_at: now,
        };
        storage::set_escrow_hold(&env, &hold);

        // ── Interactions: lock funds by transferring from payer into this contract ──
        // Issue #1507: state finalized before external token transfer (CEI)
        let token_client = token::Client::new(&env, &token);
        token_client.transfer(&payer, &env.current_contract_address(), &amount);

        env.events().publish(
            ("lumenflow", "escrow_held"),
            (escrow_id, payer, merchant, amount, condition_hash),
        );
        Ok(hold)
    }

    /// Release a conditional escrow hold to the merchant.
    ///
    /// Can be called by the `arbiter` at any time, or by anyone once `timeout_at`
    /// has passed (fallback timeout release).
    ///
    /// # Arguments
    /// * `caller` - The address triggering the release. Must sign the call.
    ///   Must be the arbiter, or the call must be after `timeout_at`.
    /// * `escrow_id` - The escrow to release.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no hold with `escrow_id`.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — hold is not in `Held` state.
    /// * [`PaymentError::EscrowNotUnlocked`] — caller is not arbiter and `timeout_at` has not passed.
    /// * [`PaymentError::Unauthorized`] — caller is not the arbiter and timeout has not elapsed.
    pub fn escrow_release(env: Env, caller: Address, escrow_id: String) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let mut hold =
            storage::get_escrow_hold(&env, &escrow_id).ok_or(PaymentError::EscrowNotFound)?;

        if !matches!(hold.status, EscrowHoldStatus::Held) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        let now = env.ledger().timestamp();
        let is_arbiter = hold.arbiter == caller;
        let timeout_passed = now >= hold.timeout_at;

        if !is_arbiter && !timeout_passed {
            return Err(PaymentError::EscrowNotUnlocked);
        }

        // Reentrancy guard
        let lock_key = soroban_sdk::Symbol::new(&env, "reentrancy_lock");
        if env.storage().instance().get::<_, bool>(&lock_key).unwrap_or(false) {
            return Err(PaymentError::Reentrancy);
        }
        env.storage().instance().set(&lock_key, &true);

        // Effects before interactions.
        hold.status = EscrowHoldStatus::Released;
        storage::set_escrow_hold(&env, &hold);

        // Transfer funds from contract to merchant.
        let token_client = token::Client::new(&env, &hold.token);
        token_client.transfer(
            &env.current_contract_address(),
            &hold.merchant,
            &hold.amount,
        );

        env.storage().instance().set(&soroban_sdk::Symbol::new(&env, "reentrancy_lock"), &false);
        env.events().publish(
            ("lumenflow", "escrow_released"),
            (escrow_id, hold.merchant, hold.amount),
        );
        Ok(())
    }

    /// Cancel a conditional escrow hold and return funds to the payer.
    ///
    /// Only the original `payer` may cancel, and only **before** `timeout_at`.
    /// After the timeout the funds can only be released via [`escrow_release`].
    ///
    /// # Arguments
    /// * `caller` - Must be the payer who created the hold. Must sign the call.
    /// * `escrow_id` - The escrow to cancel.
    ///
    /// # Returns
    /// `Ok(())` on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no hold with `escrow_id`.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — hold is not in `Held` state.
    /// * [`PaymentError::EscrowUnauthorised`] — caller is not the payer.
    /// * [`PaymentError::EscrowLockExpired`] — `timeout_at` has passed; use `escrow_release`.
    pub fn escrow_cancel(env: Env, caller: Address, escrow_id: String) -> Result<(), PaymentError> {
        require_not_paused(&env)?;
        caller.require_auth();

        let mut hold =
            storage::get_escrow_hold(&env, &escrow_id).ok_or(PaymentError::EscrowNotFound)?;

        if !matches!(hold.status, EscrowHoldStatus::Held) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        if hold.payer != caller {
            return Err(PaymentError::EscrowUnauthorised);
        }

        let now = env.ledger().timestamp();
        if now >= hold.timeout_at {
            return Err(PaymentError::EscrowLockExpired);
        }

        // Effects before interactions.
        hold.status = EscrowHoldStatus::Cancelled;
        storage::set_escrow_hold(&env, &hold);

        // Return funds to payer.
        let token_client = token::Client::new(&env, &hold.token);
        token_client.transfer(
            &env.current_contract_address(),
            &hold.payer,
            &hold.amount,
        );

        env.events().publish(
            ("lumenflow", "escrow_cancelled"),
            (escrow_id, hold.payer, hold.amount),
        );
        Ok(())
    }

    /// Retrieve a conditional escrow hold by escrow ID.
    ///
    /// # Arguments
    /// * `escrow_id` - The unique hold identifier.
    ///
    /// # Returns
    /// The [`EscrowHold`] on success.
    ///
    /// # Errors
    /// * [`PaymentError::EscrowNotFound`] — no hold with `escrow_id`.
    pub fn get_escrow_hold(env: Env, escrow_id: String) -> Result<EscrowHold, PaymentError> {
        storage::get_escrow_hold(&env, &escrow_id).ok_or(PaymentError::EscrowNotFound)
    }

    /// Return whether a merchant account is currently active.
    ///
    /// Returns `false` for unknown merchants as well as deactivated ones.
    pub fn is_merchant_active(env: Env, merchant: Address) -> bool {
        storage::get_merchant(&env, &merchant)
            .map(|m| m.active)
            .unwrap_or(false)
    }

    // ── Emergency Escrow Withdrawal (Issue #1511) ─────────────────────────────

    /// Set the governance treasury address for emergency withdrawals. Admin only.
    ///
    /// The treasury receives funds transferred via `emergency_withdraw`.  Must
    /// be called once before any emergency withdrawal can be executed.
    ///
    /// # Arguments
    /// * `admin` - Must be the contract administrator. Must sign the call.
    /// * `treasury` - The governance-controlled treasury address.
    pub fn set_treasury_address(
        env: Env,
        admin: Address,
        treasury: Address,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        storage::set_treasury_address(&env, &treasury);
        Ok(())
    }

    /// Set the emergency lock period in seconds (default 90 days). Admin only.
    ///
    /// Only escrows whose `created_at` is older than this period are eligible
    /// for emergency withdrawal.
    ///
    /// # Arguments
    /// * `admin` - Must be the contract administrator. Must sign the call.
    /// * `secs` - New lock period in seconds. Must be greater than zero.
    pub fn set_emergency_lock_period(
        env: Env,
        admin: Address,
        secs: u64,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;
        if secs == 0 {
            return Err(PaymentError::InvalidInput);
        }
        storage::set_emergency_lock_period(&env, secs);
        Ok(())
    }

    /// Record one admin's approval for an emergency withdrawal of a stuck escrow.
    ///
    /// At least `EMERGENCY_WITHDRAWAL_REQUIRED_APPROVALS` (default 3) distinct
    /// admins must approve before `emergency_withdraw` can execute. This
    /// function is intentionally separate so that multiple admins can approve
    /// asynchronously without coordinating a single transaction.
    ///
    /// # Arguments
    /// * `admin` - A contract administrator approving the withdrawal. Must sign.
    /// * `escrow_id` - The escrow order_id being approved for withdrawal.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::EscrowNotFound`] — no escrow with `escrow_id` exists.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — escrow is not in `Locked` state.
    /// * [`PaymentError::EmergencyAlreadyApproved`] — this admin already approved.
    pub fn approve_emergency_withdrawal(
        env: Env,
        admin: Address,
        escrow_id: String,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;

        let escrow =
            storage::get_escrow(&env, &escrow_id).ok_or(PaymentError::EscrowNotFound)?;
        if !matches!(escrow.status, EscrowStatus::Locked) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        let mut approvals = storage::get_emergency_withdrawal_approvals(&env, &escrow_id);
        for a in approvals.iter() {
            if a == admin {
                return Err(PaymentError::EmergencyAlreadyApproved);
            }
        }

        approvals.push_back(admin);
        storage::set_emergency_withdrawal_approvals(&env, &escrow_id, &approvals);
        Ok(())
    }

    /// Emergency-withdraw stuck escrow funds to the governance treasury.
    ///
    /// Can only be called when ALL of the following conditions are met:
    /// 1. Caller is the contract admin.
    /// 2. The escrow is still in `Locked` status (not already released/cancelled).
    /// 3. The escrow's `created_at` is older than `EMERGENCY_LOCK_PERIOD`
    ///    (default 90 days).
    /// 4. At least `EMERGENCY_WITHDRAWAL_REQUIRED_APPROVALS` (default 3) distinct
    ///    admins have called `approve_emergency_withdrawal` for this escrow_id.
    /// 5. A treasury address has been configured via `set_treasury_address`.
    ///
    /// On success the escrow status is set to `Cancelled` (funds are gone from
    /// the contract), the approval set is cleared, and an
    /// `EmergencyWithdrawalEvent` is emitted.
    ///
    /// # Arguments
    /// * `admin` - Must be the contract administrator. Must sign the call.
    /// * `escrow_id` - The escrow order_id to withdraw.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::EscrowNotFound`] — no escrow with `escrow_id` exists.
    /// * [`PaymentError::EscrowAlreadyFinalised`] — escrow is not in `Locked` state.
    /// * [`PaymentError::EmergencyLockPeriodNotMet`] — escrow is too recent.
    /// * [`PaymentError::EmergencyMultisigNotMet`] — insufficient admin approvals.
    /// * [`PaymentError::TreasuryNotSet`] — treasury address not configured.
    pub fn emergency_withdraw(
        env: Env,
        admin: Address,
        escrow_id: String,
    ) -> Result<(), PaymentError> {
        require_admin(&env, &admin)?;

        let mut escrow =
            storage::get_escrow(&env, &escrow_id).ok_or(PaymentError::EscrowNotFound)?;

        if !matches!(escrow.status, EscrowStatus::Locked) {
            return Err(PaymentError::EscrowAlreadyFinalised);
        }

        // Enforce minimum lock period before an emergency withdrawal is allowed.
        let now = env.ledger().timestamp();
        let lock_period = storage::get_emergency_lock_period(&env);
        if now.saturating_sub(escrow.created_at) < lock_period {
            return Err(PaymentError::EmergencyLockPeriodNotMet);
        }

        // Require sufficient multisig approvals from distinct admins.
        let approvals = storage::get_emergency_withdrawal_approvals(&env, &escrow_id);
        if approvals.len() < storage::EMERGENCY_WITHDRAWAL_REQUIRED_APPROVALS {
            return Err(PaymentError::EmergencyMultisigNotMet);
        }

        // Treasury must be configured.
        let treasury =
            storage::get_treasury_address(&env).ok_or(PaymentError::TreasuryNotSet)?;

        // Effects before interaction (checks-effects-interactions).
        let amount = escrow.amount;
        escrow.status = EscrowStatus::Cancelled;
        storage::set_escrow(&env, &escrow);
        storage::clear_emergency_withdrawal_approvals(&env, &escrow_id);

        // Transfer funds from contract to treasury.
        let token_client = token::Client::new(&env, &escrow.token);
        token_client.transfer(&env.current_contract_address(), &treasury, &amount);

        env.events().publish(
            ("lumenflow", "emergency_withdrawal"),
            crate::types::EmergencyWithdrawalEvent {
                escrow_id,
                amount,
                recipient: treasury,
            },
        );
        Ok(())
    }

    // ── Admin Audit Log (Issue #1115) ─────────────────────────────────────────

    /// Query the admin audit log filtered by ledger range.
    ///
    /// Returns up to `limit` entries (newest first) where the entry's
    /// `ledger_sequence` falls within `[from_ledger, to_ledger]`.
    ///
    /// # Arguments
    /// * `admin` - Must be the contract administrator. Must sign the call.
    /// * `from_ledger` - Start of the ledger range (inclusive).
    /// * `to_ledger` - End of the ledger range (inclusive). Pass `u32::MAX` for open-ended.
    /// * `limit` - Maximum entries to return (capped at 100).
    ///
    /// # Returns
    /// A `Vec<AdminAuditEntry>` (newest first).
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::InvalidInput`] — `from_ledger > to_ledger` or `limit` is 0.
    pub fn get_admin_audit_log(
        env: Env,
        admin: Address,
        from_ledger: u32,
        to_ledger: u32,
        limit: u32,
    ) -> Result<Vec<AdminAuditEntry>, PaymentError> {
        require_admin(&env, &admin)?;

        if from_ledger > to_ledger || limit == 0 {
            return Err(PaymentError::InvalidInput);
        }

        let effective_limit = limit.min(100);
        Ok(storage::query_admin_audit_log(&env, from_ledger, to_ledger, effective_limit))
    }

    /// Paginated view of the admin audit log (issue #1520).
    ///
    /// Returns up to `limit` entries starting at absolute index `start`, in
    /// ascending index order. Entries are append-only and can never be mutated
    /// or deleted.
    ///
    /// # Arguments
    /// * `admin` - Must be the contract administrator. Must sign the call.
    /// * `start` - Absolute index of the first entry to return.
    /// * `limit` - Maximum entries to return (capped at 100, must be > 0).
    ///
    /// # Returns
    /// A `Vec<AdminAuditEntry>`.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — caller is not the admin.
    /// * [`PaymentError::InvalidInput`] — `limit` is 0.
    pub fn get_admin_audit_log_page(
        env: Env,
        admin: Address,
        start: u32,
        limit: u32,
    ) -> Result<Vec<AdminAuditEntry>, PaymentError> {
        require_admin(&env, &admin)?;
        if limit == 0 {
            return Err(PaymentError::InvalidInput);
        }
        let effective_limit = limit.min(100);
        Ok(storage::get_admin_audit_page(&env, start, effective_limit))
    }

    // ── Merchant limit notifications (Issue #1649) ────────────────────────────

    /// Record a successful payment against a merchant's limit usage and emit a
    /// [`MerchantLimitApproachingEvent`] when usage reaches 80% of either the
    /// merchant's `max_payment_amount` or the configured rate-limit quota.
    ///
    /// The notification is emitted at most once per limit period; the
    /// deduplication flag is reset when the rate-limit window rolls over or
    /// when the corresponding limit is reconfigured.
    pub fn record_merchant_limit_usage(
        env: Env,
        merchant: Address,
        amount: i128,
    ) -> Result<(), PaymentError> {
        if amount < 0 {
            return Err(PaymentError::InvalidInput);
        }
        let current = storage::get_merchant_limit_usage(&env, &merchant);
        storage::set_merchant_limit_usage(&env, &merchant, current.saturating_add(amount));
        Self::check_merchant_limit_approaching(&env, &merchant);
        Ok(())
    }

    /// Read the current usage vs. limit for a merchant (issue #1649).
    ///
    /// Returns `(current_usage, max_payment_amount, rate_limit_count, rate_limit_quota)`.
    /// Used by the merchant dashboard to render the usage-vs-limit warning badge.
    pub fn get_merchant_limit_usage(
        env: Env,
        merchant: Address,
    ) -> (i128, i128, u32, u32) {
        let usage = storage::get_merchant_limit_usage(&env, &merchant);
        let max_amount = storage::get_merchant_max_payment_amount(&env, &merchant).unwrap_or(0);
        let window = storage::get_rate_limit_window(&env, &merchant);
        let current_window = env.ledger().sequence() / storage::RATE_LIMIT_WINDOW_LEDGERS;
        let rate_count = if window == current_window {
            storage::get_rate_limit_count(&env, &merchant)
        } else {
            0
        };
        let rate_quota = storage::get_rate_limit_per_window(&env);
        (usage, max_amount, rate_count, rate_quota)
    // ── Dispute listing (Issue #1666) ─────────────────────────────────────────

    /// List disputes for the admin review queue, optionally filtered by status.
    ///
    /// Admin only. Returns a paginated list of [`DisputeRecord`]s sorted by
    /// `opened_at` ascending (oldest first), with ties broken by `dispute_id`.
    ///
    /// # Arguments
    /// * `admin` - Must be the configured administrator. Must sign the call.
    /// * `status_filter` - Optional [`DisputeStatus`] to restrict results to a
    ///   single status (e.g. `Some(DisputeStatus::Open)` for the review queue).
    /// * `page` - Zero-based page index.
    /// * `limit` - Number of results per page; must be between 1 and 100 inclusive.
    ///
    /// # Returns
    /// A [`DisputePage`] containing the page's disputes, the total number of
    /// matching disputes after filtering, and the requested `page` and `limit`.
    /// When the page offset is at or beyond the total, `disputes` is empty.
    ///
    /// # Errors
    /// * [`PaymentError::Unauthorized`] — `admin` is not the configured administrator.
    /// * [`PaymentError::InvalidInput`] — `limit` is 0 or exceeds 100.
    pub fn list_disputes(
        env: Env,
        admin: Address,
        status_filter: Option<DisputeStatus>,
        page: u32,
        limit: u32,
    ) -> Result<DisputePage, PaymentError> {
        require_admin_rate_limited(&env, &admin)?;
        require_valid_limit(limit)?;

        let all = storage::get_all_disputes(&env);

        // Filter by status when requested.
        let mut filtered: Vec<DisputeRecord> = Vec::new(&env);
        for d in all.iter() {
            let matches = match &status_filter {
                Some(s) => d.status == *s,
                None => true,
            };
            if matches {
                filtered.push_back(d);
            }
        }

        // Stable insertion sort by `opened_at` ascending, tie-break by `dispute_id`.
        let len = filtered.len();
        let mut i: u32 = 1;
        while i < len {
            let key = filtered.get(i).unwrap();
            let mut j = i;
            while j > 0 {
                let prev = filtered.get(j - 1).unwrap();
                let prev_after_key = prev.opened_at > key.opened_at
                    || (prev.opened_at == key.opened_at && prev.dispute_id > key.dispute_id);
                if !prev_after_key {
                    break;
                }
                filtered.set(j, &prev);
                filtered.set(j - 1, &key);
                j -= 1;
            }
            i += 1;
        }

        let total = filtered.len();
        let offset = page.saturating_mul(limit);
        let mut disputes: Vec<DisputeRecord> = Vec::new(&env);
        if offset < total {
            let end = offset.saturating_add(limit).min(total);
            let mut idx = offset;
            while idx < end {
                if let Some(d) = filtered.get(idx) {
                    disputes.push_back(d);
                }
                idx += 1;
            }
        }

        Ok(DisputePage {
            disputes,
            total,
            page,
            limit,
        })
    }
}

#[cfg(test)]
mod admin_rotation_tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger};

    fn setup() -> (Env, PaymentProcessingContractClient<'static>, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PaymentProcessingContract, ());
        let client = PaymentProcessingContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        client.set_admin(&admin);
        (env, client, admin)
    }

    #[test]
    fn rotate_admin_requires_quorum() {
        let (env, client, admin) = setup();
        let s2 = Address::generate(&env);
        let s3 = Address::generate(&env);
        let new_admin = Address::generate(&env);

        let mut signers = Vec::new(&env);
        signers.push_back(admin.clone());
        signers.push_back(s2.clone());
        signers.push_back(s3.clone());
        client.set_admin_rotation_config(&admin, &signers, &2);

        // First approval does not finalize.
        client.rotate_admin(&admin, &new_admin);
        assert_eq!(client.get_admin(), admin);

        // Second approval reaches quorum and finalizes.
        client.rotate_admin(&s2, &new_admin);
        assert_eq!(client.get_admin(), new_admin);
    }

    #[test]
    fn rotate_admin_expires_after_48h() {
        let (env, client, admin) = setup();
        let s2 = Address::generate(&env);
        let s3 = Address::generate(&env);
        let new_admin = Address::generate(&env);

        let mut signers = Vec::new(&env);
        signers.push_back(admin.clone());
        signers.push_back(s2.clone());
        signers.push_back(s3.clone());
        client.set_admin_rotation_config(&admin, &signers, &2);

        client.rotate_admin(&admin, &new_admin);

        // Advance past 48h expiry.
        env.ledger().with_mut(|l| {
            l.timestamp += ADMIN_ROTATION_EXPIRY_SECS + 1;
        });

        // Approval after expiry starts a fresh rotation and does not finalize.
        client.rotate_admin(&s2, &new_admin);
        assert_eq!(client.get_admin(), admin);
    }

    #[test]
    fn cancel_admin_rotation_by_signer() {
        let (env, client, admin) = setup();
        let s2 = Address::generate(&env);
        let s3 = Address::generate(&env);
        let new_admin = Address::generate(&env);

        let mut signers = Vec::new(&env);
        signers.push_back(admin.clone());
        signers.push_back(s2.clone());
        signers.push_back(s3.clone());
        client.set_admin_rotation_config(&admin, &signers, &2);

        client.rotate_admin(&admin, &new_admin);
        client.cancel_admin_rotation(&s2);

        // After cancellation, a single approval does not finalize.
        client.rotate_admin(&s2, &new_admin);
        assert_eq!(client.get_admin(), admin);
    }

    #[test]
    fn rotate_admin_logged_in_audit_log() {
        let (env, client, admin) = setup();
        let s2 = Address::generate(&env);
        let s3 = Address::generate(&env);
        let new_admin = Address::generate(&env);

        let mut signers = Vec::new(&env);
        signers.push_back(admin.clone());
        signers.push_back(s2.clone());
        signers.push_back(s3.clone());
        client.set_admin_rotation_config(&admin, &signers, &2);

        client.rotate_admin(&admin, &new_admin);
        client.rotate_admin(&s2, &new_admin);

        let entries = client.get_admin_audit_log(&new_admin, &0, &u32::MAX, &100);
        assert!(entries.len() >= 1);
    }
}
