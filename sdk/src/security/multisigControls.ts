/**
 * Multisig quorum and signer-replacement controls (issue #900).
 *
 * Client-side validation that runs before a multisig configuration or a
 * signer-replacement request is submitted to the LumenFlow contract. It
 * enforces the invariants the contract also checks, so callers get an early,
 * descriptive failure instead of a reverted transaction:
 *
 *   - quorum is at least 2 and never exceeds the signer count (no un-meetable
 *     or trivially-bypassable thresholds)
 *   - the signer set has no duplicates and no empty entries
 *   - replacing a signer keeps the set size and quorum consistent, cannot
 *     introduce a duplicate, and cannot drop the set below quorum
 *   - an already-executed payment can no longer be reconfigured
 *
 * It also provides the admin-key-rotation controls (issue #1681): a rotation
 * requires a quorum of current admin signers (default 2-of-3), the pending
 * rotation expires after 48 hours if quorum is not reached, and any current
 * admin signer may cancel a pending rotation.
 */

export interface QuorumConfig {
  signers: string[];
  requiredSignatures: number;
}

export interface ValidationResult {
  valid: boolean;
  /** Reason for rejection, empty when `valid`. */
  error: string;
}

const OK: ValidationResult = { valid: true, error: "" };
const fail = (error: string): ValidationResult => ({ valid: false, error });

function checkSignerSet(signers: string[]): ValidationResult {
  if (!Array.isArray(signers) || signers.length === 0) {
    return fail("signer set must be a non-empty array");
  }
  if (signers.some((s) => typeof s !== "string" || s.trim() === "")) {
    return fail("signer set contains an empty or non-string entry");
  }
  if (new Set(signers).size !== signers.length) {
    return fail("signer set contains duplicate addresses");
  }
  return OK;
}

/**
 * Validate a proposed multisig quorum configuration.
 */
export function validateQuorumConfig(config: QuorumConfig): ValidationResult {
  const setCheck = checkSignerSet(config.signers);
  if (!setCheck.valid) return setCheck;

  const { requiredSignatures: q, signers } = config;
  if (!Number.isInteger(q)) {
    return fail("requiredSignatures must be an integer");
  }
  if (q < 2) {
    return fail("requiredSignatures must be at least 2 for a multisig payment");
  }
  if (q > signers.length) {
    return fail(
      `requiredSignatures (${q}) exceeds the number of signers (${signers.length})`
    );
  }
  return OK;
}

export interface SignerReplacement {
  currentSigners: string[];
  requiredSignatures: number;
  /** Signer address being removed. */
  outgoing: string;
  /** Signer address being added. */
  incoming: string;
  /** Addresses that have already signed the pending payment, if any. */
  signedBy?: string[];
  /** Whether the payment has already executed. */
  executed?: boolean;
}

/**
 * Validate a signer-replacement request against the current quorum state.
 */
export function validateSignerReplacement(
  req: SignerReplacement
): ValidationResult {
  if (req.executed) {
    return fail("cannot replace a signer on an executed payment");
  }

  const setCheck = checkSignerSet(req.currentSigners);
  if (!setCheck.valid) return setCheck;

  if (typeof req.incoming !== "string" || req.incoming.trim() === "") {
    return fail("incoming signer must be a non-empty address");
  }
  if (!req.currentSigners.includes(req.outgoing)) {
    return fail(`outgoing signer ${req.outgoing} is not in the current set`);
  }
  if (req.currentSigners.includes(req.incoming)) {
    return fail(`incoming signer ${req.incoming} is already in the set`);
  }
  if (req.outgoing === req.incoming) {
    return fail("outgoing and incoming signer are identical");
  }

  const nextSigners = req.currentSigners.map((s) =>
    s === req.outgoing ? req.incoming : s
  );

  const quorumCheck = validateQuorumConfig({
    signers: nextSigners,
    requiredSignatures: req.requiredSignatures,
  });
  if (!quorumCheck.valid) return quorumCheck;

  // The outgoing signer's prior approval must not count toward quorum.
  if (req.signedBy?.includes(req.outgoing)) {
    const remainingValidSignatures = req.signedBy.filter(
      (s) => s !== req.outgoing && nextSigners.includes(s)
    ).length;
    if (remainingValidSignatures < req.requiredSignatures) {
      return fail(
        "removing this signer drops valid signatures below the required quorum; " +
          "re-collect approvals after replacement"
      );
    }
  }

  return OK;
}

/* -------------------------------------------------------------------------- */
/* Admin key rotation controls (issue #1681)                                  */
/* -------------------------------------------------------------------------- */

/** Default admin rotation quorum: 2-of-3. */
export const DEFAULT_ADMIN_ROTATION_SIGNERS = 3;
export const DEFAULT_ADMIN_ROTATION_QUORUM = 2;

/** Pending admin rotations expire after 48 hours if quorum is not reached. */
export const ADMIN_ROTATION_TIMEOUT_MS = 48 * 60 * 60 * 1000;

export interface AdminRotationQuorumConfig {
  /** Current admin signer addresses. */
  signers: string[];
  /** Number of approvals required to accept the new admin key. */
  requiredSignatures?: number;
}

export interface AdminRotationApproval {
  /** Current admin signers. */
  signers: string[];
  /** Number of approvals required to accept the new admin key. */
  requiredSignatures?: number;
  /** Addresses that have approved the pending rotation. */
  approvals: string[];
  /** Whether the rotation has already been executed. */
  executed?: boolean;
}

