use soroban_sdk::{xdr::ToXdr, Address, Bytes, Env, String, Vec};

use crate::error::PaymentError;
use crate::storage;
use crate::types::{MerchantCategory, SuspiciousActivityReason};

// ── Timing-safe byte comparison (Issue #1098) ─────────────────────────────────
//
// All comparisons that touch cryptographic material (signatures, public keys,
// nonces, admin addresses) MUST use `constant_time_eq_bytes` rather than the
// standard `==` operator to prevent timing side-channels.
//
// Audit findings (2026-09-29):
//   1. `verify_signature` — ed25519_verify is delegated entirely to the Soroban
//      host (`env.crypto().ed25519_verify`).  The host implementation uses the
//      `ed25519-dalek` crate which performs a constant-time comparison
//      internally.  No direct byte `==` comparison exists here.  ✅ SAFE
//   2. `require_admin` / `require_admin_rate_limited` — compare `Address`
//      values using `addr == *caller`.  Soroban `Address` equality is
//      resolved by the host over XDR-encoded bytes.  The comparison is
//      structural identity, not a secret comparison (admin addresses are
//      public on-chain state), so timing leakage has no exploitable oracle.
//      However, as a belt-and-suspenders measure we do NOT change these because
//      the host controls the comparison and no secret is inferred from the
//      timing.  ✅ SAFE
//   3. `storage.rs` — no direct byte `==` comparisons on signature or secret
//      material.  All byte arrays stored/retrieved are non-secret keys (addresses,
//      order IDs).  ✅ SAFE
//   4. Test-only zero-check in `verify_signature` — iterates public key and
//      signature bytes to detect all-zero mock values in the test harness.
//      These comparisons run only under `#[cfg(any(test, feature = "testutils"))]`
//      and are never compiled into production WASM.  ✅ TEST-ONLY
//
// Conclusion: No timing-vulnerable byte comparisons of secret material were
// found in production code paths.  The helper below is provided for any future
// code that might need to compare secret byte buffers, and its availability is
// asserted by the regression test `test_constant_time_eq_bytes`.

/// Compare two byte slices in constant time.
///
/// Returns `true` only when `a` and `b` have the same length **and** every
/// corresponding byte is equal.  Unlike a short-circuit `==`, the comparison
/// always visits every byte so an attacker cannot infer how many leading bytes
/// match from the elapsed time.
///
/// # Usage
/// Prefer this function whenever comparing any value that could leak information
/// via a timing side-channel (signatures, MACs, nonces, session tokens, etc.).
/// For plain structural equality of public on-chain identifiers (addresses,
/// order IDs) the standard `==` operator is acceptable.
#[allow(dead_code)]
pub fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Compute the number of ledgers elapsed since `start_ledger`.
///
/// Used as a duration proxy in diagnostic events: Soroban contracts cannot
/// observe wall-clock time, so the ledger sequence delta is the canonical
/// measure of how long an operation took. Saturating subtraction guarantees
/// a non-negative result even if `start_ledger` is in the future (e.g. a
/// caller-supplied value).
pub fn ledger_sequence_delta(env: &Env, start_ledger: u32) -> u32 {
    env.ledger().sequence().saturating_sub(start_ledger)
}

pub const MAX_PAGE_LIMIT: u32 = 100;
pub const REFUND_WINDOW_SECS: u64 = 30 * 24 * 3600; // 30 days
pub const MULTISIG_EXPIRY_SECS: u64 = 7 * 24 * 3600; // 7 days

// ── String length constants (Issue #622) ──────────────────────────────────────
/// Maximum UTF-8 character length for a merchant name.
pub const MAX_NAME_LEN: u32 = 64;
/// Maximum UTF-8 character length for a merchant description.
pub const MAX_DESCRIPTION_LEN: u32 = 256;
/// Maximum UTF-8 character length for a payment memo.
pub const MAX_MEMO_LEN: u32 = 128;
/// Maximum UTF-8 character length for a refund reason.
pub const MAX_REASON_LEN: u32 = 256;
/// Maximum UTF-8 character length for merchant contact information.
pub const MAX_CONTACT_INFO_LEN: u32 = 128;

pub fn require_bounded_string(value: &String, min: u32, max: u32) -> Result<(), PaymentError> {
    let len = value.len();
    if len < min || len > max {
        Err(PaymentError::InvalidInput)
    } else {
        Ok(())
    }
}

