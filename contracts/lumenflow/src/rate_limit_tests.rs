/// Tests for per-merchant API rate limits on the payment endpoint.
///
/// The rate limit is a tumbling window: a merchant may receive at most
/// `payment_rate_limit` payments within any `payment_rate_window` second
/// interval.  When the window expires the counter resets automatically.
///
/// Defaults (when admin has not configured anything):
///   - limit  : 100 payments per window
///   - window : 3600 seconds (1 hour)
///
/// Both values are configurable by the admin via `set_payment_rate_limit`
/// and `set_payment_rate_window`.
#[cfg(test)]
mod rate_limit_tests {
    use soroban_sdk::{
        testutils::{Address as _, Ledger},
        token::StellarAssetClient,
        Address, Bytes, Env, String,
    };

    use crate::{
        error::PaymentError,
        types::MerchantCategory,
        PaymentProcessingContract, PaymentProcessingContractClient,
    };

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn setup() -> (Env, PaymentProcessingContractClient<'static>) {
        let env = Env::default();
        env.mock_all_auths();
        let id = env.register(PaymentProcessingContract, ());
        let client = PaymentProcessingContractClient::new(&env, &id);
        (env, client)
    }

    fn str(env: &Env, s: &str) -> String {
        String::from_str(env, s)
    }

    fn bytes32(env: &Env) -> Bytes {
        Bytes::from_slice(env, &[0u8; 32])
    }

    fn bytes64(env: &Env) -> Bytes {
        Bytes::from_slice(env, &[0u8; 64])
    }

    fn create_token(env: &Env, admin: &Address) -> Address {
        env.register_stellar_asset_contract_v2(admin.clone()).address()
    }

    fn mint(env: &Env, token: &Address, to: &Address, amount: i128) {
        StellarAssetClient::new(env, token).mint(to, &amount);
    }

    fn full_setup() -> (
        Env,
        PaymentProcessingContractClient<'static>,
        Address, // admin
        Address, // merchant
        Address, // payer
        Address, // token
    ) {
        let (env, client) = setup();
        let admin = Address::generate(&env);
        let merchant = Address::generate(&env);
        let payer = Address::generate(&env);
        let token_admin = Address::generate(&env);
        let token = create_token(&env, &token_admin);

        client.set_admin(&admin);
        client.add_allowed_token(&admin, &token);
        client.register_merchant(
            &merchant,
            &str(&env, "RateShop"),
            &str(&env, "rate limit test merchant"),
            &str(&env, "contact"),
            &MerchantCategory::Retail,
        );
        mint(&env, &token, &payer, 100_000_000);
        (env, client, admin, merchant, payer, token)
    }

    fn pay(
        env: &Env,
        client: &PaymentProcessingContractClient,
        payer: &Address,
        merchant: &Address,
        token: &Address,
        order_id: &str,
    ) -> Result<(), PaymentError> {
        client.try_process_payment_with_signature(
            payer,
            &str(env, order_id),
            merchant,
            token,
            &100,
            &str(env, ""),
            &None,
            &bytes64(env),
            &bytes32(env),
        ).map_err(|e| e.unwrap())
    }

    // ── set_payment_rate_limit ────────────────────────────────────────────────

    #[test]
    fn test_set_rate_limit_admin_only() {
        let (env, client, _admin, merchant, payer, _token) = full_setup();

        for non_admin in [&merchant, &payer] {
            let res = client.try_set_payment_rate_limit(non_admin, &10);
            assert_eq!(res, Err(Ok(PaymentError::Unauthorized)));
        }
    }

    #[test]
    fn test_set_rate_limit_zero_rejected() {
        let (env, client, admin, ..) = full_setup();
        let res = client.try_set_payment_rate_limit(&admin, &0);
        assert_eq!(res, Err(Ok(PaymentError::InvalidInput)));
    }

    #[test]
    fn test_set_rate_limit_admin_succeeds() {
        let (env, client, admin, ..) = full_setup();
        client.set_payment_rate_limit(&admin, &50);
    }

    // ── set_payment_rate_window ───────────────────────────────────────────────