export interface AdminRotationCancellation {
  /** Current admin signers. */
  signers: string[];
  /** Address of the caller requesting cancellation. */
  caller: string;
  /** Whether the rotation has already been executed. */
  executed?: boolean;
}

/**
 * Resolve the effective quorum for an admin rotation, applying the default
 * 2-of-3 configuration when no explicit threshold is supplied.
 */
export function resolveAdminRotationQuorum(
  config: AdminRotationQuorumConfig
): QuorumConfig {
  const signers = Array.isArray(config.signers) ? config.signers : [];
  const requiredSignatures =
    config.requiredSignatures === undefined
      ? signers.length === DEFAULT_ADMIN_ROTATION_SIGNERS
        ? DEFAULT_ADMIN_ROTATION_QUORUM
        : Math.min(DEFAULT_ADMIN_ROTATION_QUORUM, signers.length)
      : config.requiredSignatures;
  return { signers, requiredSignatures };
}

/**
 * Validate an admin rotation quorum configuration. Defaults to 2-of-3 when
 * `requiredSignatures` is omitted; the quorum must be at least 2 and never
 * exceed the number of admin signers.
 */
export function validateAdminRotationQuorum(
  config: AdminRotationQuorumConfig
): ValidationResult {
  const resolved = resolveAdminRotationQuorum(config);
  const setCheck = checkSignerSet(resolved.signers);
  if (!setCheck.valid) return setCheck;

  const { requiredSignatures: q, signers } = resolved;
  if (!Number.isInteger(q)) {
    return fail("requiredSignatures must be an integer");
  }
  if (q < 2) {
    return fail(
      "admin rotation requires at least 2 approvals for a multisig quorum"
    );
  }
  if (q > signers.length) {
    return fail(
      `requiredSignatures (${q}) exceeds the number of admin signers (${signers.length})`
    );
  }
  return OK;
}

/**
 * Validate collected approvals for a pending admin rotation against the
 * configured quorum. Approvals from addresses that are not current admin
 * signers are ignored, and duplicate approvals are counted once.
 */
export function validateAdminRotationApprovals(
  approval: AdminRotationApproval
): ValidationResult {
  const quorumCheck = validateAdminRotationQuorum({
    signers: approval.signers,
    requiredSignatures: approval.requiredSignatures,
  });
  if (!quorumCheck.valid) return quorumCheck;

  if (approval.executed) {
    return fail("admin rotation has already been executed");
  }

  if (!Array.isArray(approval.approvals)) {
    return fail("approvals must be an array of signer addresses");
  }
  if (
    approval.approvals.some(
      (s) => typeof s !== "string" || s.trim() === ""
    )
  ) {
    return fail("approvals contain an empty or non-string entry");
  }

  const { requiredSignatures } = resolveAdminRotationQuorum({
    signers: approval.signers,
    requiredSignatures: approval.requiredSignatures,
  });

  const validApprovals = new Set(
    approval.approvals.filter((s) => approval.signers.includes(s))
  );

  if (validApprovals.size < requiredSignatures) {
    return fail(
      `admin rotation has ${validApprovals.size} valid approval(s) but requires ${requiredSignatures}`
    );
  }
  return OK;
}

/**
 * Validate that a pending admin rotation can be cancelled by `caller`. Any
 * current admin signer may cancel; non-signers and already-executed rotations
 * are rejected.
 */
export function validateAdminRotationCancellation(
  cancellation: AdminRotationCancellation
): ValidationResult {
  const setCheck = checkSignerSet(cancellation.signers);
  if (!setCheck.valid) return setCheck;

  if (cancellation.executed) {
    return fail("cannot cancel an admin rotation that has already executed");
  }
  if (
    typeof cancellation.caller !== "string" ||
    cancellation.caller.trim() === ""
  ) {
    return fail("caller must be a non-empty address");
  }
  if (!cancellation.signers.includes(cancellation.caller)) {
    return fail(
      `caller ${cancellation.caller} is not a current admin signer and cannot cancel the rotation`
    );
  }
  return OK;
}

/**
 * Whether a pending admin rotation has expired (48 hours after it was
 * created) and can no longer be executed.
 */
export function isAdminRotationExpired(
  createdAtMs: number,
  nowMs: number = Date.now()
): boolean {
  if (!Number.isFinite(createdAtMs) || !Number.isFinite(nowMs)) {
    return true;
  }
  return nowMs - createdAtMs >= ADMIN_ROTATION_TIMEOUT_MS;
}

/**
 * Validate a pending admin rotation end-to-end: quorum configuration,
 * collected approvals, and timeout. Returns a descriptive failure when the
 * rotation can no longer be accepted.
 */
export function validateAdminRotation(
  approval: AdminRotationApproval & { createdAtMs?: number; nowMs?: number }
): ValidationResult {
  const approvalCheck = validateAdminRotationApprovals(approval);
  if (!approvalCheck.valid) return approvalCheck;

  if (approval.createdAtMs !== undefined) {
    if (
      isAdminRotationExpired(
        approval.createdAtMs,
        approval.nowMs ?? Date.now()
      )
    ) {
      return fail(
        "pending admin rotation has expired after 48 hours without reaching quorum"
      );
    }
  }
  return OK;
}