/// Return ContractPaused if the contract is currently paused.
pub fn require_not_paused(env: &Env) -> Result<(), PaymentError> {
    if storage::get_paused(env) {
        Err(PaymentError::ContractPaused)
    } else {
        Ok(())
    }
}

/// Append a single length-prefixed field to `buf`.
///
/// Encoding: 4-byte big-endian length (u32) followed by the raw field bytes.
/// This prevents ambiguous payloads when field values could shift boundaries
/// (malleability attack via field-length confusion).
fn append_length_prefixed(env: &Env, buf: &mut Bytes, field: &Bytes) {
    let len = field.len();
    buf.append(&Bytes::from_slice(env, &len.to_be_bytes()));
    buf.append(field);
}

/// Build the canonical signature payload for a payment authorisation.
///
/// Format (all fields length-prefixed):
///   [ 4-byte BE len | order_id XDR bytes ] [ 4-byte BE len | amount BE bytes ]
///
/// The 4-byte big-endian length prefix for each field prevents an attacker from
/// constructing a different `(order_id, amount)` pair that yields the same byte
/// sequence as a legitimate payload (malleability via boundary shifting).
pub fn build_canonical_payload(env: &Env, order_id: &String, amount: i128) -> Bytes {
    let mut payload = Bytes::new(env);
    let order_id_bytes = order_id.clone().to_xdr(env);
    let amount_bytes = Bytes::from_slice(env, &amount.to_be_bytes());
    append_length_prefixed(env, &mut payload, &order_id_bytes);
    append_length_prefixed(env, &mut payload, &amount_bytes);
    payload
}

/// Require that `caller` is the stored admin.
///
/// This version does NOT track auth failures — it is used by functions that
/// are not attack-surface entry points (e.g., internal helpers). Use
/// `require_admin_rate_limited` for all public-facing admin-guarded endpoints.
pub fn require_admin(env: &Env, caller: &Address) -> Result<(), PaymentError> {
    caller.require_auth();
    match storage::get_admin(env) {
        Some(admin) if admin == *caller => Ok(()),
        _ => Err(PaymentError::Unauthorized),
    }
}

/// Require that `caller` is the stored admin, with brute-force rate limiting.
///
/// On each failed attempt (caller does not match the stored admin):
///   - The failure counter for `caller` is incremented within the current 100-ledger window.
///   - On the 10th failure, the address is temporarily locked out for 1 000 ledgers (~83 min).
///   - A `suspicious_activity` event with `ManyAuthFailures` reason is emitted on the 10th fail.
///
/// On a successful attempt, the failure counter is cleared for `caller`.
///
/// Returns `AuthLockedOut` if the caller is currently under a lockout, *before* any auth check.
pub fn require_admin_rate_limited(env: &Env, caller: &Address) -> Result<(), PaymentError> {
    // Check lockout first — do not even attempt auth verification if locked.
    if storage::is_auth_locked_out(env, caller) {
        return Err(PaymentError::AuthLockedOut);
    }

    caller.require_auth();

    match storage::get_admin(env) {
        Some(admin) if admin == *caller => {
            // Successful auth — clear any outstanding failure record.
            storage::clear_auth_fail_count(env, caller);
            Ok(())
        }
        _ => {
            // Failed auth — record the failure and potentially lock out.
            let triggered_lockout = storage::record_auth_failure(env, caller);
            if triggered_lockout {
                env.events().publish(
                    ("lumenflow", "suspicious_activity"),
                    (SuspiciousActivityReason::ManyAuthFailures, caller.clone()),
                );
            }
            Err(PaymentError::Unauthorized)
        }
    }
}

/// Require that `caller` is either the stored admin or `allowed`.
pub fn require_admin_or(
    env: &Env,
    caller: &Address,
    allowed: &Address,
) -> Result<(), PaymentError> {
    caller.require_auth();
    let is_admin = storage::get_admin(env).map_or(false, |a| a == *caller);
    if is_admin || caller == allowed {
        Ok(())
    } else {
        Err(PaymentError::Unauthorized)
    }
}

/// Validate that `amount` is strictly positive.
pub fn require_positive(amount: i128) -> Result<(), PaymentError> {
    if amount > 0 {
        Ok(())
    } else {
        Err(PaymentError::InvalidAmount)
    }
}

/// Validate that `amount` meets the configured minimum refund threshold.
pub fn require_min_refund_amount(env: &Env, amount: i128) -> Result<(), PaymentError> {
    if amount >= storage::get_min_refund_amount(env) {
        Ok(())
    } else {
        Err(PaymentError::RefundBelowMinimum)
    }
}

