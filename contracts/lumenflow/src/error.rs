use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum PaymentError {
    // Auth
    /// The caller is not authorized to perform the action. Remediation: Ensure the caller has signed the transaction and has the required role (e.g., admin, merchant).
    Unauthorized = 1,
    /// The contract administrator has already been initialized. Remediation: Admin initialization can only happen once.
    AdminAlreadySet = 2,
    /// The provided admin address is invalid. Remediation: Ensure a valid Stellar address is passed.
    InvalidAdminAddress = 3,
    /// The provided nonce does not match the expected value. Remediation: Fetch the current nonce and increment by 1.
    InvalidNonce = 4,
    /// The address is temporarily locked out due to too many failed authentication attempts.
    /// Remediation: Wait ~83 minutes for the lockout to expire, or ask an admin to call
    /// `reset_auth_lockout` to clear it immediately.
    AuthLockedOut = 5,

    // Merchant
    /// The requested merchant profile does not exist. Remediation: Check the merchant address and ensure the merchant is registered.
    MerchantNotFound = 10,
    /// A merchant profile already exists for the given address. Remediation: Use the existing profile or use a different address.
    MerchantAlreadyRegistered = 11,
    /// The merchant profile is deactivated. Remediation: An admin must reactivate the merchant profile to resume operations.
    MerchantInactive = 12,
    /// The maximum number of registered merchants has been reached. Remediation: An admin can raise the cap via `set_merchant_cap`.
    MerchantLimitExceeded = 13,
    /// The merchant cannot be deactivated because pending payments or locked escrows still exist.
    /// Remediation: Settle or complete all `Pending` payments and release or cancel all `Locked`
    /// escrows before calling `deactivate_merchant` again.
    MerchantDeactivationBlocked = 14,

    // Payment
    /// The specified payment was not found. Remediation: Verify the payment ID or order ID.
    PaymentNotFound = 20,
    /// A payment with the given order ID already exists. Remediation: Use a unique order ID for each payment.
    PaymentAlreadyExists = 21,
    /// The payment amount is zero or negative. Remediation: Provide a positive, non-zero amount.
    InvalidAmount = 22,
    /// The provided Ed25519 signature is invalid or does not match the payload. Remediation: Ensure the payload is correctly constructed and signed with the correct private key.
    InvalidSignature = 23,
    /// The payment request has expired. Remediation: Create a new payment request.
    PaymentExpired = 24,
    /// The payment has already been processed (e.g. completed, cancelled, or otherwise no longer pending).
    /// Remediation: Only pending payments can be cancelled by the payer; no action is needed for already-processed payments.
    AlreadyProcessed = 28,
    /// The signature timestamp is older than the configured expiry window (default 5 minutes).
    /// Remediation: Generate a fresh signature with a current timestamp and resubmit.
    SignatureExpired = 27,
    /// The payer does not have enough tokens to complete the payment. Remediation: Ensure the payer has sufficient funds in the specified token.
    InsufficientBalance = 25,
    /// The specified token is not accepted. Remediation: Use a supported token.
    TokenNotAllowed = 26,

    // Refund
    /// The requested refund was not found. Remediation: Verify the refund ID.
    RefundNotFound = 30,
    /// A refund with the given ID already exists. Remediation: Use a unique refund ID.
    RefundAlreadyExists = 31,
    /// The allowed time window for initiating a refund has passed. Remediation: Refunds must be
    /// initiated within the merchant's configured `refund_window_secs` (set via
    /// `set_refund_window`) or, if the merchant has not configured one, within the global
    /// default refund window.
    RefundWindowExpired = 32,
    /// The merchant-specific refund window value passed to `set_refund_window` is invalid
    /// (e.g. zero or negative). Remediation: Provide a positive number of seconds, or pass
    /// `None` to clear the override and fall back to the global default.
    InvalidRefundWindow = 38,
    /// The total refund amount exceeds the original payment amount. Remediation: Ensure the refund amount (or cumulative partial refunds) does not exceed the original payment.
    RefundExceedsOriginal = 33,
    /// The refund has not been approved yet. Remediation: The merchant or admin must approve the refund before it can be executed.
    RefundNotApproved = 34,
    /// The refund has already been executed. Remediation: No action needed; the refund is complete.
    RefundAlreadyCompleted = 35,
    RefundBelowMinimum = 36,
    /// The number of refunds for this payment has reached the maximum allowed (10). Remediation: No further refunds can be initiated for this payment.
    RefundLimitExceeded = 37,

    // Multisig
    /// The signers list exceeds the configured maximum (default 10). Remediation: Reduce the
    /// number of signers or ask an admin to raise the limit via set_max_signers.
    TooManySigners = 47,
    /// The multi-signature payment request was not found. Remediation: Verify the payment ID.
    MultisigNotFound = 40,
    /// The caller has already signed this multi-signature payment. Remediation: Wait for other required signers.
    MultisigAlreadySigned = 41,
    /// The multi-signature payment has already been executed. Remediation: No action needed.
    MultisigAlreadyExecuted = 42,
    /// The multi-signature payment lacks the required number of signatures to execute. Remediation: Collect more signatures from authorized signers.
    InsufficientSignatures = 43,
    /// The multi-signature payment has already been cancelled. Remediation: No action needed.
    MultisigAlreadyCancelled = 44,
    /// The multi-signature payment has been cancelled. Remediation: No action needed.
    MultisigCancelled = 45,
    /// The multi-signature payment has expired. Remediation: Create a new multisig payment.
    MultisigExpired = 46,
    /// The pagination cursor supplied to a pending-multisig query is malformed or out of range.
    /// Remediation: Omit the cursor to start from the beginning, or pass a cursor returned by a
    /// previous `get_pending_multisig_payments` call.
    InvalidMultisigCursor = 48,
    /// The pagination limit supplied to a pending-multisig query is invalid (e.g. zero).
    /// Remediation: Provide a limit between 1 and the maximum allowed (100).
    InvalidMultisigLimit = 49,

    // Merchant limits
    /// The payment amount exceeds the merchant's configured `max_payment_amount`.
    /// Remediation: Use a smaller payment amount or ask an admin to raise the merchant's
    /// payment limit via `set_merchant_payment_limit`.
    ExceedsMerchantLimit = 76,

    // Contract state
    /// The contract is currently paused. Remediation: An admin must unpause the contract.
    ContractPaused = 70,
    /// The payment history limit for this account has been exceeded. Remediation: Archive old payments.
    PaymentHistoryLimitExceeded = 71,
    /// Unpause attempted before the 7-day timelock expires. Remediation: Wait for the timelock to expire or use the 3-of-5 multisig early unpause.
    TimelockActive = 72,
    /// Not enough multisig approvals for early unpause. Remediation: Collect at least 3 approvals from registered pause guardians.
    InsufficientUnpauseSignatures = 73,
    /// The signer has already approved the early unpause. Remediation: Wait for other guardians to approve.
    AlreadyApprovedUnpause = 74,
    /// The caller is not a registered pause guardian. Remediation: Only addresses set via set_pause_guardians can approve early unpause.
    NotAPauseGuardian = 75,
    /// The on-chain stored version does not match the binary version. Remediation: Call set_contract_version after upgrading.
    VersionMismatch = 79,
    /// The supplied token issuer is not on the approved issuer list.
    InvalidIssuer = 80,
    /// The on-chain storage was written by a newer contract binary.
    StorageVersionTooNew = 81,
    /// The on-chain storage requires migration to the current schema.
    StorageMigrationRequired = 82,
    CommitmentAlreadyExists = 84,
    CommitmentNotFound = 85,
    CommitmentExpired = 86,
    CommitmentHashMismatch = 87,
    /// All merchant activity is halted due to a global emergency suspension.
    /// Remediation: An admin must call `lift_global_suspension` to resume merchant operations.
    GlobalSuspension = 88,
    Reentrancy = 90,
    Overflow = 91,

    // General
    /// The provided input parameters are invalid. Remediation: Check the input values and format.
    InvalidInput = 50,
    /// The requested limit for pagination exceeds the maximum allowed (100). Remediation: Use a limit of 100 or less.
    PaginationLimitExceeded = 51,
    /// The pagination arguments are invalid (e.g. `page` is zero or `limit` is zero or out of range).
    /// Remediation: Provide a `page` of at least 1 and a `limit` between 1 and 100.
    InvalidPage = 57,
    /// The batch operation exceeds the maximum allowed items. Remediation: Reduce the number of items in the batch.
    BatchSizeExceeded = 52,
    /// Two or more items within a single batch_payment call share the same order_id. Remediation: Ensure every order_id in the batch is unique.
    DuplicateOrderId = 57,
    /// The provided tags exceed length or count limits. Remediation: Ensure tags are within the allowed limits (e.g., max 5 tags, max 20 chars per tag).
    InvalidTags = 53,
    /// The serialized payload for a batch item exceeds the maximum allowed size. Remediation: Reduce the size of memo, order_id, or other string fields.
    SerializedPayloadTooLarge = 54,
    /// The order_id field is empty or exceeds the maximum allowed length (MAX_ORDER_ID_LEN, default 64 bytes). Remediation: Provide a non-empty order ID string of at most 64 bytes.
    InvalidOrderId = 55,
    /// The order_id field exceeds the maximum allowed length of 64 characters. Remediation: Shorten the order ID to 64 characters or fewer.
    OrderIdTooLong = 56,

    // Referral
    /// The referral address is invalid: either it does not belong to a registered merchant or
    /// the caller attempted to refer themselves. Remediation: Provide a valid, distinct referrer address.
    InvalidReferral = 83,

    /// Merchant attempted to change category again before the 30-day cooldown elapsed.
    /// Remediation: Wait until 30 days after the last category change, or ask an admin to update it.
    CategoryUpdateTooSoon = 118,

    // Subscriptions
    /// A subscription plan with the given ID already exists. Remediation: Use a unique plan ID.
    SubscriptionPlanAlreadyExists = 60,
    /// A subscription with the given ID already exists. Remediation: Use a unique subscription ID.
    SubscriptionAlreadyExists = 61,
    /// The requested subscription plan was not found. Remediation: Verify the plan ID.
    SubscriptionPlanNotFound = 62,
    /// The requested subscription was not found. Remediation: Verify the subscription ID.
    SubscriptionNotFound = 63,
    /// The subscription is not active. Remediation: Ensure the subscription is not cancelled or completed.
    SubscriptionNotActive = 64,
    /// The subscription has reached its maximum number of charging cycles. Remediation: Create a new subscription if needed.
    SubscriptionMaxCyclesReached = 65,
    /// The required interval between subscription charges has not elapsed. Remediation: Wait for the next billing cycle.
    SubscriptionIntervalNotElapsed = 66,
    /// The subscription charge was attempted before `next_due_at`. Remediation: Wait until the next billing cycle (when `next_due_at` has passed) before charging again.
    SubscriptionNotDue = 67,

    // Rate limiting
    /// The merchant has exceeded the payment rate limit for the current ledger window. Remediation: Wait for the next rate-limit window (~25 minutes) before submitting more payments.
    RateLimitExceeded = 90,
    /// The payer has exceeded their per-payer submission rate limit. Remediation: Wait for the next rate-limit window before submitting more payments.
    PayerRateLimitExceeded = 91,

    // Escrow
    /// The requested escrow record was not found. Remediation: Verify the order ID.
    EscrowNotFound = 100,
    /// An escrow record with the given order ID already exists. Remediation: Use a unique order ID.
    EscrowAlreadyExists = 101,
    /// The escrow unlock time has not yet been reached. Remediation: Wait until the unlock_at timestamp before releasing.
    EscrowNotUnlocked = 102,
    /// The escrow has already been released or cancelled. Remediation: No action needed; the escrow is finalised.
    EscrowAlreadyFinalised = 103,
    /// The cancel_escrow_before_lock caller is not the payer of the escrow. Remediation: Only the original payer can cancel an escrow.
    EscrowUnauthorised = 104,
    /// The escrow unlock time has already passed; it can no longer be cancelled. Remediation: Call release_escrow instead.
    EscrowLockExpired = 105,
    /// The emergency lock period has not yet elapsed. Remediation: Wait until the escrow is older than EMERGENCY_LOCK_PERIOD (default 90 days) before calling emergency_withdraw.
    EmergencyLockPeriodNotMet = 106,
    /// Not enough admin approvals to execute an emergency withdrawal. Remediation: Collect the required number of admin approvals via approve_emergency_withdrawal before calling emergency_withdraw.
    EmergencyMultisigNotMet = 107,
    /// The treasury address has not been configured. Remediation: An admin must call set_treasury_address before emergency withdrawals can be performed.
    TreasuryNotSet = 108,
    /// The admin has already approved this emergency withdrawal. Remediation: Wait for other admins to approve.
    EmergencyAlreadyApproved = 109,
    /// An escrow with the given ID already exists but with different parameters. Remediation: Use a unique escrow ID, or resubmit with identical parameters to retrieve the existing record.
    ConflictingEscrowId = 116,

    // External ID lookup
    /// No payment was found for the given merchant and external order ID.
    /// Remediation: Verify the merchant address and external ID, or look up the payment by its
    /// LumenFlow order ID instead.
    ExternalIdNotFound = 120,
    /// The provided payout address is invalid. Remediation: Provide a valid Stellar address
    /// distinct from the zero/invalid placeholder values.
    InvalidPayoutAddress = 121,

    // Disputes
    /// The requested dispute was not found. Remediation: Verify the dispute ID (e.g. via
    /// `get_dispute` or by listing disputes for the payment) and ensure the dispute has been
    /// raised before querying its status.
    DisputeNotFound = 110,
    /// A dispute with the given ID already exists. Remediation: Use a unique dispute ID.
    DisputeAlreadyExists = 111,
    /// A dispute can only be raised on a rejected refund. Remediation: Ensure the refund status is Rejected before raising a dispute.
    DisputeRefundNotRejected = 112,
    /// The dispute has already been resolved. Remediation: No further action needed.
    DisputeAlreadyResolved = 113,
    /// The dispute must be in Open or UnderReview state for this operation.
    DisputeNotOpen = 114,
    /// The dispute has already been escalated and cannot be escalated again.
    DisputeAlreadyEscalated = 115,
    /// The requested dispute state transition is not permitted from the dispute's current state.
    /// Remediation: Check the dispute's current state and only perform transitions allowed by the
    /// dispute state machine (Open -> UnderReview -> Escalated -> Resolved).
    InvalidDisputeState = 116,

    // Split payments
    /// The split payment recipient list is empty or contains a non-positive amount.
    /// Remediation: Provide at least one recipient and ensure every amount is greater than zero.
    InvalidSplitRecipients = 120,
    /// The sum of the split recipient amounts does not equal the payment total.
    /// Remediation: Ensure the recipient amounts sum exactly to the payment total (after any platform fee).
    SplitAmountMismatch = 121,
    // Admin key rotation
    /// No pending admin key rotation request exists. Remediation: Initiate a rotation via
    /// `rotate_admin` before approving, cancelling, or finalizing it.
    AdminRotationNotFound = 120,
    /// The pending admin key rotation request has expired (48-hour timeout elapsed without
    /// reaching quorum). Remediation: Start a new rotation request via `rotate_admin`.
    AdminRotationExpired = 121,
    /// The caller has already approved this admin key rotation request. Remediation: Wait for
    /// other admin signers to approve.
    AdminRotationAlreadyApproved = 122,
    /// The admin key rotation request lacks the required number of signer approvals to finalize.
    /// Remediation: Collect approvals from the required quorum of admin signers.
    InsufficientAdminRotationApprovals = 123,
    /// The supplied rotation quorum configuration is invalid (e.g. zero threshold, threshold
    /// greater than the number of signers, or too many signers). Remediation: Provide a valid
    /// quorum configuration such as the default 2-of-3.
    InvalidRotationQuorum = 124,

    // Upgrade proposal (Issue #1611)
    /// An upgrade is already proposed and pending. Cancel it first.
    UpgradeAlreadyProposed = 120,
    /// No upgrade is currently proposed.
    NoUpgradeProposed = 121,
    /// The upgrade timelock has not yet elapsed.
    UpgradeTimelockActive = 122,
    /// The upgrade proposal has already been executed or cancelled.
    UpgradeAlreadyFinalised = 123,
    /// Not enough admin approvals to execute the upgrade.
    InsufficientUpgradeApprovals = 124,
    /// This admin has already approved the pending upgrade.
    UpgradeAlreadyApproved = 125,
}