    #[test]
    fn test_set_rate_window_admin_only() {
        let (env, client, _admin, merchant, payer, _token) = full_setup();

        for non_admin in [&merchant, &payer] {
            let res = client.try_set_payment_rate_window(non_admin, &3600);
            assert_eq!(res, Err(Ok(PaymentError::Unauthorized)));
        }
    }

    #[test]
    fn test_set_rate_window_zero_rejected() {
        let (env, client, admin, ..) = full_setup();
        let res = client.try_set_payment_rate_window(&admin, &0);
        assert_eq!(res, Err(Ok(PaymentError::InvalidInput)));
    }

    #[test]
    fn test_set_rate_window_admin_succeeds() {
        let (env, client, admin, ..) = full_setup();
        client.set_payment_rate_window(&admin, &1800);
    }

    // ── Rate limit enforcement ────────────────────────────────────────────────

    /// Happy path: payments within the limit all succeed.
    #[test]
    fn test_payments_within_limit_succeed() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        // Allow 3 payments per 1-hour window.
        client.set_payment_rate_limit(&admin, &3);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..3u32 {
            let order_id = alloc::format!("RL_OK_{i}");
            assert!(
                pay(&env, &client, &payer, &merchant, &token, &order_id).is_ok(),
                "payment {i} within limit must succeed"
            );
        }
    }

    /// The (limit + 1)-th payment within the same window must be rejected.
    #[test]
    fn test_payment_exceeding_limit_rejected() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &3);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..3u32 {
            let order_id = alloc::format!("RL_LIM_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }

        // 4th payment — over the limit.
        let result = pay(&env, &client, &payer, &merchant, &token, "RL_LIM_OVER");
        assert_eq!(
            result,
            Err(PaymentError::RateLimitExceeded),
            "payment exceeding rate limit must return RateLimitExceeded"
        );
    }

    /// After the window expires the counter resets and payments are accepted again.
    #[test]
    fn test_rate_limit_resets_after_window_expires() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &2);
        client.set_payment_rate_window(&admin, &3600);

        // Fill the window.
        pay(&env, &client, &payer, &merchant, &token, "RL_WIN_0").unwrap();
        pay(&env, &client, &payer, &merchant, &token, "RL_WIN_1").unwrap();

        // Over limit.
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "RL_WIN_OVER"),
            Err(PaymentError::RateLimitExceeded)
        );

        // Advance time beyond the window.
        env.ledger().with_mut(|l| {
            l.timestamp += 3601; // 1 second past the window
        });

        // Counter should have reset — new payment succeeds.
        assert!(
            pay(&env, &client, &payer, &merchant, &token, "RL_WIN_NEW").is_ok(),
            "payment after window expiry must succeed"
        );
    }

    /// Rate limit is per merchant — different merchants have independent counters.
    #[test]
    fn test_rate_limit_is_per_merchant() {
        let (env, client, admin, merchant1, payer, token) = full_setup();
        // Register a second merchant.
        let merchant2 = Address::generate(&env);
        client.register_merchant(
            &merchant2,
            &str(&env, "RateShop2"),
            &str(&env, "second merchant"),
            &str(&env, ""),
            &MerchantCategory::Retail,
        );

        client.set_payment_rate_limit(&admin, &1);
        client.set_payment_rate_window(&admin, &3600);

        // First merchant fills their quota.
        pay(&env, &client, &payer, &merchant1, &token, "RL_PM_M1_0").unwrap();
        assert_eq!(
            pay(&env, &client, &payer, &merchant1, &token, "RL_PM_M1_OVER"),
            Err(PaymentError::RateLimitExceeded),
            "merchant1 should be rate-limited"
        );

        // Second merchant has its own independent counter — payment must succeed.
        assert!(
            pay(&env, &client, &payer, &merchant2, &token, "RL_PM_M2_0").is_ok(),
            "merchant2 should not be affected by merchant1's rate limit"
        );
    }

    /// Boundary: exactly at the limit (not over) must succeed.
    #[test]
    fn test_payment_at_exact_limit_succeeds() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &5);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..5u32 {
            let order_id = alloc::format!("RL_EXACT_{i}");
            assert!(
                pay(&env, &client, &payer, &merchant, &token, &order_id).is_ok(),
                "payment at exact limit boundary must succeed"
            );
        }
    }

    /// After window reset, counter starts fresh (not cumulative across windows).
    #[test]
    fn test_multiple_window_resets() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &2);
        client.set_payment_rate_window(&admin, &600); // 10 minutes

        for window in 0..3u32 {
            // Fill the window for each of 3 consecutive windows.
            for slot in 0..2u32 {
                let order_id = alloc::format!("RL_MULTI_W{window}_S{slot}");
                assert!(
                    pay(&env, &client, &payer, &merchant, &token, &order_id).is_ok(),
                    "window {window} slot {slot} must succeed"
                );
            }
            // Advance to the next window.
            env.ledger().with_mut(|l| {
                l.timestamp += 601;
            });
        }
    }

    /// Limit of 1 means exactly one payment per window.
    #[test]
    fn test_rate_limit_of_one() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &1);
        client.set_payment_rate_window(&admin, &3600);

        pay(&env, &client, &payer, &merchant, &token, "RL_ONE_OK").unwrap();
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "RL_ONE_FAIL"),
            Err(PaymentError::RateLimitExceeded)
        );
    }

    /// Boundary invariant: exactly N payments succeed, the (N+1)-th is rejected.
    #[test]
    fn test_boundary_exact_n_succeeds_n_plus_one_fails() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        const LIMIT: u32 = 4;
        const WINDOW: u64 = 3600;
        client.set_payment_rate_limit(&admin, &LIMIT);
        client.set_payment_rate_window(&admin, &WINDOW);

        for i in 0..LIMIT {
            let order_id = alloc::format!("RL_BOUND_{i}");
            assert!(
                pay(&env, &client, &payer, &merchant, &token, &order_id).is_ok(),
                "payment {i} of {LIMIT} must succeed"
            );
        }

        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "RL_BOUND_OVER"),
            Err(PaymentError::RateLimitExceeded),
            "the (N+1)-th payment must return RateLimitExceeded"
        );
    }

    /// Boundary invariant: advancing past the configured window resets the counter.
    #[test]
    fn test_boundary_window_reset_allows_new_payments() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        const LIMIT: u32 = 2;
        const WINDOW: u64 = 1800;
        client.set_payment_rate_limit(&admin, &LIMIT);
        client.set_payment_rate_window(&admin, &WINDOW);

        for i in 0..LIMIT {
            let order_id = alloc::format!("RL_RESET_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "RL_RESET_OVER"),
            Err(PaymentError::RateLimitExceeded)
        );

        // Advance exactly to the end of the configured window.
        env.ledger().with_mut(|l| {
            l.timestamp += WINDOW;
        });

        assert!(
            pay(&env, &client, &payer, &merchant, &token, "RL_RESET_NEW").is_ok(),
            "payment after the configured window must succeed"
        );
    }

    /// Boundary invariant: admin can still process a payment for a rate-limited merchant.
    #[test]
    fn test_boundary_admin_bypasses_rate_limit() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        const LIMIT: u32 = 1;
        const WINDOW: u64 = 3600;
        client.set_payment_rate_limit(&admin, &LIMIT);
        client.set_payment_rate_window(&admin, &WINDOW);

        // Fill the merchant's quota.
        pay(&env, &client, &payer, &merchant, &token, "RL_ADMIN_0").unwrap();
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "RL_ADMIN_OVER"),
            Err(PaymentError::RateLimitExceeded),
            "merchant must be rate-limited before admin bypass check"
        );

        // Admin-initiated payment must still succeed despite the merchant limit.
        let admin_result = client.try_process_payment_with_signature(
            &admin,
            &str(&env, "RL_ADMIN_BYPASS"),
            &merchant,
            &token,
            &100,
            &str(&env, ""),
            &None,
            &bytes64(&env),
            &bytes32(&env),
        );
        assert!(
            admin_result.is_ok(),
            "admin payment must bypass the merchant rate limit"
        );
    }

    // ── Approaching-limit notifications ───────────────────────────────────────

    /// Count how many `MerchantLimitApproachingEvent` events were emitted.
    fn approaching_event_count(env: &Env) -> usize {
        env.events()
            .all()
            .iter()
            .filter(|e| {
                e.1.first().map(|v| v == &crate::events::MerchantLimitApproachingEvent::NAME).unwrap_or(false)
            })
            .count()
    }

    /// Usage crossing 80% of `max_payment_amount` emits the approaching event.
    #[test]
    fn test_approaching_event_on_max_payment_amount() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        // Limit of 1000; each payment is 100 → 80% reached at the 8th payment.
        client.set_max_payment_amount(&admin, &merchant, &1000);

        for i in 0..7u32 {
            let order_id = alloc::format!("APP_AMT_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(
            approaching_event_count(&env),
            0,
            "no event before 80% of max_payment_amount is reached"
        );

        // 8th payment → 800 / 1000 = 80%.
        pay(&env, &client, &payer, &merchant, &token, "APP_AMT_7").unwrap();
        assert_eq!(
            approaching_event_count(&env),
            1,
            "event must be emitted once 80% of max_payment_amount is reached"
        );
    }

    /// Usage crossing 80% of the rate-limit quota emits the approaching event.
    #[test]
    fn test_approaching_event_on_rate_limit_quota() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        // Quota of 5 → 80% reached at the 4th payment.
        client.set_payment_rate_limit(&admin, &5);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..3u32 {
            let order_id = alloc::format!("APP_RL_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(
            approaching_event_count(&env),
            0,
            "no event before 80% of the rate-limit quota is reached"
        );

        // 4th payment → 4 / 5 = 80%.
        pay(&env, &client, &payer, &merchant, &token, "APP_RL_3").unwrap();
        assert_eq!(
            approaching_event_count(&env),
            1,
            "event must be emitted once 80% of the rate-limit quota is reached"
        );
    }

    /// The approaching event is deduplicated: emitted only once per period.
    #[test]
    fn test_approaching_event_deduplicated() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &5);
        client.set_payment_rate_window(&admin, &3600);

        // Payments 4 and 5 both sit at or above 80% of the quota.
        for i in 0..5u32 {
            let order_id = alloc::format!("APP_DEDUP_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }

        assert_eq!(
            approaching_event_count(&env),
            1,
            "approaching event must be emitted only once per period"
        );
    }

    /// After the rate-limit window expires the dedup state resets and the
    /// event is emitted again in the new window.
    #[test]
    fn test_approaching_event_reemitted_after_window_reset() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &5);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..4u32 {
            let order_id = alloc::format!("APP_RESET_W0_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(approaching_event_count(&env), 1);

        // Advance past the window so the counter resets.
        env.ledger().with_mut(|l| {
            l.timestamp += 3601;
        });

        for i in 0..4u32 {
            let order_id = alloc::format!("APP_RESET_W1_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(
            approaching_event_count(&env),
            2,
            "event must be re-emitted in the new window after reset"
        );
    }

    /// Changing the configured limit resets the dedup state so the event can
    /// fire again for the new threshold.
    #[test]
    fn test_approaching_event_reemitted_after_limit_change() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &5);
        client.set_payment_rate_window(&admin, &3600);

        for i in 0..4u32 {
            let order_id = alloc::format!("APP_CHG_W0_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(approaching_event_count(&env), 1);

        // Raise the limit; the 80% threshold moves and dedup state is cleared.
        client.set_payment_rate_limit(&admin, &10);

        // 8 payments → 80% of the new quota of 10.
        for i in 4..8u32 {
            let order_id = alloc::format!("APP_CHG_W0_{i}");
            pay(&env, &client, &payer, &merchant, &token, &order_id).unwrap();
        }
        assert_eq!(
            approaching_event_count(&env),
            2,
            "event must be re-emitted after the limit is changed"
    // ── Per-payer rate limit (Issue #1613) ────────────────────────────────────

    /// Payments within the per-payer limit all succeed.
    #[test]
    fn test_payer_rate_limit_within_limit_succeeds() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        // Set a generous merchant limit and a tight payer limit.
        client.set_payment_rate_limit(&admin, &100);
        client.set_payer_rate_limit(&admin, &3, &17_280);

        for i in 0..3u32 {
            let order_id = alloc::format!("PRL_OK_{i}");
            assert!(
                pay(&env, &client, &payer, &merchant, &token, &order_id).is_ok(),
                "payer payment {i} within per-payer limit must succeed"
            );
        }
    }

    /// The payment exactly at the per-payer limit is accepted; the next one is rejected.
    #[test]
    fn test_payer_rate_limit_at_and_over_limit() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &100);
        client.set_payer_rate_limit(&admin, &2, &17_280);

        // At limit — both accepted.
        pay(&env, &client, &payer, &merchant, &token, "PRL_AT_0").unwrap();
        pay(&env, &client, &payer, &merchant, &token, "PRL_AT_1").unwrap();

        // Over limit — must be rejected.
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "PRL_OVER"),
            Err(PaymentError::PayerRateLimitExceeded),
            "payment over per-payer limit must return PayerRateLimitExceeded"
        );
    }

    /// Counter resets when the payer's ledger window advances.
    #[test]
    fn test_payer_rate_limit_resets_after_window() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &100);
        // 10-ledger window for easy testing.
        client.set_payer_rate_limit(&admin, &1, &10);

        pay(&env, &client, &payer, &merchant, &token, "PRL_WIN_0").unwrap();
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "PRL_WIN_OVER"),
            Err(PaymentError::PayerRateLimitExceeded)
        );

        // Advance ledger sequence into the next window.
        env.ledger().with_mut(|l| l.sequence_number += 10);

        assert!(
            pay(&env, &client, &payer, &merchant, &token, "PRL_WIN_NEW").is_ok(),
            "payment after payer window expiry must succeed"
        );
    }

    /// Admin can reset a specific payer's counter mid-window.
    #[test]
    fn test_admin_can_reset_payer_rate_limit() {
        let (env, client, admin, merchant, payer, token) = full_setup();
        client.set_payment_rate_limit(&admin, &100);
        client.set_payer_rate_limit(&admin, &1, &17_280);

        // Exhaust the payer's quota.
        pay(&env, &client, &payer, &merchant, &token, "PRL_RST_0").unwrap();
        assert_eq!(
            pay(&env, &client, &payer, &merchant, &token, "PRL_RST_OVER"),
            Err(PaymentError::PayerRateLimitExceeded)
        );

        // Admin resets the counter.
        client.reset_payer_rate_limit(&admin, &payer);

        // Payer can submit again.
        assert!(
            pay(&env, &client, &payer, &merchant, &token, "PRL_RST_AFTER").is_ok(),
            "payment after admin reset must succeed"
        );
    }

    /// Per-payer limits are independent: exhausting one payer does not block another.
    #[test]
    fn test_payer_rate_limit_is_per_payer() {
        let (env, client, admin, merchant, payer1, token) = full_setup();
        let payer2 = Address::generate(&env);
        mint(&env, &token, &payer2, 100_000_000);

        client.set_payment_rate_limit(&admin, &100);
        client.set_payer_rate_limit(&admin, &1, &17_280);

        // Exhaust payer1.
        pay(&env, &client, &payer1, &merchant, &token, "PRL_PP_P1_0").unwrap();
        assert_eq!(
            pay(&env, &client, &payer1, &merchant, &token, "PRL_PP_P1_OVER"),
            Err(PaymentError::PayerRateLimitExceeded)
        );

        // payer2 has an independent counter — must still succeed.
        assert!(
            pay(&env, &client, &payer2, &merchant, &token, "PRL_PP_P2_0").is_ok(),
            "payer2 must not be affected by payer1's rate limit"
        );
    }
}

// Required for alloc::format! in #![no_std] test modules.
extern crate alloc;