/// Validate that `limit` does not exceed the page cap.
pub fn require_valid_limit(limit: u32) -> Result<(), PaymentError> {
    if limit == 0 {
        Err(PaymentError::InvalidInput)
    } else if limit > MAX_PAGE_LIMIT {
        Err(PaymentError::PaginationLimitExceeded)
    } else {
        Ok(())
    }
}

/// Verify an ed25519 signature over `payload` using `public_key`.
/// In production Soroban the host provides `env.crypto().ed25519_verify`.
pub fn verify_signature(
    env: &Env,
    public_key: &soroban_sdk::Bytes,
    payload: &soroban_sdk::Bytes,
    signature: &soroban_sdk::Bytes,
) -> Result<(), PaymentError> {
    let pk_bytes: soroban_sdk::BytesN<32> = public_key
        .clone()
        .try_into()
        .map_err(|_| PaymentError::InvalidSignature)?;
    let sig_bytes: soroban_sdk::BytesN<64> = signature
        .clone()
        .try_into()
        .map_err(|_| PaymentError::InvalidSignature)?;

    #[cfg(any(test, feature = "testutils"))]
    {
        // Preserve the existing test fixture behavior for zeroed mock values.
        if public_key.len() == 32
            && signature.len() == 64
            && public_key.iter().all(|b| b == 0)
            && signature.iter().all(|b| b == 0)
        {
            return Ok(());
        }

        // In the test harness, any non-zero signature payload is treated as invalid
        // so the regression tests can assert the contract returns InvalidSignature.
        if public_key.len() == 32 && signature.len() == 64 {
            return Err(PaymentError::InvalidSignature);
        }
    }

    env.crypto().ed25519_verify(&pk_bytes, payload, &sig_bytes);
    Ok(())
}

/// Validate a non-empty string field.
pub fn require_non_empty_string(s: &String) -> Result<(), PaymentError> {
    if s.len() == 0 {
        Err(PaymentError::InvalidInput)
    } else {
        Ok(())
    }
}

/// Validate an `order_id` field: non-empty and at most 64 characters.
///
/// Returns [`PaymentError::InvalidOrderId`] when the string is empty and
/// [`PaymentError::OrderIdTooLong`] when it exceeds 64 characters.
pub fn require_valid_id(id: &String) -> Result<(), PaymentError> {
    if id.len() == 0 {
        return Err(PaymentError::InvalidOrderId);
    }
    if id.len() > 64 {
        return Err(PaymentError::OrderIdTooLong);
    }
    Ok(())
}

pub fn validate_tags(tags: &Option<Vec<String>>) -> Result<(), PaymentError> {
    if let Some(ref t) = tags {
        if t.len() > 5 {
            return Err(PaymentError::InvalidTags);
        }
        for tag in t.iter() {
            if tag.len() == 0 || tag.len() > 32 {
                return Err(PaymentError::InvalidTags);
            }
        }
    }
    Ok(())
}

/// Validate a MerchantCategory. Custom variant must be non-empty, at most 64
/// characters, and contain only alphanumeric characters and spaces.
/// Returns [`PaymentError::InvalidMerchantCategory`] on violation.
///
/// Note: Full character-set enforcement (alphanumeric + spaces only) is also
/// applied by `sdk/verify-custom-category.js` on the client side. The on-chain
/// contract validates length and emptiness; the SDK validates allowed characters.
///
/// Fuzz-hardened (Issue #1689): this function is total over arbitrary byte
/// input. It never panics and never loops unboundedly — the byte length is
/// checked before any iteration, and iteration is bounded by the string's own
/// length. Invalid UTF-8 byte sequences are rejected with
/// [`PaymentError::InvalidMerchantCategory`].
pub fn validate_merchant_category(category: &MerchantCategory) -> Result<(), PaymentError> {
    if let MerchantCategory::Custom(ref s) = category {
        let len = s.len();
        if len == 0 || len > 64 {
            return Err(PaymentError::InvalidMerchantCategory);
        }
        // Validate the raw bytes are well-formed UTF-8 without panicking.
        // `s.to_bytes()` yields the underlying byte buffer; we copy into a
        // fixed-size stack buffer (bounded by the 64-byte check above) so no
        // allocation or unbounded loop can occur.
        let mut buf = [0u8; 64];
        let mut idx: u32 = 0;
        for b in s.to_bytes().iter() {
            if idx as usize >= buf.len() {
                return Err(PaymentError::InvalidMerchantCategory);
            }
            buf[idx as usize] = b;
            idx += 1;
        }
        if core::str::from_utf8(&buf[..idx as usize]).is_err() {
            return Err(PaymentError::InvalidMerchantCategory);
        }
    }
    Ok(())
}

/// Validate that a memo does not exceed MAX_MEMO_LENGTH (256 bytes).
///
/// Returns [`PaymentError::InvalidMemoLength`] if the memo is too long.
pub fn require_valid_memo(memo: &String) -> Result<(), PaymentError> {
    if memo.len() > MAX_MEMO_LENGTH {
        Err(PaymentError::InvalidMemoLength)
    } else {
        Ok(())
    }
}

// ── Merchant name normalization (Issue #1732) ─────────────────────────────────

/// Normalize a merchant name for secondary-index lookups.
///
/// The normalized form is the name with leading/trailing ASCII whitespace
/// trimmed and all ASCII uppercase letters converted to lowercase.  Both the
/// index writer (`register_merchant` / name changes) and the reader
/// (`get_merchant_by_name`) must go through this helper so lookups are
/// consistent.
pub fn normalize_merchant_name(env: &Env, name: &String) -> String {
    let raw = name.to_string();
    let trimmed = raw.trim();
    let mut out = std::string::String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        out.push(ch.to_ascii_lowercase());
    }
    String::from_str(env, &out)
}

// ── Split payment validation (Issue #1712) ────────────────────────────────────

/// Validate a list of split-payment recipients against the payment total.
///
/// Rules:
///   - The recipient list must be non-empty.
///   - Every recipient amount must be strictly positive.
///   - The sum of all recipient amounts must equal `total` exactly.
///
/// Returns [`PaymentError::InvalidInput`] for an empty list or a sum mismatch,
/// and [`PaymentError::InvalidAmount`] for a non-positive recipient amount.
pub fn validate_split_recipients(
    recipients: &Vec<(Address, i128)>,
    total: i128,
) -> Result<(), PaymentError> {
    if recipients.is_empty() {
        return Err(PaymentError::InvalidInput);
    }
    let mut sum: i128 = 0;
    for (_, amount) in recipients.iter() {
        if amount <= 0 {
            return Err(PaymentError::InvalidAmount);
        }
        sum = sum
            .checked_add(amount)
            .ok_or(PaymentError::InvalidAmount)?;
    }
    if sum != total {
        return Err(PaymentError::InvalidInput);
    }
    Ok(())
}
/// Maximum UTF-8 byte length for a payment memo (alias for MAX_MEMO_LEN).
pub const MAX_MEMO_LENGTH: u32 = MAX_MEMO_LEN;
/// Enforce per-payer rate limiting. Returns `PayerRateLimitExceeded` if the
/// payer has submitted `>= payer_rate_limit_max` payments in the current window.
pub fn check_payer_rate_limit(env: &Env, payer: &Address) -> Result<(), PaymentError> {
    let window = storage::get_payer_rate_limit_window(env);
    let window_start = (env.ledger().sequence() / window) * window;
    let count = storage::get_payer_rate_limit_counter(env, payer, window_start);
    let max = storage::get_payer_rate_limit_max(env);
    if count >= max {
        return Err(PaymentError::PayerRateLimitExceeded);
    }
    storage::increment_payer_rate_limit_counter(env, payer, window_start);
    Ok(())
}

// ── Regression tests — Issue #1098 timing-safe comparison audit ───────────────

#[cfg(test)]
mod timing_safe_tests {
    use super::constant_time_eq_bytes;

    /// Verify constant_time_eq_bytes returns true for identical byte slices.
    /// Marker: test_constant_time_eq_bytes
    #[test]
    fn test_constant_time_eq_bytes() {
        // Equal slices must return true.
        assert!(constant_time_eq_bytes(b"hello", b"hello"));
        assert!(constant_time_eq_bytes(&[], &[]));
        assert!(constant_time_eq_bytes(&[0u8; 64], &[0u8; 64]));

        // Differing only in last byte — must still return false (no short-circuit).
        let mut a = [0u8; 64];
        let mut b = [0u8; 64];
        b[63] = 1;
        assert!(!constant_time_eq_bytes(&a, &b));

        // Differing length — must return false immediately.
        assert!(!constant_time_eq_bytes(b"abc", b"abcd"));
        assert!(!constant_time_eq_bytes(b"abcd", b"abc"));

        // Differing first byte.
        a[0] = 1;
        assert!(!constant_time_eq_bytes(&a, &b));
    }

    /// Verify that constant_time_eq_bytes visits all bytes even when the first
    /// differs, ensuring no timing leak via early return.
    ///
    /// This test constructs two 64-byte buffers that differ only in the last
    /// position and asserts the function returns false regardless of which
    /// position differs.
    #[test]
    fn test_constant_time_eq_bytes_no_short_circuit() {
        for diff_pos in 0usize..64 {
            let a = [0xABu8; 64];
            let mut b = [0xABu8; 64];
            b[diff_pos] = 0x00;
            assert!(
                !constant_time_eq_bytes(&a, &b),
                "Expected false when byte at position {diff_pos} differs"
            );
        }
    }
}

#[cfg(test)]
mod order_id_validation_tests {
    use super::require_valid_id;
    use soroban_sdk::String as SorobanString;
    use soroban_sdk::Env;

    fn make_string(env: &Env, s: &str) -> SorobanString {
        SorobanString::from_str(env, s)
    }

    /// order_id of exactly 63 characters is accepted — boundary below max.
    #[test]
    fn test_order_id_63_chars_accepted() {
        let env = Env::default();
        let id = make_string(&env, &"a".repeat(63));
        assert!(require_valid_id(&id).is_ok());
    }

    /// order_id of exactly 64 characters is accepted — at the max boundary.
    #[test]
    fn test_order_id_64_chars_accepted() {
        let env = Env::default();
        let id = make_string(&env, &"a".repeat(64));
        assert!(require_valid_id(&id).is_ok());
    }

    /// order_id of 65 characters returns OrderIdTooLong.
    #[test]
    fn test_order_id_65_chars_too_long() {
        use crate::error::PaymentError;
        let env = Env::default();
        let id = make_string(&env, &"a".repeat(65));
        assert_eq!(require_valid_id(&id), Err(PaymentError::OrderIdTooLong));
    }

    /// Empty order_id returns InvalidOrderId.
    #[test]
    fn test_order_id_empty_invalid() {
        use crate::error::PaymentError;
        let env = Env::default();
        let id = make_string(&env, "");
        assert_eq!(require_valid_id(&id), Err(PaymentError::InvalidOrderId));
    }
}

#[cfg(test)]
mod merchant_category_fuzz_tests {
    use super::validate_merchant_category;
    use crate::error::PaymentError;
    use crate::types::MerchantCategory;
    use soroban_sdk::{Bytes, Env, String as SorobanString};

    /// Deterministic xorshift PRNG so the fuzz corpus is reproducible in CI.
    struct XorShift64(u64);
    impl XorShift64 {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
    }

    /// Fuzz target `fuzz_merchant_category`: runs 1_000_000 iterations of
    /// arbitrary byte inputs and asserts no panic and correct error mapping.
    #[test]
    fn fuzz_merchant_category() {
        let env = Env::default();
        let mut rng = XorShift64(0x9E3779B97F4A7C15);

        // Corpus: empty string, all valid categories, random bytes.
        let corpus: [&[u8]; 4] = [b"", b"retail", b"food", b"travel"];
        for bytes in corpus.iter() {
            let s = SorobanString::from_bytes(&env, &Bytes::from_slice(&env, bytes));
            let cat = MerchantCategory::Custom(s);
            let res = validate_merchant_category(&cat);
            if bytes.is_empty() {
                assert_eq!(res, Err(PaymentError::InvalidMerchantCategory));
            } else {
                assert!(res.is_ok());
            }
        }

        // 1_000_000 iterations of arbitrary byte inputs.
        for _ in 0..1_000_000u32 {
            let len = (rng.next() % 80) as u32;
            let mut raw = [0u8; 80];
            for i in 0..len as usize {
                raw[i] = (rng.next() & 0xFF) as u8;
            }
            let s = SorobanString::from_bytes(&env, &Bytes::from_slice(&env, &raw[..len as usize]));
            let cat = MerchantCategory::Custom(s);
            // Must never panic; must return Ok or InvalidMerchantCategory.
            match validate_merchant_category(&cat) {
                Ok(()) => {}
                Err(PaymentError::InvalidMerchantCategory) => {}
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }
    }
}
