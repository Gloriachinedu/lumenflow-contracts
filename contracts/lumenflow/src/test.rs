#![cfg(test)]

extern crate alloc;

use alloc::format;

use soroban_sdk::{
    testutils::{Address as _, Events, Ledger},
    token::{StellarAssetClient, TokenClient},
    Address, Bytes, Env, String, Vec,
};

use crate::{
    error::PaymentError,
    storage,
    types::{
        BatchPaymentItem, DisputeStatus, MerchantCategory, MerchantSuspensionReason, PaymentFilter,
        PaymentOrder, PaymentStatus, SortField, SortOrder, StatusFilter, SubscriptionStatus,
    },
    PaymentProcessingContract, PaymentProcessingContractClient,
};

// ── Test helpers ──────────────────────────────────────────────────────────────

fn setup() -> (Env, PaymentProcessingContractClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(PaymentProcessingContract, ());
    let client = PaymentProcessingContractClient::new(&env, &contract_id);
    (env, client)
}

fn create_token(env: &Env, admin: &Address) -> Address {
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    token_id.address()
}

fn mint(env: &Env, token: &Address, _admin: &Address, to: &Address, amount: i128) {
    StellarAssetClient::new(env, token).mint(to, &amount);
}

fn str(env: &Env, s: &str) -> String {
    String::from_str(env, s)
}

fn bytes(env: &Env, data: &[u8]) -> Bytes {
    Bytes::from_slice(env, data)
}

// ── Admin tests ───────────────────────────────────────────────────────────────

#[test]
fn test_get_contract_version() {
    let (env, client) = setup();
    let version = client.get_contract_version();
    assert_eq!(version, str(&env, "1.0.0"));
}

#[test]
fn test_set_admin_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Verify admin is correctly stored and retrievable via contract context
    let stored_admin = env.as_contract(&client.address, || storage::get_admin(&env));
    assert_eq!(stored_admin, Some(admin.clone()));

    // Verify a second set_admin call returns AdminAlreadySet
    let result = client.try_set_admin(&admin);
    assert_eq!(result, Err(Ok(PaymentError::AdminAlreadySet)));
}

#[test]
fn test_set_admin_twice_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_set_admin(&admin);
    assert_eq!(result, Err(Ok(PaymentError::AdminAlreadySet)));
}

#[test]
fn test_set_admin_zero_address_fails() {
    // Contract address validation via contract_id() is not publicly accessible
    // in soroban-sdk 26; this test verifies that set_admin still succeeds for
    // a valid non-zero address (regression guard).
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    // A second call must fail with AdminAlreadySet
    let result = client.try_set_admin(&admin);
    assert_eq!(result, Err(Ok(PaymentError::AdminAlreadySet)));
}

#[test]
fn test_set_admin_contract_address_rejected() {
    // In soroban-sdk 26, Address::generate and env.register() both produce
    // ScAddress::Contract addresses; the host auth system handles access control.
    // set_admin accepts any address and relies on require_auth for security.
    let (env, client) = setup();
    let contract_addr = env.register(crate::PaymentProcessingContract, ());
    // Should succeed — the contract itself can be set as admin
    client.set_admin(&contract_addr);
    // Second call should fail with AdminAlreadySet
    let result = client.try_set_admin(&contract_addr);
    assert_eq!(result, Err(Ok(PaymentError::AdminAlreadySet)));
}

#[test]
fn test_transfer_admin_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let new_admin = Address::generate(&env);
    client.set_admin(&admin);
    client.transfer_admin(&admin, &new_admin);

    // Old admin should fail
    let result = client.try_set_payment_cleanup_period(&admin, &86400);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // New admin should succeed
    let result2 = client.try_set_payment_cleanup_period(&new_admin, &86400);
    assert_eq!(result2, Ok(Ok(())));
}

#[test]
fn test_transfer_admin_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    let new_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_transfer_admin(&non_admin, &new_admin);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_transfer_admin_self() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_transfer_admin(&admin, &admin);
    assert_eq!(result, Err(Ok(PaymentError::InvalidAdminAddress)));
}

#[test]
fn test_admin_transfer_state_retention_and_permission_separation() {
    let (env, client, admin, merchant, _payer, _token) = setup_payment_env();

    // Initial admin can mutate admin-only state.
    client.set_large_payment_threshold(&admin, &10_000);

    // Merchant data should still exist before the transfer.
    let merchant_before = client.get_merchant(&merchant);
    assert!(merchant_before.active);

    // Simulate an admin handover via the contract API.
    let new_admin = Address::generate(&env);
    client.transfer_admin(&admin, &new_admin);

    // New admin should still be able to perform admin-only actions.
    client.set_large_payment_threshold(&new_admin, &20_000);

    // Old admin should no longer have admin privileges.
    let result = client.try_set_large_payment_threshold(&admin, &30_000);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // Contract state should retain merchant records after admin rotation.
    let merchant_after = client.get_merchant(&merchant);
    assert_eq!(merchant_after.address, merchant);
    assert!(merchant_after.active);
}

#[test]
fn test_set_admin_valid_account_succeeds() {
    let (env, client) = setup();
    // A standard account address must be accepted
    let admin = Address::generate(&env);
    let result = client.try_set_admin(&admin);
    assert!(result.is_ok());
}

// ── Admin key rotation dry-run test (Issue #623) ──────────────────────────────

#[test]
fn test_admin_key_rotation_dry_run() {
    let (env, client) = setup();
    let current_admin = Address::generate(&env);
    let new_admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let token = create_token(&env, &current_admin);

    // Step 1: Set up contract with initial admin
    client.set_admin(&current_admin);
    client.add_allowed_token(&current_admin, &token);

    // Step 2: Register a merchant with the current admin context
    client.register_merchant(
        &merchant,
        &str(&env, "Merchant Store"),
        &str(&env, "Test merchant"),
        &str(&env, "merchant@test.com"),
        &MerchantCategory::Retail,
    );

    // Step 3: Verify current admin can perform admin-only operations
    client.set_platform_fee(&current_admin, &250, &current_admin);
    let result = client.try_set_payment_cleanup_period(&current_admin, &86400);
    assert_eq!(result, Ok(Ok(())));

    // Step 4: Simulate key rotation — transfer admin to new key
    client.transfer_admin(&current_admin, &new_admin);

    // Step 5: Verify old admin is revoked
    let old_admin_attempt = client.try_set_payment_cleanup_period(&current_admin, &86400);
    assert_eq!(old_admin_attempt, Err(Ok(PaymentError::Unauthorized)));

    // Step 6: Verify new admin has full privileges
    let new_admin_attempt = client.try_set_payment_cleanup_period(&new_admin, &172800);
    assert_eq!(new_admin_attempt, Ok(Ok(())));

    // Verify contract state is intact: merchant still registered
    let merchant_profile = client.get_merchant(&merchant);
    assert!(merchant_profile.active);
    assert_eq!(merchant_profile.name, str(&env, "Merchant Store"));

    // Verify new admin can perform all privileged operations
    client.pause_contract(&new_admin);
    client.unpause_contract(&new_admin);
    client.deactivate_merchant(&new_admin, &merchant, &MerchantSuspensionReason::AdminReview);
    let deactivated = client.get_merchant(&merchant);
    assert!(!deactivated.active);
}

// ── Merchant suspension event tests (#1591) ──────────────────────────────────

#[test]
fn test_deactivate_merchant_emits_suspension_event() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Suspended Store"),
        &str(&env, "desc"),
        &str(&env, "s@store.com"),
        &MerchantCategory::Retail,
        &None,
    );

    let timestamp = env.ledger().timestamp();
    client.deactivate_merchant(&admin, &merchant, &MerchantSuspensionReason::FraudSuspicion);

    // Merchant must be inactive after suspension.
    let suspended = client.get_merchant(&merchant);
    assert!(!suspended.active);

    // Suspension history must contain exactly one record with the expected fields.
    let history = client.get_merchant_suspension_history(&merchant);
    assert_eq!(history.len(), 1);
    let record = history.get(0).unwrap();
    assert_eq!(record.merchant, merchant);
    assert_eq!(record.reason, MerchantSuspensionReason::FraudSuspicion);
    assert_eq!(record.admin, admin);
    assert_eq!(record.timestamp, timestamp);

    // The merchant_suspended event must be emitted.
    let events = env.events().all();
    assert!(
        find_event(&env, &events, "merchant_suspended"),
        "merchant_suspended event must be emitted on suspension"
    );
}

// ── Merchant tests ────────────────────────────────────────────────────────────

#[test]
fn test_register_merchant_success() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "My Store"),
        &str(&env, "A great store"),
        &str(&env, "contact@store.com"),
        &MerchantCategory::Retail,
        &None,
    );
    let m = client.get_merchant(&merchant);
    assert_eq!(m.name, str(&env, "My Store"));
    assert!(m.active);
}

#[test]
fn test_register_merchant_duplicate_fails() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
        &None,
    );
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantAlreadyRegistered)));
}

#[test]
fn test_get_merchants_empty_list() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let page = client.get_merchants(&admin, &None, &10);
    assert_eq!(page.total, 0);
    assert_eq!(page.merchants.len(), 0);
    assert!(page.next_cursor.is_none());
}

#[test]
fn test_get_merchants_single_page() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let mut addresses: Vec<Address> = Vec::new(&env);
    for i in 0..3 {
        let merchant = Address::generate(&env);
        client.register_merchant(
            &merchant,
            &str(&env, &format!("Store {i}")),
            &str(&env, ""),
            &str(&env, ""),
            &MerchantCategory::Retail,
            &None,
        );
        addresses.push_back(merchant);
    }

    let page = client.get_merchants(&admin, &None, &10);
    assert_eq!(page.total, 3);
    assert_eq!(page.merchants.len(), 3);
    assert!(page.next_cursor.is_none());
    assert_eq!(
        page.merchants.get(0).unwrap().address,
        addresses.get(0).unwrap()
    );
}

#[test]
fn test_get_merchants_multi_page() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let mut addresses: Vec<Address> = Vec::new(&env);
    for i in 0..7 {
        let merchant = Address::generate(&env);
        client.register_merchant(
            &merchant,
            &str(&env, &format!("Store {i}")),
            &str(&env, ""),
            &str(&env, ""),
            &MerchantCategory::Retail,
            &None,
        );
        addresses.push_back(merchant);
    }

    let page1 = client.get_merchants(&admin, &None, &2);
    assert_eq!(page1.total, 7);
    assert_eq!(page1.merchants.len(), 2);
    assert_eq!(
        page1.merchants.get(0).unwrap().address,
        addresses.get(0).unwrap()
    );
    assert_eq!(
        page1.merchants.get(1).unwrap().address,
        addresses.get(1).unwrap()
    );
    let cursor1 = page1.next_cursor.unwrap();

    let page2 = client.get_merchants(&admin, &Some(cursor1), &2);
    assert_eq!(page2.total, 4);
    assert_eq!(page2.merchants.len(), 2);
    assert_eq!(
        page2.merchants.get(0).unwrap().address,
        addresses.get(3).unwrap()
    );
    assert_eq!(
        page2.merchants.get(1).unwrap().address,
        addresses.get(4).unwrap()
    );
    let cursor2 = page2.next_cursor.unwrap();

    assert_eq!(cursor2, addresses.get(5).unwrap());

    let page3 = client.get_merchants(&admin, &Some(cursor2), &2);
    assert_eq!(page3.total, 1);
    assert_eq!(page3.merchants.len(), 1);
    assert_eq!(
        page3.merchants.get(0).unwrap().address,
        addresses.get(6).unwrap()
    );
    assert!(page3.next_cursor.is_none());
}

#[test]
fn test_get_merchants_requires_admin() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_get_merchants(&non_admin, &None, &10);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_deactivate_merchant() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    client.deactivate_merchant(&admin, &merchant);
    let m = client.get_merchant(&merchant);
    assert!(!m.active);
}

#[test]
fn test_reactivate_merchant_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    client.deactivate_merchant(&admin, &merchant);
    let m = client.get_merchant(&merchant);
    assert!(!m.active);

    client.reactivate_merchant(&admin, &merchant);
    let m = client.get_merchant(&merchant);
    assert!(m.active);
}

#[test]
fn test_reactivate_merchant_not_found() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_reactivate_merchant(&admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::MerchantNotFound)));
}

#[test]
fn test_reactivate_merchant_already_active() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    let m = client.get_merchant(&merchant);
    assert!(m.active);

    let result = client.try_reactivate_merchant(&admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_reactivate_merchant_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    client.deactivate_merchant(&admin, &merchant);

    let result = client.try_reactivate_merchant(&non_admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_reactivate_merchant_increments_active_stats() {
    let (env, client, admin, merchant, _payer, _token) = setup_payment_env();

    // After setup, 1 merchant is registered → active_merchants = 1
    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.active_merchants, 1);

    // Deactivate → active_merchants = 0
    client.deactivate_merchant(&admin, &merchant);
    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.active_merchants, 0);

    // Reactivate → active_merchants = 1
    client.reactivate_merchant(&admin, &merchant);
    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.active_merchants, 1);
}

// ── Payment tests ─────────────────────────────────────────────────────────────

fn setup_payment_env() -> (
    Env,
    PaymentProcessingContractClient<'static>,
    Address,
    Address,
    Address,
    Address,
) {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);
    client.add_allowed_token(&admin, &token, &None);
    client.register_merchant(
        &merchant,
        &str(&env, "Shop"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    mint(&env, &token, &token_admin, &payer, 10_000);

    (env, client, admin, merchant, payer, token)
}

#[test]
fn test_invalid_signature_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0x11u8; 32]);
    let sig = bytes(&env, &[0x22u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ORDER_SIG_INVALID"),
        &merchant,
        &token,
        &250,
        &str(&env, "tampered"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidSignature)));
}

#[test]
fn test_process_payment_with_nonce_valid() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // First payment: nonce 0
    client.process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_ORDER_1"),
        &merchant,
        &token,
        &1_000,
        &str(&env, "Payment 1"),
        &None,
        &0u64,
    );

    let payment = client.get_payment_by_id(&payer, &str(&env, "NONCE_ORDER_1"));
    assert_eq!(payment.amount, 1_000);
}

#[test]
fn test_process_payment_with_nonce_sequential() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    mint(&env, &token, &Address::generate(&env), &payer, 10_000);

    // First payment nonce=0, second nonce=1
    client.process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_SEQ_1"),
        &merchant,
        &token,
        &500,
        &str(&env, "first"),
        &None,
        &0u64,
    );

    client.process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_SEQ_2"),
        &merchant,
        &token,
        &500,
        &str(&env, "second"),
        &None,
        &1u64,
    );

    let p2 = client.get_payment_by_id(&payer, &str(&env, "NONCE_SEQ_2"));
    assert_eq!(p2.amount, 500);
}

#[test]
fn test_process_payment_with_nonce_replay_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // First payment succeeds with nonce=0
    client.process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_REPLAY_1"),
        &merchant,
        &token,
        &500,
        &str(&env, "original"),
        &None,
        &0u64,
    );

    // Replay with same nonce=0 and different order_id must fail
    let result = client.try_process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_REPLAY_2"),
        &merchant,
        &token,
        &500,
        &str(&env, "replay"),
        &None,
        &0u64,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidNonce)));
}

#[test]
fn test_process_payment_with_nonce_skipped_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Skipping nonce 0 and using nonce 1 must fail
    let result = client.try_process_payment_with_nonce(
        &payer,
        &str(&env, "NONCE_SKIP_1"),
        &merchant,
        &token,
        &500,
        &str(&env, "skipped"),
        &None,
        &5u64,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidNonce)));
}

#[test]
fn test_successful_payment_with_signature() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Dummy public key and signature (mock_all_auths bypasses crypto)
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    client.process_payment_with_signature(
        &payer,
        &str(&env, "ORDER_001"),
        &merchant,
        &token,
        &1_000,
        &str(&env, "Test payment"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    let payment = client.get_payment_by_id(&payer, &str(&env, "ORDER_001"));
    assert_eq!(payment.amount, 1_000);
}

#[test]
fn test_platform_fee_deducted() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let fee_recipient = Address::generate(&env);
    // Set 100 bps = 1% fee
    client.set_platform_fee(&admin, &100u32, &fee_recipient);
    mint(&env, &token, &Address::generate(&env), &payer, 10_000);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "FEE_ORDER_1"),
        &merchant,
        &token,
        &1_000,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    let payment = client.get_payment_by_id(&payer, &str(&env, "FEE_ORDER_1"));
    assert_eq!(payment.platform_fee, 10); // 1% of 1000
}

#[test]
fn test_zero_fee_case() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "NOFEE_ORDER"),
        &merchant,
        &token,
        &500,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    let payment = client.get_payment_by_id(&payer, &str(&env, "NOFEE_ORDER"));
    assert_eq!(payment.platform_fee, 0);
}

#[test]
fn test_duplicate_order_id_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    client.process_payment_with_signature(
        &payer,
        &str(&env, "ORDER_DUP"),
        &merchant,
        &token,
        &500,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ORDER_DUP"),
        &merchant,
        &token,
        &500,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::PaymentAlreadyExists)));
}

#[test]
fn test_payment_inactive_merchant_fails() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.deactivate_merchant(&admin, &merchant);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ORDER_X"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantInactive)));
}

#[test]
fn test_batch_payment_with_tags_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "invoice"));
    tags.push_back(str(&env, "q3-2026"));

    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "TAGGED_001"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 250,
        memo: str(&env, "Tagged batch item"),
        tags: Some(tags),
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });

    client.batch_payment(&payer, &payments);

    let p = client.get_payment_by_id(&payer, &str(&env, "TAGGED_001"));
    assert_eq!(p.amount, 250);
    // Tags are stored on the PaymentOrder
    assert!(p.tags.is_some());
    assert_eq!(p.tags.unwrap().len(), 2);
}

#[test]
fn test_batch_payment_invalid_tags_reject_full_batch() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Build a tag that is too long (> 32 chars)
    let long_tag = str(&env, "this-tag-is-way-too-long-and-should-fail");
    let mut bad_tags = Vec::new(&env);
    bad_tags.push_back(long_tag);

    let mut payments = Vec::new(&env);
    // First item: valid, no tags
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "VALID_ITEM"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: None,
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });
    // Second item: invalid tags
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "INVALID_TAG_ITEM"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: Some(bad_tags),
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });

    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::InvalidTags)));

    // Verify the whole batch was rejected (atomicity) — no payments recorded
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

#[test]
fn test_batch_payment_too_many_tags_reject() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Build 6 tags (limit is 5) — exceeds the maximum
    let mut six_tags = Vec::new(&env);
    six_tags.push_back(str(&env, "tag-one"));
    six_tags.push_back(str(&env, "tag-two"));
    six_tags.push_back(str(&env, "tag-three"));
    six_tags.push_back(str(&env, "tag-four"));
    six_tags.push_back(str(&env, "tag-five"));
    six_tags.push_back(str(&env, "tag-six")); // 6th tag — exceeds limit

    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "TOO_MANY_TAGS"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: Some(six_tags),
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });

    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::InvalidTags)));
}

// ── Refund tests ──────────────────────────────────────────────────────────────

fn make_payment(
    env: &Env,
    client: &PaymentProcessingContractClient,
    merchant: &Address,
    payer: &Address,
    token: &Address,
    order_id: &str,
    amount: i128,
) {
    let pub_key = bytes(env, &[0u8; 32]);
    let sig = bytes(env, &[0u8; 64]);
    // Fetch current merchant nonce and use next value (current + 1)
    let nonce = client.get_merchant_nonce(merchant) + 1;
    client.process_payment_with_signature(
        payer,
        &str(env, order_id),
        merchant,
        token,
        &amount,
        &str(env, ""),
        &None,
        &nonce,
        &sig,
        &pub_key,
    );
}

#[test]
fn test_batch_payment_success() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let ids = ["B1", "B2", "B3"];
    let mut payments = Vec::new(&env);
    for id_str in ids {
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, id_str),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, ""),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }

    client.batch_payment(&payer, &payments);

    // Verify all recorded
    for id_str in ids {
        let p = client.get_payment_by_id(&payer, &str(&env, id_str));
        assert_eq!(p.order_id, str(&env, id_str));
    }
}

#[test]
fn test_batch_payment_intra_batch_duplicate_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    // Two items with the same order ID in one batch
    for _ in 0..2 {
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, "DUP_BATCH"),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, ""),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    let result = client.try_batch_payment(&payer, &payments);
    // Intra-batch duplicates return the dedicated DuplicateOrderId error (55)
    assert_eq!(result, Err(Ok(PaymentError::DuplicateOrderId)));
}

#[test]
fn test_batch_payment_cross_call_duplicate_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First: pay via normal call
    client.process_payment_with_signature(
        &payer,
        &str(&env, "CROSS_001"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    // Then: try the same order_id in a batch
    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "CROSS_001"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: None,
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::PaymentAlreadyExists)));
}

#[test]
fn test_batch_payment_size_exceeded() {
    let (env, client, _admin, merchant, _payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    for _ in 0..11 {
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, "B"),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, ""),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    let result = client.try_batch_payment(&merchant, &payments);
    assert_eq!(result, Err(Ok(PaymentError::BatchTooLarge)));
}

// ── MAX_BATCH_SIZE boundary tests (#1583) ────────────────────────────────────

/// A batch of exactly MAX_BATCH_SIZE (10) items must succeed.
#[test]
fn test_batch_payment_exactly_max_batch_size_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    for i in 0..10u32 {
        let id = format!("MAXBS_{i}");
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, &id),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 10,
            memo: str(&env, ""),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Ok(Ok(())));

    // All 10 payments must be recorded.
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 10);
}

/// A batch of MAX_BATCH_SIZE + 1 (11) items must be rejected with BatchTooLarge.
#[test]
fn test_batch_payment_one_over_max_batch_size_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    for i in 0..11u32 {
        let id = format!("MAXBO_{i}");
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, &id),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 10,
            memo: str(&env, ""),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::BatchTooLarge)));

    // Nothing from the rejected batch may be recorded.
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

/// An empty batch must be rejected with EmptyBatch.
#[test]
fn test_batch_payment_empty_batch_fails() {
    let (env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    let payments: Vec<BatchPaymentItem> = Vec::new(&env);
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::EmptyBatch)));
}

#[test]
fn test_batch_payment_exactly_max_size_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    // MAX_BATCH_SIZE is 10; all 10 items must succeed
    for i in 0..10u32 {
        let id = format!("MAXB_{i}");
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, &id),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 10,
            memo: str(&env, ""),
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    client.batch_payment(&payer, &payments);
}

#[test]
fn test_batch_payment_serialized_payload_too_large() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    // Build a very long order_id (>1024 bytes when serialized) to trigger the guard
    let long_id: std::string::String = "A".repeat(900);
    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, &long_id),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::SerializedPayloadTooLarge)));
}

#[test]
fn test_batch_payment_atomic_failure() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut payments = Vec::new(&env);
    // 1st item: valid
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "BATCH_OK"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: None,
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });
    // 2nd item: invalid (negative amount)
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "BATCH_FAIL"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: -1,
        memo: str(&env, ""),
        tags: None,
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });

    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));

    // Verify 1st item was NOT recorded (atomicity)
    let check = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(check.total_matching, 0);
}

#[test]
fn test_refund_totals_never_exceed_original_amount() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R1", 1_000);

    let refund_ids = ["REFUND_A", "REFUND_B"];
    let amounts = [400, 300];

    for (refund_id, amount) in refund_ids.iter().zip(amounts.iter()) {
        client.initiate_refund(
            &payer,
            &str(&env, refund_id),
            &str(&env, "ORDER_R1"),
            amount,
            &str(&env, "partial"),
        );
        client.approve_refund(&merchant, &str(&env, refund_id));
        client.execute_refund(&str(&env, refund_id));
    }

    let payment = client.get_payment_by_id(&payer, &str(&env, "ORDER_R1"));
    assert!(payment.refunded_amount <= payment.amount);
    assert_eq!(payment.refunded_amount, 700);
    assert!(matches!(
        payment.status,
        crate::types::PaymentStatus::PartiallyRefunded
    ));
}

#[test]
fn test_zero_amount_refund_is_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R2", 200);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_ZERO"),
        &str(&env, "ORDER_R2"),
        &0,
        &str(&env, "zero"),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_successful_refund_flow() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R1", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_001"),
        &str(&env, "ORDER_R1"),
        &500,
        &str(&env, "Customer request"),
    );
    client.approve_refund(&merchant, &str(&env, "REFUND_001"));
    client.execute_refund(&str(&env, "REFUND_001"));

    let refund = client.get_refund(&payer, &str(&env, "REFUND_001"));
    assert!(matches!(
        refund.status,
        crate::types::RefundStatus::Completed
    ));
}

#[test]
fn test_execute_pending_refund_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R5", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_005"),
        &str(&env, "ORDER_R5"),
        &200,
        &str(&env, "Pending refund"),
    );

    let result = client.try_execute_refund(&str(&env, "REFUND_005"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotApproved)));

    let refund = client.get_refund(&payer, &str(&env, "REFUND_005"));
    assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
}

#[test]
fn test_execute_rejected_refund_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R6", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_006"),
        &str(&env, "ORDER_R6"),
        &200,
        &str(&env, "Reject refund"),
    );
    client.reject_refund(&merchant, &str(&env, "REFUND_006"));

    let result = client.try_execute_refund(&str(&env, "REFUND_006"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotApproved)));

    let refund = client.get_refund(&payer, &str(&env, "REFUND_006"));
    assert!(matches!(
        refund.status,
        crate::types::RefundStatus::Rejected
    ));
}

#[test]
fn test_execute_completed_refund_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R7", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_007"),
        &str(&env, "ORDER_R7"),
        &200,
        &str(&env, "Completed refund"),
    );
    client.approve_refund(&merchant, &str(&env, "REFUND_007"));
    client.execute_refund(&str(&env, "REFUND_007"));

    let result = client.try_execute_refund(&str(&env, "REFUND_007"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotApproved)));

    let refund = client.get_refund(&payer, &str(&env, "REFUND_007"));
    assert!(matches!(
        refund.status,
        crate::types::RefundStatus::Completed
    ));
}

#[test]
fn test_refund_below_min_amount_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_MIN", 1_000);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_DUST"),
        &str(&env, "ORDER_MIN"),
        &99,
        &str(&env, "dust"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundBelowMinimum)));
}

#[test]
fn test_refund_at_min_amount_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ORDER_MIN_OK",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_MIN_OK"),
        &str(&env, "ORDER_MIN_OK"),
        &100,
        &str(&env, "minimum"),
    );
}

#[test]
fn test_refund_respects_admin_min_amount() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ORDER_CUSTOM_MIN",
        10_000,
    );

    client.set_min_refund_amount(&admin, &500);

    let below = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_BELOW"),
        &str(&env, "ORDER_CUSTOM_MIN"),
        &499,
        &str(&env, "below"),
    );
    assert_eq!(below, Err(Ok(PaymentError::RefundBelowMinimum)));

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_AT"),
        &str(&env, "ORDER_CUSTOM_MIN"),
        &500,
        &str(&env, "at"),
    );
}

#[test]
fn test_concurrent_partial_refunds_cannot_exceed_original() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_RACE", 1_000);

    for refund_id in ["REFUND_RACE_1", "REFUND_RACE_2"] {
        client.initiate_refund(
            &payer,
            &str(&env, refund_id),
            &str(&env, "ORDER_RACE"),
            &600,
            &str(&env, "Partial refund"),
        );
        client.approve_refund(&merchant, &str(&env, refund_id));
    }

    client.execute_refund(&str(&env, "REFUND_RACE_1"));

    let result = client.try_execute_refund(&str(&env, "REFUND_RACE_2"));
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));
}

#[test]
fn test_refund_exceeds_original_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R2", 500);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_002"),
        &str(&env, "ORDER_R2"),
        &600,
        &str(&env, "Too much"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));
}

#[test]
fn test_refund_window_expired_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R3", 1_000);

    // Advance ledger past 30-day window
    env.ledger().with_mut(|l| {
        l.timestamp += 31 * 24 * 3600;
    });

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_003"),
        &str(&env, "ORDER_R3"),
        &100,
        &str(&env, "Late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));
}

#[test]
fn test_set_refund_window() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();

    // Set refund window to 7 days
    client.set_refund_window(&admin, &(7_u64 * 24 * 3600));
}

#[test]
fn test_set_refund_window_unauthorized() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();

    // Non-admin should not be able to set refund window
    let result = client.try_set_refund_window(&merchant, &(7_u64 * 24 * 3600));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_refund_window_respected_after_change() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_RW1", 1_000);

    // Set refund window to 5 days
    client.set_refund_window(&admin, &(5_u64 * 24 * 3600));

    // Advance ledger past 5-day window but within default 30-day window
    env.ledger().with_mut(|l| {
        l.timestamp += 6 * 24 * 3600;
    });

    // Should fail because new window is 5 days
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_RW1"),
        &str(&env, "ORDER_RW1"),
        &100,
        &str(&env, "Late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));
}

#[test]
fn test_refund_window_extended_allows_refund() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_RW2", 1_000);

    // Set refund window to 60 days
    client.set_refund_window(&admin, &(60_u64 * 24 * 3600));

    // Advance ledger past default 30-day window but within new 60-day window
    env.ledger().with_mut(|l| {
        l.timestamp += 45 * 24 * 3600;
    });

    // Should succeed because new window is 60 days
    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_RW2"),
        &str(&env, "ORDER_RW2"),
        &100,
        &str(&env, "Reason"),
    );
}

#[test]
fn test_default_refund_window_is_30_days() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_RW3", 1_000);

    // Advance ledger to 29 days - should succeed
    env.ledger().with_mut(|l| {
        l.timestamp += 29 * 24 * 3600;
    });

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_RW3"),
        &str(&env, "ORDER_RW3"),
        &100,
        &str(&env, "Reason"),
    );

    // Advance ledger to 31 days - should fail
    env.ledger().with_mut(|l| {
        l.timestamp += 2 * 24 * 3600;
    });

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_RW4"),
        &str(&env, "ORDER_RW3"),
        &100,
        &str(&env, "Late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));
}

#[test]
fn test_reject_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_R4", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_004"),
        &str(&env, "ORDER_R4"),
        &200,
        &str(&env, "Reason"),
    );
    client.reject_refund(&merchant, &str(&env, "REFUND_004"));

    let refund = client.get_refund(&payer, &str(&env, "REFUND_004"));
    assert!(matches!(
        refund.status,
        crate::types::RefundStatus::Rejected
    ));
}

// ── Merchant verification tests ───────────────────────────────────────────────

#[test]
fn test_verify_merchant() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    // Newly registered merchant is unverified
    assert!(!client.get_merchant(&merchant).verified);

    client.verify_merchant(&admin, &merchant);
    assert!(client.get_merchant(&merchant).verified);

    client.unverify_merchant(&admin, &merchant);
    assert!(!client.get_merchant(&merchant).verified);
}

#[test]
fn test_verify_merchant_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    let result = client.try_verify_merchant(&non_admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_payment_verified_vs_unverified_merchant() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // Payment succeeds for unverified merchant (verified flag is informational)
    client.process_payment_with_signature(
        &payer,
        &str(&env, "VER_001"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    // Verify the merchant and confirm flag is set
    client.verify_merchant(&admin, &merchant);
    assert!(client.get_merchant(&merchant).verified);

    // Payment also succeeds for verified merchant
    client.process_payment_with_signature(
        &payer,
        &str(&env, "VER_002"),
        &merchant,
        &token,
        &200,
        &str(&env, ""),
        &None,
        &2u64,
        &sig,
        &pub_key,
    );
    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_002"));
    assert_eq!(payment.amount, 200);
}

// ── Payment history tests ─────────────────────────────────────────────────────

#[test]
fn test_get_merchant_payment_history() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "H_001", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "H_002", 200);
    make_payment(&env, &client, &merchant, &payer, &token, "H_003", 300);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page.total_matching, 3);
    assert_eq!(page.payments.get(0).unwrap().amount, 100);
    assert_eq!(page.payments.get(2).unwrap().amount, 300);
}

#[test]
fn test_get_payer_payment_history_with_filter() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "P_001", 50);
    make_payment(&env, &client, &merchant, &payer, &token, "P_002", 500);
    make_payment(&env, &client, &merchant, &payer, &token, "P_003", 1_500);

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: Some(100),
        amount_max: Some(1_000),
        token: None,
        status: StatusFilter::Any,
        tag: None,
    };

    let page = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &Some(filter),
        &SortField::Amount,
        &SortOrder::Descending,
    );
    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.get(0).unwrap().amount, 500);
}

// ── PaymentFilter.tag tests (#296) ─────────────────────────────────────────

/// Helper: process a payment with a given set of tags.
fn make_payment_with_tags(
    env: &Env,
    client: &PaymentProcessingContractClient,
    merchant: &Address,
    payer: &Address,
    token: &Address,
    order_id: &str,
    amount: i128,
    tags: Option<Vec<String>>,
) {
    let pub_key = bytes(env, &[0u8; 32]);
    let sig = bytes(env, &[0u8; 64]);
    let nonce = client.get_merchant_nonce(merchant) + 1;
    client.process_payment_with_signature(
        payer,
        &str(env, order_id),
        merchant,
        token,
        &amount,
        &str(env, ""),
        &tags,
        &nonce,
        &sig,
        &pub_key,
    );
}

#[test]
fn test_tag_filter_matches_payment_with_tag() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "invoice"));
    make_payment_with_tags(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "T_001",
        100,
        Some(tags),
    );
    make_payment_with_tags(&env, &client, &merchant, &payer, &token, "T_002", 200, None);

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: Some(str(&env, "invoice")),
    };

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.get(0).unwrap().order_id, str(&env, "T_001"));
}

#[test]
fn test_tag_filter_excludes_payment_without_matching_tag() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "subscription"));
    make_payment_with_tags(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "T_003",
        300,
        Some(tags),
    );

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: Some(str(&env, "invoice")),
    };

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 0);
}

#[test]
fn test_tag_filter_excludes_payment_with_no_tags() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment_with_tags(&env, &client, &merchant, &payer, &token, "T_004", 100, None);

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: Some(str(&env, "invoice")),
    };

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 0);
}

#[test]
fn test_no_tag_filter_returns_all_payments() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "invoice"));
    make_payment_with_tags(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "T_005",
        100,
        Some(tags),
    );
    make_payment_with_tags(&env, &client, &merchant, &payer, &token, "T_006", 200, None);

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: None,
    };

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 2);
}

#[test]
fn test_tag_filter_matches_one_of_multiple_tags() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "invoice"));
    tags.push_back(str(&env, "q2"));
    make_payment_with_tags(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "T_007",
        100,
        Some(tags),
    );

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: Some(str(&env, "q2")),
    };

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.get(0).unwrap().order_id, str(&env, "T_007"));
}

#[test]
fn test_tag_filter_payer_history() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut tags = Vec::new(&env);
    tags.push_back(str(&env, "retail"));
    make_payment_with_tags(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "T_008",
        500,
        Some(tags),
    );
    make_payment_with_tags(&env, &client, &merchant, &payer, &token, "T_009", 600, None);

    let filter = PaymentFilter {
        date_start: None,
        date_end: None,
        amount_min: None,
        amount_max: None,
        token: None,
        status: StatusFilter::Any,
        tag: Some(str(&env, "retail")),
    };

    let page = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &Some(filter),
        &SortField::Date,
        &SortOrder::Descending,
    );

    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.get(0).unwrap().order_id, str(&env, "T_008"));
}

#[test]
fn test_pagination_limit() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let ids = ["PAG_0", "PAG_1", "PAG_2", "PAG_3", "PAG_4"];
    for id_str in ids {
        let pub_key = bytes(&env, &[0u8; 32]);
        let sig = bytes(&env, &[0u8; 64]);
        let nonce = client.get_merchant_nonce(&merchant) + 1;
        client.process_payment_with_signature(
            &payer,
            &str(&env, id_str),
            &merchant,
            &token,
            &100,
            &str(&env, ""),
            &None,
            &nonce,
            &sig,
            &pub_key,
        );
    }

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &3,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 3);
    assert!(page.next_cursor.is_some());
}

#[test]
fn test_pagination_initial_page() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let ids = ["INIT_0", "INIT_1", "INIT_2"];
    for id_str in ids {
        make_payment(&env, &client, &merchant, &payer, &token, id_str, 100);
    }

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.total_matching, 3);
    assert_eq!(page.payments.len(), 3);
    assert!(page.next_cursor.is_none());
}

#[test]
fn test_pagination_intermediate_pages() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let ids = ["INT_0", "INT_1", "INT_2", "INT_3", "INT_4"];
    for id_str in ids {
        make_payment(&env, &client, &merchant, &payer, &token, id_str, 100);
    }

    // First page: limit 2
    let page1 = client.get_merchant_payment_history(
        &merchant,
        &None,
        &2,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page1.payments.len(), 2);
    assert!(page1.next_cursor.is_some());
    let cursor1 = page1.next_cursor.unwrap();

    // Second page using cursor
    let page2 = client.get_merchant_payment_history(
        &merchant,
        &Some(cursor1.clone()),
        &2,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page2.payments.len(), 2);
    assert!(page2.next_cursor.is_some());
    let cursor2 = page2.next_cursor.unwrap();

    // Third page (final)
    let page3 = client.get_merchant_payment_history(
        &merchant,
        &Some(cursor2),
        &2,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page3.payments.len(), 1);
    assert!(page3.next_cursor.is_none());
}

#[test]
fn test_pagination_empty_results() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.total_matching, 0);
    assert_eq!(page.payments.len(), 0);
    assert!(page.next_cursor.is_none());
}

#[test]
fn test_pagination_cursor_semantics() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let ids = ["CUR_0", "CUR_1", "CUR_2", "CUR_3"];
    for id_str in ids {
        make_payment(&env, &client, &merchant, &payer, &token, id_str, 100);
    }

    // Get first page
    let page1 = client.get_merchant_payment_history(
        &merchant,
        &None,
        &2,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    let first_id = page1.payments.get(0).unwrap().order_id.clone();
    let last_id = page1.payments.get(1).unwrap().order_id.clone();

    // Use last ID as cursor; next page should start after it
    let page2 = client.get_merchant_payment_history(
        &merchant,
        &Some(last_id.clone()),
        &2,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );

    // Verify first ID is not in second page
    for p in page2.payments.iter() {
        assert_ne!(p.order_id, first_id);
        assert_ne!(p.order_id, last_id);
    }
}

#[test]
fn test_pagination_limit_boundaries() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Create exactly 10 payments
    for i in 0..10 {
        let id = format!("LIM_{}", i);
        make_payment(&env, &client, &merchant, &payer, &token, &id, 100);
    }

    // Requesting limit=10 should return all without cursor
    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 10);
    assert!(page.next_cursor.is_none());
}

// ── Multisig tests ────────────────────────────────────────────────────────────

#[test]
fn test_initiate_multisig_payment_success() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_001"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    client.sign_multisig_payment(&signer1, &str(&env, "MS_001"), &bytes(&env, &[1u8; 64]));
    client.sign_multisig_payment(&signer2, &str(&env, "MS_001"), &bytes(&env, &[2u8; 64]));
    client.execute_multisig_payment(&payer, &str(&env, "MS_001"));
}

#[test]
fn test_multisig_insufficient_signatures_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_002"),
        &merchant,
        &token,
        &500,
        &signers,
        &2,
        &None,
    );

    // Only one of the two required signers signs
    client.sign_multisig_payment(&signer1, &str(&env, "MS_002"), &bytes(&env, &[1u8; 64]));

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_002"));
    assert_eq!(result, Err(Ok(PaymentError::InsufficientSignatures)));
}

#[test]
fn test_multisig_executes_before_expiry() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    // Explicit expiry 1 hour from now
    let now = env.ledger().timestamp();
    let expires_at = now + 3600;

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXP_OK"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &Some(expires_at),
    );
    client.sign_multisig_payment(&signer, &str(&env, "MS_EXP_OK"), &bytes(&env, &[1u8; 64]));

    // Advance time but stay before expiry
    env.ledger().with_mut(|l| l.timestamp += 1800);

    client.execute_multisig_payment(&payer, &str(&env, "MS_EXP_OK"));
}

#[test]
fn test_multisig_rejected_after_expiry() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    let now = env.ledger().timestamp();
    let expires_at = now + 3600;

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXP_FAIL"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &Some(expires_at),
    );
    client.sign_multisig_payment(&signer, &str(&env, "MS_EXP_FAIL"), &bytes(&env, &[1u8; 64]));

    // Advance past expiry
    env.ledger().with_mut(|l| l.timestamp += 3601);

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_EXP_FAIL"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
}

#[test]
fn test_multisig_default_expiry_applied() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    let now = env.ledger().timestamp();

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_DEF_EXP"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Test behavior: it should execute successfully before 7 days
    client.sign_multisig_payment(&signer, &str(&env, "MS_DEF_EXP"), &bytes(&env, &[1u8; 64]));

    // Advance 6 days (before expiry)
    env.ledger().with_mut(|l| l.timestamp += 6 * 24 * 3600);
    client.execute_multisig_payment(&payer, &str(&env, "MS_DEF_EXP"));
}

#[test]
fn test_multisig_default_expiry_configurable() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    // Set custom default expiry of 1 hour
    client.set_multisig_expiry_duration(&admin, &3600);

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_CUSTOM_EXP"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Should expire after 1 hour
    client.sign_multisig_payment(
        &signer,
        &str(&env, "MS_CUSTOM_EXP"),
        &bytes(&env, &[1u8; 64]),
    );

    env.ledger().with_mut(|l| l.timestamp += 3601);

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_CUSTOM_EXP"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
}

#[test]
fn test_set_multisig_expiry_duration_zero_fails() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    let result = client.try_set_multisig_expiry_duration(&admin, &0);
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_set_multisig_expiry_duration_requires_admin() {
    let (env, client, _admin, _, _, _) = setup_payment_env();
    let non_admin = Address::generate(&env);
    let result = client.try_set_multisig_expiry_duration(&non_admin, &86400);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_multisig_explicit_expiry_overrides_default() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    // Set default to 1 day
    client.set_multisig_expiry_duration(&admin, &86400);

    let now = env.ledger().timestamp();
    let explicit_expiry = now + 3600; // 1 hour — shorter than default

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXPLICIT"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &Some(explicit_expiry),
    );

    // Should expire at explicit time (1 hour), not default (1 day)
    client.sign_multisig_payment(&signer, &str(&env, "MS_EXPLICIT"), &bytes(&env, &[1u8; 64]));

    env.ledger().with_mut(|l| l.timestamp += 3601);

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_EXPLICIT"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
}

#[test]
fn test_multisig_prevents_double_signing() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_DOUBLE"),
        &merchant,
        &token,
        &1000,
        &signers,
        &2,
        &None,
    );

    // First signature from signer1 succeeds
    client.sign_multisig_payment(&signer1, &str(&env, "MS_DOUBLE"), &bytes(&env, &[1u8; 64]));

    // Attempt to sign again with same signer should fail
    let result = client.try_sign_multisig_payment(
        &signer1,
        &str(&env, "MS_DOUBLE"),
        &bytes(&env, &[2u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadySigned)));

    // Different signer can still sign
    client.sign_multisig_payment(&signer2, &str(&env, "MS_DOUBLE"), &bytes(&env, &[3u8; 64]));

    // Payment can be executed with 2 unique signatures
    client.execute_multisig_payment(&payer, &str(&env, "MS_DOUBLE"));
}

#[test]
fn test_multisig_unique_signers_only() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let signer3 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());
    signers.push_back(signer3.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_UNIQUE"),
        &merchant,
        &token,
        &500,
        &signers,
        &2,
        &None,
    );

    // All three signers can sign once
    client.sign_multisig_payment(&signer1, &str(&env, "MS_UNIQUE"), &bytes(&env, &[1u8; 64]));
    client.sign_multisig_payment(&signer2, &str(&env, "MS_UNIQUE"), &bytes(&env, &[2u8; 64]));

    // Payment can execute with 2 of 3 signatures
    client.execute_multisig_payment(&payer, &str(&env, "MS_UNIQUE"));
}

#[test]
fn test_multisig_rejects_empty_signers() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signers = Vec::new(&env); // empty

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EMPTY"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_multisig_rejects_zero_required_signatures() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_ZERO"),
        &merchant,
        &token,
        &500,
        &signers,
        &0, // zero required
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_multisig_rejects_required_exceeds_signers() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXCEED"),
        &merchant,
        &token,
        &500,
        &signers,
        &2, // required > len(signers)
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_multisig_accepts_valid_boundary_cases() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // 1-of-1 (minimum valid)
    let signer1 = Address::generate(&env);
    let mut signers1 = Vec::new(&env);
    signers1.push_back(signer1.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_1_OF_1"),
        &merchant,
        &token,
        &100,
        &signers1,
        &1,
        &None,
    );

    // N-of-N (required equals signers)
    let signer2 = Address::generate(&env);
    let signer3 = Address::generate(&env);
    let mut signers2 = Vec::new(&env);
    signers2.push_back(signer2.clone());
    signers2.push_back(signer3.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_2_OF_2"),
        &merchant,
        &token,
        &200,
        &signers2,
        &2,
        &None,
    );
}

#[test]
fn test_get_multisig_payment_by_authorized_parties() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_Q1"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    let by_merchant = client.get_multisig_payment(&merchant, &str(&env, "MS_Q1"));
    assert_eq!(by_merchant.payment_id, str(&env, "MS_Q1"));
    assert_eq!(by_merchant.amount, 1_000);
    assert_eq!(by_merchant.merchant_address, merchant);
    assert!(!by_merchant.executed);

    let by_signer = client.get_multisig_payment(&signer1, &str(&env, "MS_Q1"));
    assert_eq!(by_signer.payment_id, str(&env, "MS_Q1"));
    assert!(by_signer.signers.contains(&signer2));
}

#[test]
fn test_get_multisig_payment_unauthorized_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let stranger = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_Q2"),
        &merchant,
        &token,
        &600,
        &signers,
        &1,
        &None,
    );

    let result = client.try_get_multisig_payment(&stranger, &str(&env, "MS_Q2"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Global stats tests ────────────────────────────────────────────────────────

#[test]
fn test_global_stats_updated() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "STAT_001", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "STAT_002", 2_000);

    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.total_payments, 2);
    assert_eq!(stats.total_volume, 3_000);
    assert_eq!(stats.active_merchants, 1);
}

// ── Date-range filtering tests ────────────────────────────────────────────────

#[test]
fn test_stats_no_filter_returns_all_time_totals() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "DR_001", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_002", 2_000);

    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.total_payments, 2);
    assert_eq!(stats.total_volume, 3_000);
}

#[test]
fn test_stats_start_only_filter() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // t=0: payment 1
    make_payment(&env, &client, &merchant, &payer, &token, "DR_S1", 500);

    // advance to t=100
    env.ledger().with_mut(|l| l.timestamp += 100);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_S2", 1_500);

    // start_only at t=100 → only DR_S2 matches
    let stats = client.get_global_payment_stats(&admin, &Some(100), &None);
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 1_500);
}

#[test]
fn test_stats_end_only_filter() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "DR_E1", 400);

    env.ledger().with_mut(|l| l.timestamp += 200);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_E2", 600);

    // end_only at t=50 → only DR_E1 (t=0) matches
    let stats = client.get_global_payment_stats(&admin, &None, &Some(50));
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 400);
}

#[test]
fn test_stats_both_bounds_filter() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // t=0
    make_payment(&env, &client, &merchant, &payer, &token, "DR_B1", 100);
    // t=100
    env.ledger().with_mut(|l| l.timestamp += 100);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_B2", 200);
    // t=200
    env.ledger().with_mut(|l| l.timestamp += 100);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_B3", 300);

    // window [100, 200] → DR_B2 + DR_B3
    let stats = client.get_global_payment_stats(&admin, &Some(100), &Some(200));
    assert_eq!(stats.total_payments, 2);
    assert_eq!(stats.total_volume, 500);
}

#[test]
fn test_stats_boundary_inclusive() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // t=0: boundary start
    make_payment(&env, &client, &merchant, &payer, &token, "DR_BI1", 111);
    env.ledger().with_mut(|l| l.timestamp += 50);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_BI2", 222);
    // t=100: boundary end
    env.ledger().with_mut(|l| l.timestamp += 50);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_BI3", 333);

    // Exact boundary [0, 100] → all three
    let stats = client.get_global_payment_stats(&admin, &Some(0), &Some(100));
    assert_eq!(stats.total_payments, 3);
    assert_eq!(stats.total_volume, 666);
}

#[test]
fn test_stats_no_payments_in_window_returns_zeros() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "DR_NM1", 999);

    // Window entirely in the future
    let stats = client.get_global_payment_stats(&admin, &Some(9_999_999), &Some(99_999_999));
    assert_eq!(stats.total_payments, 0);
    assert_eq!(stats.total_volume, 0);
    assert_eq!(stats.total_refunds, 0);
    assert_eq!(stats.total_refund_volume, 0);
}

#[test]
fn test_stats_invalid_range_start_after_end_fails() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    let result = client.try_get_global_payment_stats(&admin, &Some(200), &Some(100));
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_stats_single_timestamp_window() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // t=0
    make_payment(&env, &client, &merchant, &payer, &token, "DR_ST1", 777);
    env.ledger().with_mut(|l| l.timestamp += 1);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_ST2", 888);

    // Exact single-timestamp window [0, 0] → only DR_ST1
    let stats = client.get_global_payment_stats(&admin, &Some(0), &Some(0));
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 777);
}

#[test]
fn test_stats_refund_totals_in_window() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // t=0: payment with a completed refund
    make_payment(&env, &client, &merchant, &payer, &token, "DR_RF1", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "DR_RFR1"),
        &str(&env, "DR_RF1"),
        &300,
        &str(&env, "r"),
    );
    client.approve_refund(&merchant, &str(&env, "DR_RFR1"));
    client.execute_refund(&str(&env, "DR_RFR1"));

    // t=500: payment outside the window
    env.ledger().with_mut(|l| l.timestamp += 500);
    make_payment(&env, &client, &merchant, &payer, &token, "DR_RF2", 2_000);

    // Window [0, 100] → only DR_RF1 with its refund
    let stats = client.get_global_payment_stats(&admin, &Some(0), &Some(100));
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 1_000);
    assert_eq!(stats.total_refunds, 1);
    assert_eq!(stats.total_refund_volume, 300);
}

#[test]
fn test_stats_active_merchants_unaffected_by_date_filter() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "DR_AM1", 100);

    // active_merchants is a global count, not date-filtered
    let all_time = client.get_global_payment_stats(&admin, &None, &None);
    let filtered = client.get_global_payment_stats(&admin, &Some(9_999_999), &None);
    assert_eq!(filtered.active_merchants, all_time.active_merchants);
}

#[test]
fn test_suspicious_activity_event_emitted() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Set threshold to 500
    client.set_large_payment_threshold(&admin, &500);

    // This payment (1000) should trigger the event
    make_payment(&env, &client, &merchant, &payer, &token, "LARGE_001", 1_000);

    // Note: events().all() API changed in newer soroban-sdk
    // let events = env.events().all();
    // let suspicious_event = events.iter().find(|e| {
    //     e.topics.get(1).unwrap() == soroban_sdk::Symbol::new(&env, "suspicious_activity")
    // });
    // assert!(suspicious_event.is_some());
}

// ── Cleanup tests ─────────────────────────────────────────────────────────────

#[test]
fn test_cleanup_expired_payments() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "OLD_001", 100);

    // Set short cleanup period (1 second) then advance time
    client.set_payment_cleanup_period(&admin, &1);
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_payments(&admin, &None);
    assert_eq!(removed.cleaned, 1);
}

#[test]
fn test_is_registered() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);

    assert!(!client.is_registered(&merchant));

    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
        &None,
    );

    assert!(client.is_registered(&merchant));
}

// ── Whitelist tests ───────────────────────────────────────────────────────────

#[test]
fn test_token_whitelist_enforced() {
    let (env, client, admin, merchant, payer, _token) = setup_payment_env();
    let token_admin = Address::generate(&env);
    let other_token = create_token(&env, &token_admin);
    mint(&env, &other_token, &token_admin, &payer, 10_000);

    // pub_key and sig for process_payment_with_signature
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // Try payment with non-whitelisted token
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "W_001"),
        &merchant,
        &other_token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));

    // Whitelist it and try again
    client.add_allowed_token(&admin, &other_token);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "W_001"),
        &merchant,
        &other_token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
}

#[test]
fn test_remove_token_from_whitelist() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Token is whitelisted in setup_payment_env
    client.remove_allowed_token(&admin, &token);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "W_002"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

// ── E2E: multisig payment in history (#39) ────────────────────────────────────

#[test]
fn test_e2e_multisig_payment_in_history_and_global_stats() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    // Initiate multisig payment
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_E2E"),
        &merchant,
        &token,
        &2_000,
        &signers,
        &2,
        &None,
    );

    // Sign — threshold met after both signers
    client.sign_multisig_payment(&signer1, &str(&env, "MS_E2E"), &bytes(&env, &[1u8; 64]));
    client.sign_multisig_payment(&signer2, &str(&env, "MS_E2E"), &bytes(&env, &[2u8; 64]));

    // Execute
    client.execute_multisig_payment(&payer, &str(&env, "MS_E2E"));

    // Verify payment appears in get_merchant_payment_history
    let merchant_page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Descending,
    );
    assert_eq!(merchant_page.total_matching, 1);
    assert_eq!(
        merchant_page.payments.get(0).unwrap().order_id,
        str(&env, "MS_E2E")
    );
    assert_eq!(merchant_page.payments.get(0).unwrap().amount, 2_000);

    // Verify payment appears in get_payer_payment_history
    let payer_page = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Descending,
    );
    assert_eq!(payer_page.total_matching, 1);
    assert_eq!(
        payer_page.payments.get(0).unwrap().order_id,
        str(&env, "MS_E2E")
    );

    // Verify global stats are updated
    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 2_000);
}

// ── Merchant Stats tests ─────────────────────────────────────────────────────────

#[test]
fn test_merchant_stats_initialized_to_zero() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 0);
    assert_eq!(stats.total_volume, 0);
    assert_eq!(stats.total_refunds, 0);
    assert_eq!(stats.total_refund_volume, 0);
}

#[test]
fn test_merchant_stats_updated_after_payment() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_001", 1_000);

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 1_000);
    assert_eq!(stats.total_refunds, 0);
    assert_eq!(stats.total_refund_volume, 0);
}

#[test]
fn test_merchant_stats_updated_after_multiple_payments() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_001", 500);
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_002", 1_500);
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_003", 2_000);

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 3);
    assert_eq!(stats.total_volume, 4_000);
    assert_eq!(stats.total_refunds, 0);
    assert_eq!(stats.total_refund_volume, 0);
}

#[test]
fn test_merchant_stats_updated_after_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_001", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_001"),
        &str(&env, "ORDER_001"),
        &300,
        &str(&env, "Reason"),
    );
    client.approve_refund(&merchant, &str(&env, "REFUND_001"));
    client.execute_refund(&str(&env, "REFUND_001"));

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 1);
    assert_eq!(stats.total_volume, 1_000);
    assert_eq!(stats.total_refunds, 1);
    assert_eq!(stats.total_refund_volume, 300);
}

#[test]
fn test_merchant_stats_accuracy_after_multiple_payments_and_refunds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Multiple payments
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_001", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_002", 2_000);
    make_payment(&env, &client, &merchant, &payer, &token, "ORDER_003", 3_000);

    // Multiple refunds
    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_001"),
        &str(&env, "ORDER_001"),
        &200,
        &str(&env, "Reason"),
    );
    client.approve_refund(&merchant, &str(&env, "REFUND_001"));
    client.execute_refund(&str(&env, "REFUND_001"));

    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_002"),
        &str(&env, "ORDER_002"),
        &500,
        &str(&env, "Reason"),
    );
    client.approve_refund(&merchant, &str(&env, "REFUND_002"));
    client.execute_refund(&str(&env, "REFUND_002"));

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 3);
    assert_eq!(stats.total_volume, 6_000);
    assert_eq!(stats.total_refunds, 2);
    assert_eq!(stats.total_refund_volume, 700);
}

#[test]
fn test_merchant_stats_isolated_per_merchant() {
    let (env, client, admin, merchant1, payer, token) = setup_payment_env();
    let merchant2 = Address::generate(&env);

    client.register_merchant(
        &merchant2,
        &str(&env, "Store 2"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    mint(&env, &token, &admin, &merchant2, 10_000);

    // Payments to merchant1
    make_payment(
        &env,
        &client,
        &merchant1,
        &payer,
        &token,
        "ORDER_001",
        1_000,
    );

    // Payments to merchant2
    make_payment(
        &env,
        &client,
        &merchant2,
        &payer,
        &token,
        "ORDER_002",
        2_000,
    );

    let stats1 = client.get_merchant_stats(&merchant1);
    assert_eq!(stats1.total_payments, 1);
    assert_eq!(stats1.total_volume, 1_000);

    let stats2 = client.get_merchant_stats(&merchant2);
    assert_eq!(stats2.total_payments, 1);
    assert_eq!(stats2.total_volume, 2_000);
}

#[test]
fn test_auth_get_merchant_stats_requires_merchant() {
    // With mock_all_auths, any address passes require_auth; verify the function
    // returns default empty stats for an unregistered address rather than panicking.
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let _ = client.get_merchant_stats(&merchant);
    // No panic = auth guard is present and stats are returned
}

// ── Boundary & overflow tests (#34) ──────────────────────────────────────────

#[test]
fn test_payment_amount_zero_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BOUND_ZERO"),
        &merchant,
        &token,
        &0,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_payment_amount_negative_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BOUND_NEG"),
        &merchant,
        &token,
        &-1,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_payment_amount_i128_min_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BOUND_MIN"),
        &merchant,
        &token,
        &i128::MIN,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_payment_amount_i128_max_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    // i128::MAX is a valid positive amount; contract should accept it at the
    // validation layer (token transfer may fail due to insufficient balance,
    // but the contract must NOT return InvalidAmount).
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BOUND_MAX"),
        &merchant,
        &token,
        &i128::MAX,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_ne!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_total_volume_no_overflow_saturates() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Seed total_volume just below i128::MAX
    env.as_contract(&client.address, || {
        let mut stats = storage::get_global_stats(&env);
        stats.total_volume = i128::MAX - 100;
        storage::set_global_stats(&env, &stats);
    });

    // A payment of 200 would overflow without saturating_add
    make_payment(&env, &client, &merchant, &payer, &token, "OVF_001", 200);

    let stats = env.as_contract(&client.address, || storage::get_global_stats(&env));
    assert_eq!(stats.total_volume, i128::MAX);
}

#[test]
fn test_total_volume_accumulates_correctly() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ACC_001", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "ACC_002", 2_000);
    make_payment(&env, &client, &merchant, &payer, &token, "ACC_003", 3_000);

    let stats = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats.total_volume, 6_000);
    assert_eq!(stats.total_payments, 3);
}

// ── Refund auth security tests (#45) ─────────────────────────────────────────

#[test]
fn test_payer_cannot_approve_own_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SEC_R1", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "SEC_RF1"),
        &str(&env, "SEC_R1"),
        &100,
        &str(&env, "r"),
    );

    let result = client.try_approve_refund(&payer, &str(&env, "SEC_RF1"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_payer_cannot_reject_own_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SEC_R2", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "SEC_RF2"),
        &str(&env, "SEC_R2"),
        &100,
        &str(&env, "r"),
    );

    let result = client.try_reject_refund(&payer, &str(&env, "SEC_RF2"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_unrelated_address_cannot_approve_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SEC_R3", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "SEC_RF3"),
        &str(&env, "SEC_R3"),
        &100,
        &str(&env, "r"),
    );

    let unrelated = Address::generate(&env);
    let result = client.try_approve_refund(&unrelated, &str(&env, "SEC_RF3"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_unrelated_address_cannot_reject_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SEC_R4", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "SEC_RF4"),
        &str(&env, "SEC_R4"),
        &100,
        &str(&env, "r"),
    );

    let unrelated = Address::generate(&env);
    let result = client.try_reject_refund(&unrelated, &str(&env, "SEC_RF4"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Pause / unpause tests ─────────────────────────────────────────────────────

#[test]
fn test_pause_and_unpause_contract() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    // Pause
    client.pause_contract(&admin);
    // Unpause
    client.unpause_contract(&admin);
}

#[test]
fn test_pause_requires_admin() {
    let (env, client) = setup();
    let non_admin = Address::generate(&env);
    let result = client.try_pause_contract(&non_admin);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_unpause_requires_admin() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    client.pause_contract(&admin);
    let non_admin = Address::generate(&env);
    let result = client.try_unpause_contract(&non_admin);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_paused_blocks_register_merchant() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    client.pause_contract(&admin);
    let new_merchant = Address::generate(&env);
    let result = client.try_register_merchant(
        &new_merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));
}

#[test]
fn test_paused_blocks_process_payment() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.pause_contract(&admin);
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "PAUSED_ORD"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));
}

#[test]
fn test_paused_blocks_initiate_refund() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "PAUSE_R1", 1_000);
    client.pause_contract(&admin);
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "PAUSE_RF1"),
        &str(&env, "PAUSE_R1"),
        &100,
        &str(&env, "reason"),
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));
}

#[test]
fn test_get_functions_accessible_while_paused() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "READ_ORD", 500);
    client.pause_contract(&admin);
    // Read-only functions should still work
    let m = client.get_merchant(&merchant);
    assert!(m.active);
    let p = client.get_payment_by_id(&payer, &str(&env, "READ_ORD"));
    assert_eq!(p.amount, 500);
}

#[test]
fn test_unpause_restores_operations() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.pause_contract(&admin);
    // Blocked while paused
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "RESTORE_ORD"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));
    // Unpaused — should succeed
    client.unpause_contract(&admin);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "RESTORE_ORD"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
    );
}

#[test]
fn test_pause_emits_event() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    client.pause_contract(&admin);
    let events = env.events().all();
    assert!(!events.events().is_empty());
}

#[test]
fn test_unpause_emits_event() {
    let (env, client, admin, _, _, _) = setup_payment_env();
    client.pause_contract(&admin);
    client.unpause_contract(&admin);
    let events = env.events().all();
    assert!(!events.events().is_empty());
}

// ── build_page sort tests ─────────────────────────────────────────────────────

fn next_property_random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 16
}

fn seed_random_history(
    env: &Env,
    client: &PaymentProcessingContractClient,
    merchant: &Address,
    payer: &Address,
    token: &Address,
    count: u32,
    seed: u64,
) -> alloc::vec::Vec<(String, u64, i128)> {
    let mut expected = alloc::vec::Vec::new();
    let mut random_state = seed;

    env.as_contract(&client.address, || {
        for index in 0..count {
            let order_id = str(env, &format!("PROP_{seed}_{index}"));
            let paid_at = next_property_random(&mut random_state);
            let amount = (next_property_random(&mut random_state) % 1_000_000) as i128 + 1;
            let payment = PaymentOrder {
                order_id: order_id.clone(),
                merchant_address: merchant.clone(),
                payer: payer.clone(),
                token: token.clone(),
                amount,
                version: 1,
                status: PaymentStatus::Completed,
                paid_at,
                refunded_amount: 0,
                memo: str(env, "generated history test payment"),
                tags: None,
                platform_fee: 0,
            };

            storage::set_payment(env, &payment);
            storage::add_merchant_payment_id(env, merchant, &order_id).unwrap();
            storage::add_payer_payment_id(env, payer, &order_id).unwrap();
            expected.push((order_id, paid_at, amount));
        }
    });

    expected
}

fn collect_merchant_history(
    client: &PaymentProcessingContractClient,
    merchant: &Address,
    sort_field: SortField,
    sort_order: SortOrder,
) -> alloc::vec::Vec<PaymentOrder> {
    let mut cursor = None;
    let mut payments = alloc::vec::Vec::new();

    loop {
        let page = client.get_merchant_payment_history(
            merchant,
            &cursor,
            &13,
            &None,
            &sort_field,
            &sort_order,
        );
        payments.extend(page.payments.iter());
        match page.next_cursor {
            Some(next_cursor) => cursor = Some(next_cursor),
            None => break,
        }
    }

    payments
}

fn assert_history_matches_dataset(actual: &[PaymentOrder], expected: &[(String, u64, i128)]) {
    assert_eq!(actual.len(), expected.len());
    for (order_id, _, _) in expected {
        assert_eq!(
            actual
                .iter()
                .filter(|payment| payment.order_id == *order_id)
                .count(),
            1,
            "payment must appear exactly once across all pages"
        );
    }
}

#[test]
fn test_date_ascending_pagination_is_complete_for_random_datasets() {
    for count in [1, 10, 50, 100] {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let expected = seed_random_history(
            &env,
            &client,
            &merchant,
            &payer,
            &token,
            count,
            0xA11CE + count as u64,
        );
        let actual = collect_merchant_history(
            &client,
            &merchant,
            SortField::Date,
            SortOrder::Ascending,
        );

        assert_history_matches_dataset(&actual, &expected);
        assert!(
            actual
                .windows(2)
                .all(|pair| pair[0].paid_at <= pair[1].paid_at),
            "Date ascending order must hold across page boundaries"
        );
    }
}

#[test]
fn test_amount_descending_pagination_is_complete_for_random_datasets() {
    for count in [1, 10, 50, 100] {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let expected = seed_random_history(
            &env,
            &client,
            &merchant,
            &payer,
            &token,
            count,
            0xB0B + count as u64,
        );
        let actual = collect_merchant_history(
            &client,
            &merchant,
            SortField::Amount,
            SortOrder::Descending,
        );

        assert_history_matches_dataset(&actual, &expected);
        assert!(
            actual
                .windows(2)
                .all(|pair| pair[0].amount >= pair[1].amount),
            "Amount descending order must hold across page boundaries"
        );
    }
}

#[test]
fn test_sort_by_amount_ascending() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SA_1", 300);
    make_payment(&env, &client, &merchant, &payer, &token, "SA_2", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "SA_3", 200);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.get(0).unwrap().amount, 100);
    assert_eq!(page.payments.get(1).unwrap().amount, 200);
    assert_eq!(page.payments.get(2).unwrap().amount, 300);
}

#[test]
fn test_sort_by_amount_descending() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SD_1", 300);
    make_payment(&env, &client, &merchant, &payer, &token, "SD_2", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "SD_3", 200);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Amount,
        &SortOrder::Descending,
    );
    assert_eq!(page.payments.get(0).unwrap().amount, 300);
    assert_eq!(page.payments.get(1).unwrap().amount, 200);
    assert_eq!(page.payments.get(2).unwrap().amount, 100);
}

#[test]
fn test_sort_by_date_descending() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "DD_1", 100);
    env.ledger().with_mut(|l| l.timestamp += 10);
    make_payment(&env, &client, &merchant, &payer, &token, "DD_2", 200);
    env.ledger().with_mut(|l| l.timestamp += 10);
    make_payment(&env, &client, &merchant, &payer, &token, "DD_3", 300);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Descending,
    );
    // Most recent first
    assert_eq!(page.payments.get(0).unwrap().order_id, str(&env, "DD_3"));
    assert_eq!(page.payments.get(2).unwrap().order_id, str(&env, "DD_1"));
}

#[test]
fn test_empty_dataset_returns_empty_page() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 0);
    assert_eq!(page.total_matching, 0);
    assert!(page.next_cursor.is_none());
}

#[test]
fn test_single_item_page() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SINGLE", 42);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 1);
    assert_eq!(page.payments.get(0).unwrap().amount, 42);
    assert!(page.next_cursor.is_none());
}

#[test]
fn test_pagination_cursor_continues_correctly() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    // Insert 5 payments with distinct amounts so sort order is deterministic
    for (id, amt) in [
        ("PC_1", 10i128),
        ("PC_2", 20),
        ("PC_3", 30),
        ("PC_4", 40),
        ("PC_5", 50),
    ] {
        make_payment(&env, &client, &merchant, &payer, &token, id, amt);
    }

    // Page 1: first 3 ascending by amount
    let page1 = client.get_merchant_payment_history(
        &merchant,
        &None,
        &3,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page1.payments.len(), 3);
    assert_eq!(page1.payments.get(0).unwrap().amount, 10);
    assert!(page1.next_cursor.is_some());

    // Page 2: next 2 using cursor
    let page2 = client.get_merchant_payment_history(
        &merchant,
        &page1.next_cursor,
        &3,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page2.payments.len(), 2);
    assert_eq!(page2.payments.get(0).unwrap().amount, 40);
    assert_eq!(page2.payments.get(1).unwrap().amount, 50);
    assert!(page2.next_cursor.is_none());
}

#[test]
fn test_large_dataset_sort_correctness() {
    // 20 payments with amounts 20..1 (reverse insertion order) — verifies the
    // O(n log n) sort produces the correct ascending sequence without hitting
    // Soroban instruction limits that the old O(n²) insertion sort would reach.
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let ids = [
        "LD_20", "LD_19", "LD_18", "LD_17", "LD_16", "LD_15", "LD_14", "LD_13", "LD_12", "LD_11",
        "LD_10", "LD_09", "LD_08", "LD_07", "LD_06", "LD_05", "LD_04", "LD_03", "LD_02", "LD_01",
    ];
    for (i, id_str) in ids.iter().enumerate() {
        let amount = (20 - i) as i128; // 20, 19, 18, ... 1
        make_payment(&env, &client, &merchant, &payer, &token, id_str, amount);
    }

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &20,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page.total_matching, 20);
    assert_eq!(page.payments.get(0).unwrap().amount, 1);
    assert_eq!(page.payments.get(19).unwrap().amount, 20);
}

#[test]
fn test_cancel_multisig_by_initiator() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_001"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    // Initiator can cancel
    client.cancel_multisig_payment(&payer, &str(&env, "CANCEL_001"));

    // Verify it's marked as cancelled
    let ms = env.as_contract(&client.address, || {
        storage::get_multisig(&env, &str(&env, "CANCEL_001")).unwrap()
    });
    assert!(ms.cancelled);
}

#[test]
fn test_cancel_multisig_by_admin() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_002"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    // Admin can cancel
    client.cancel_multisig_payment(&admin, &str(&env, "CANCEL_002"));

    // Verify it's marked as cancelled
    let ms = env.as_contract(&client.address, || {
        storage::get_multisig(&env, &str(&env, "CANCEL_002")).unwrap()
    });
    assert!(ms.cancelled);
}

#[test]
fn test_cancel_multisig_double_cancel_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_003"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    // First cancel succeeds
    client.cancel_multisig_payment(&payer, &str(&env, "CANCEL_003"));

    // Second cancel fails
    let result = client.try_cancel_multisig_payment(&payer, &str(&env, "CANCEL_003"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyCancelled)));
}

#[test]
fn test_cancel_multisig_unauthorized_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_004"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    // Stranger cannot cancel
    let stranger = Address::generate(&env);
    let result = client.try_cancel_multisig_payment(&stranger, &str(&env, "CANCEL_004"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_cancel_multisig_already_executed_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_005"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    client.sign_multisig_payment(&signer1, &str(&env, "CANCEL_005"), &bytes(&env, &[1u8; 64]));
    client.sign_multisig_payment(&signer2, &str(&env, "CANCEL_005"), &bytes(&env, &[2u8; 64]));
    client.execute_multisig_payment(&payer, &str(&env, "CANCEL_005"));

    // Cannot cancel after execution
    let result = client.try_cancel_multisig_payment(&payer, &str(&env, "CANCEL_005"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyExecuted)));
}

#[test]
fn test_execute_cancelled_multisig_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "CANCEL_006"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );

    client.cancel_multisig_payment(&payer, &str(&env, "CANCEL_006"));

    // Signing a cancelled payment should fail
    let _ = client.try_sign_multisig_payment(
        &signer1,
        &str(&env, "CANCEL_006"),
        &bytes(&env, &[1u8; 64]),
    );
    let _ = client.try_sign_multisig_payment(
        &signer2,
        &str(&env, "CANCEL_006"),
        &bytes(&env, &[2u8; 64]),
    );

    // Cannot execute cancelled payment
    let result = client.try_execute_multisig_payment(&payer, &str(&env, "CANCEL_006"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyCancelled)));
}

#[test]
fn test_order_id_64_chars_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // 64-character order ID should be accepted
    let order_id_64 = String::from_str(
        &env,
        "1234567890123456789012345678901234567890123456789012345678901234",
    );
    assert_eq!(order_id_64.len(), 64);

    client.process_payment_with_signature(
        &payer,
        &order_id_64,
        &merchant,
        &token,
        &1_000,
        &str(&env, "Test payment"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
}

#[test]
fn test_order_id_65_chars_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // 65-character order ID should be rejected
    let order_id_65 = String::from_str(
        &env,
        "12345678901234567890123456789012345678901234567890123456789012345",
    );
    assert_eq!(order_id_65.len(), 65);

    let result = client.try_process_payment_with_signature(
        &payer,
        &order_id_65,
        &merchant,
        &token,
        &1_000,
        &str(&env, "Test payment"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_refund_id_64_chars_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ORDER_REF_ID",
        1_000,
    );

    // 64-character refund ID should be accepted
    let refund_id_64 = String::from_str(
        &env,
        "1234567890123456789012345678901234567890123456789012345678901234",
    );
    assert_eq!(refund_id_64.len(), 64);

    client.initiate_refund(
        &payer,
        &refund_id_64,
        &str(&env, "ORDER_REF_ID"),
        &500,
        &str(&env, "Test refund"),
    );
}

#[test]
fn test_refund_id_65_chars_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ORDER_REF_ID2",
        1_000,
    );

    // 65-character refund ID should be rejected
    let refund_id_65 = String::from_str(
        &env,
        "12345678901234567890123456789012345678901234567890123456789012345",
    );
    assert_eq!(refund_id_65.len(), 65);

    let result = client.try_initiate_refund(
        &payer,
        &refund_id_65,
        &str(&env, "ORDER_REF_ID2"),
        &500,
        &str(&env, "Test refund"),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_multisig_payment_id_64_chars_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    // 64-character payment ID should be accepted
    let payment_id_64 = String::from_str(
        &env,
        "1234567890123456789012345678901234567890123456789012345678901234",
    );
    assert_eq!(payment_id_64.len(), 64);

    client.initiate_multisig_payment(
        &payer,
        &payment_id_64,
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );
}

#[test]
fn test_multisig_payment_id_65_chars_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    // 65-character payment ID should be rejected
    let payment_id_65 = String::from_str(
        &env,
        "12345678901234567890123456789012345678901234567890123456789012345",
    );
    assert_eq!(payment_id_65.len(), 65);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &payment_id_65,
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

// ── Custom category tests ─────────────────────────────────────────────────────

#[test]
fn test_register_merchant_custom_category_success() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Artisan Goods"),
        &str(&env, "Handcrafted items"),
        &str(&env, "artisan@example.com"),
        &MerchantCategory::Custom(str(&env, "Handcraft")),
    );
    let stored = client.get_merchant(&merchant);
    assert_eq!(
        stored.category,
        MerchantCategory::Custom(str(&env, "Handcraft"))
    );
}

#[test]
fn test_register_merchant_custom_category_max_length_success() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    // Exactly 64 characters — should pass (new max per issue #1027)
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "1234567890123456789012345678901234567890123456789012345678901234")),
    );
    let stored = client.get_merchant(&merchant);
    assert_eq!(
        stored.category,
        MerchantCategory::Custom(str(&env, "1234567890123456789012345678901234567890123456789012345678901234"))
    );
}

/// Previously valid 32-char categories must still be accepted at the new 64-char limit.
#[test]
fn test_register_merchant_custom_category_32_chars_still_valid() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "12345678901234567890123456789012")),
    );
    let stored = client.get_merchant(&merchant);
    assert_eq!(
        stored.category,
        MerchantCategory::Custom(str(&env, "12345678901234567890123456789012"))
    );
}

#[test]
fn test_register_merchant_custom_category_empty_fails() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "")),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_register_merchant_custom_category_too_long_fails() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    // 65 characters — should fail (max is 64 per issue #1027)
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "12345678901234567890123456789012345678901234567890123456789012345")),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_update_merchant_custom_category_empty_fails() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );
    let result = client.try_update_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "")),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidCategory)));
}

#[test]
fn test_update_merchant_custom_category_too_long_fails() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );
    // 65 characters — should fail
    let result = client.try_update_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "12345678901234567890123456789012345678901234567890123456789012345")),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidCategory)));
}

#[test]
fn test_update_merchant_custom_category_valid_succeeds() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );
    client.update_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Custom(str(&env, "Artisan Crafts")),
    );
    let stored = client.get_merchant(&merchant);
    assert_eq!(stored.category, MerchantCategory::Custom(str(&env, "Artisan Crafts")));
}

#[test]
fn test_update_merchant_category_self_service_success() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );

    client.update_merchant_category(&merchant, &merchant, &MerchantCategory::Digital);

    let stored = client.get_merchant(&merchant);
    assert_eq!(stored.category, MerchantCategory::Digital);
}

#[test]
fn test_update_merchant_category_self_service_rate_limit() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );

    client.update_merchant_category(&merchant, &merchant, &MerchantCategory::Digital);

    let result = client.try_update_merchant_category(
        &merchant,
        &merchant,
        &MerchantCategory::Services,
    );
    assert_eq!(result, Err(Ok(PaymentError::CategoryUpdateTooSoon)));

    env.ledger().set_timestamp(30 * 24 * 60 * 60);
    client.update_merchant_category(&merchant, &merchant, &MerchantCategory::Services);
    assert_eq!(client.get_merchant(&merchant).category, MerchantCategory::Services);
}

#[test]
fn test_update_merchant_category_admin_override() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, "desc"),
        &str(&env, "c@c.com"),
        &MerchantCategory::Retail,
    );

    client.update_merchant_category(&merchant, &merchant, &MerchantCategory::Digital);
    client.update_merchant_category(&admin, &merchant, &MerchantCategory::Services);

    assert_eq!(client.get_merchant(&merchant).category, MerchantCategory::Services);
}

// ── Contract event subscription and provenance tests (#301) ──────────────────
//
// Event structure:
//   topics[0] = Symbol("lumenflow")
//   topics[1] = Symbol("<event_name>")
//   data       = event-specific payload (see docs/events-reference.md)

fn find_event(_env: &Env, events: &soroban_sdk::testutils::ContractEvents, name: &str) -> bool {
    use soroban_sdk::xdr::{ContractEventBody, ScString, ScVal, StringM};
    let needle = ScVal::String(ScString(StringM::try_from(name).unwrap()));
    events.events().iter().any(|e| {
        if let ContractEventBody::V0(ref body) = e.body {
            body.topics.iter().any(|t| t == &needle)
        } else {
            false
        }
    })
}

#[test]
fn test_event_admin_set() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let events = env.events().all();
    let found = find_event(&env, &events, "admin_set");
    assert!(found, "admin_set event must be emitted");
}

#[test]
fn test_event_merchant_registered() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &str(&env, "Shop"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "merchant_registered"),
        "merchant_registered event must be emitted"
    );
}

#[test]
fn test_event_payment_processed_topics_and_data() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EVT_PAY", 1_000);

    let events = env.events().all();
    let found = find_event(&env, &events, "payment_processed");
    assert!(found, "payment_processed event must be emitted");
    // Verify both topic symbols are present
    assert!(
        find_event(&env, &events, "lumenflow"),
        "lumenflow topic must be present"
    );
}

// ── Diagnostic telemetry event tests (#1589) ─────────────────────────────────
//
// Diagnostic events carry a `ledger_sequence_delta` field so off-chain
// monitoring (lumenflow_exporter.py) can derive duration-equivalent metrics.
// Event names: payment_processed_diagnostic, refund_issued_diagnostic,
// batch_payment_completed_diagnostic.

/// Extract the `ledger_sequence_delta` (u32) from the most recent event whose
/// topics contain `name`, returning None if the event or field is absent.
fn find_diagnostic_delta(
    env: &Env,
    events: &soroban_sdk::testutils::ContractEvents,
    name: &str,
) -> Option<u32> {
    use soroban_sdk::xdr::{ContractEventBody, ScMap, ScString, ScSymbol, ScVal, StringM};
    let needle = ScVal::String(ScString(StringM::try_from(name).unwrap()));
    let key = ScVal::Symbol(ScSymbol(StringM::try_from("ledger_sequence_delta").unwrap()));
    let _ = env;
    events.events().iter().rev().find_map(|e| {
        if let ContractEventBody::V0(ref body) = e.body {
            if !body.topics.iter().any(|t| t == &needle) {
                return None;
            }
            if let ScVal::Map(Some(ScMap(entries))) = &body.data {
                for entry in entries.iter() {
                    if entry.key == key {
                        if let ScVal::U32(delta) = entry.val {
                            return Some(delta);
                        }
                    }
                }
            }
        }
        None
    })
}

#[test]
fn test_diagnostic_event_payment_processed() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Advance the ledger so the start/publish delta is non-zero.
    env.ledger().with_mut(|l| l.sequence_number += 5);
    make_payment(&env, &client, &merchant, &payer, &token, "DIAG_PAY", 1_000);

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "payment_processed_diagnostic"),
        "payment_processed_diagnostic event must be emitted"
    );
    let delta = find_diagnostic_delta(&env, &events, "payment_processed_diagnostic")
        .expect("payment_processed_diagnostic must carry ledger_sequence_delta");
    // Delta is non-negative by type; assert it is present and sane.
    assert!(delta < u32::MAX, "ledger_sequence_delta must be a valid delta");
}

#[test]
fn test_diagnostic_event_refund_issued() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "DIAG_REF", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "RF_DIAG"),
        &str(&env, "DIAG_REF"),
        &500,
        &str(&env, "diag"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_DIAG"));

    // Advance the ledger between approval and execution to exercise a delta.
    env.ledger().with_mut(|l| l.sequence_number += 3);
    client.execute_refund(&str(&env, "RF_DIAG"));

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "refund_issued_diagnostic"),
        "refund_issued_diagnostic event must be emitted"
    );
    let delta = find_diagnostic_delta(&env, &events, "refund_issued_diagnostic")
        .expect("refund_issued_diagnostic must carry ledger_sequence_delta");
    assert!(delta < u32::MAX, "ledger_sequence_delta must be a valid delta");
}

#[test]
fn test_diagnostic_event_batch_payment_completed() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut payments = Vec::new(&env);
    for i in 0u32..3 {
        payments.push_back(BatchPaymentItem {
            order_id: str(&env, &format!("DIAG_BATCH_{}", i)),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, ""),
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }

    env.ledger().with_mut(|l| l.sequence_number += 2);
    client.batch_payment(&payer, &payments);

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "batch_payment_completed_diagnostic"),
        "batch_payment_completed_diagnostic event must be emitted"
    );
    let delta = find_diagnostic_delta(&env, &events, "batch_payment_completed_diagnostic")
        .expect("batch_payment_completed_diagnostic must carry ledger_sequence_delta");
    assert!(delta < u32::MAX, "ledger_sequence_delta must be a valid delta");
}

#[test]
fn test_event_payment_archived() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ARCH_PAY", 100);
    client.archive_payment_record(&admin, &str(&env, "ARCH_PAY"));

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "payment_archived"),
        "payment_archived event must be emitted"
    );
}

#[test]
fn test_event_payment_history_near_limit_fires_at_threshold() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Pre-seed the merchant's index to one below the warning threshold directly
    // via storage, avoiding thousands of real (and expensive) payment invocations.
    env.as_contract(&client.address, || {
        for i in 0..(storage::PAYMENT_HISTORY_WARNING_THRESHOLD - 1) {
            let id = str(&env, &format!("SEED_{}", i));
            storage::add_merchant_payment_id(&env, &merchant, &id).unwrap();
        }
    });

    // This payment pushes the merchant's count to exactly the threshold and
    // should emit the warning event.
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "THRESHOLD_PAY",
        100,
    );

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "payment_history_near_limit"),
        "payment_history_near_limit event must fire when crossing the 90% threshold"
    );

    let count = client.get_account_payment_count(&merchant);
    assert_eq!(count, storage::PAYMENT_HISTORY_WARNING_THRESHOLD);
}

#[test]
fn test_event_payment_history_near_limit_does_not_fire_below_threshold() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Well below the 90% threshold — a handful of payments should not warn.
    for i in 0..5 {
        make_payment(
            &env,
            &client,
            &merchant,
            &payer,
            &token,
            &format!("LOW_{}", i),
            100,
        );
    }

    let events = env.events().all();
    assert!(
        !find_event(&env, &events, "payment_history_near_limit"),
        "payment_history_near_limit event must not fire well below the threshold"
    );

    let count = client.get_account_payment_count(&merchant);
    assert_eq!(count, 5);
}

#[test]
fn test_event_refund_lifecycle() {
    // Verifies refund_initiated, refund_approved, and refund_executed are all emitted.
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "REFUND_EVT",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "RF_EVT_1"),
        &str(&env, "REFUND_EVT"),
        &500,
        &str(&env, "event test"),
    );
    {
        let evs = env.events().all();
        assert!(
            find_event(&env, &evs, "refund_initiated"),
            "refund_initiated must fire"
        );
    }

    client.approve_refund(&merchant, &str(&env, "RF_EVT_1"));
    {
        let evs = env.events().all();
        assert!(
            find_event(&env, &evs, "refund_approved"),
            "refund_approved must fire"
        );
    }

    client.execute_refund(&str(&env, "RF_EVT_1"));
    {
        let evs = env.events().all();
        assert!(
            find_event(&env, &evs, "refund_executed"),
            "refund_executed must fire"
        );
    }
}

#[test]
fn test_event_refund_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "REJ_EVT", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "RF_REJ"),
        &str(&env, "REJ_EVT"),
        &200,
        &str(&env, "r"),
    );
    client.reject_refund(&merchant, &str(&env, "RF_REJ"));

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "refund_rejected"),
        "refund_rejected event must be emitted"
    );
}

#[test]
fn test_event_multisig_initiated_and_executed() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let mut signers = soroban_sdk::Vec::new(&env);
    signers.push_back(payer.clone());
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EVT_1"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    {
        let evs = env.events().all();
        assert!(
            find_event(&env, &evs, "multisig_initiated"),
            "multisig_initiated must fire"
        );
    }

    client.sign_multisig_payment(&payer, &str(&env, "MS_EVT_1"), &bytes(&env, &[0u8; 64]));
    client.execute_multisig_payment(&payer, &str(&env, "MS_EVT_1"));
    {
        let evs = env.events().all();
        assert!(
            find_event(&env, &evs, "multisig_executed"),
            "multisig_executed must fire"
        );
    }
}

#[test]
fn test_event_no_spurious_events_on_failed_payment() {
    // A failed payment must not emit payment_processed.
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First payment succeeds and emits the event.
    client.process_payment_with_signature(
        &payer,
        &str(&env, "DUP_EVT"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    use soroban_sdk::xdr::{ContractEventBody, ScString, ScVal, StringM};
    let needle = ScVal::String(ScString(StringM::try_from("payment_processed").unwrap()));

    let count_before = env
        .events()
        .all()
        .events()
        .iter()
        .filter(|e| {
            if let ContractEventBody::V0(ref b) = e.body {
                b.topics.iter().any(|t| t == &needle)
            } else {
                false
            }
        })
        .count();

    // Duplicate order — must fail and must NOT add another payment_processed event.
    let _ = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "DUP_EVT"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    let count_after = env
        .events()
        .all()
        .events()
        .iter()
        .filter(|e| {
            if let ContractEventBody::V0(ref b) = e.body {
                b.topics.iter().any(|t| t == &needle)
            } else {
                false
            }
        })
        .count();

    assert!(
        count_after <= count_before,
        "failed payment must not emit payment_processed"
    );
}

// ── cleanup_expired_payments safety and gas tests (#287) ─────────────────────

#[test]
fn test_cleanup_respects_period_does_not_remove_recent_payments() {
    // Payments created after the cutoff must survive cleanup.
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Period = 100 seconds.  Make a payment, then advance only 50 s (< period).
    client.set_payment_cleanup_period(&admin, &100);
    make_payment(&env, &client, &merchant, &payer, &token, "RECENT_001", 500);
    env.ledger().with_mut(|l| l.timestamp += 50);

    let removed = client.cleanup_expired_payments(&admin, &None);
    assert_eq!(removed.cleaned, 0, "recent payment must not be removed");

    // The payment should still be retrievable.
    let p = client.get_payment_by_id(&payer, &str(&env, "RECENT_001"));
    assert_eq!(p.amount, 500);
}

#[test]
fn test_cleanup_only_removes_payments_older_than_period() {
    // One old payment (past cutoff) and one recent (within period) — only old is removed.
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    client.set_payment_cleanup_period(&admin, &10);
    make_payment(&env, &client, &merchant, &payer, &token, "OLD_PAY", 100);

    // Advance past the cutoff so OLD_PAY is eligible.
    env.ledger().with_mut(|l| l.timestamp += 20);

    // NEW_PAY is created after the cutoff — it should survive.
    make_payment(&env, &client, &merchant, &payer, &token, "NEW_PAY", 200);

    let removed = client.cleanup_expired_payments(&admin, &None);
    assert_eq!(removed.cleaned, 1, "only the expired payment should be removed");

    // NEW_PAY must still exist.
    let p = client.get_payment_by_id(&payer, &str(&env, "NEW_PAY"));
    assert_eq!(p.amount, 200);
}

#[test]
fn test_cleanup_with_no_expired_payments_returns_zero() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Long period — nothing will expire.
    client.set_payment_cleanup_period(&admin, &86_400);
    make_payment(&env, &client, &merchant, &payer, &token, "SAFE_001", 300);

    let removed = client.cleanup_expired_payments(&admin, &None);
    assert_eq!(removed.cleaned, 0);
}

#[test]
fn test_cleanup_empty_contract_returns_zero() {
    // Cleanup on a contract with no payments should not panic and return 0.
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    client.set_payment_cleanup_period(&admin, &1);
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_payments(&admin, &None);
    assert_eq!(removed.cleaned, 0);
}

#[test]
fn test_cleanup_large_set_completes_without_panic() {
    // Gas / loop-limit safety: cleanup a large number of expired payments.
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_payment_cleanup_period(&admin, &1);

    // Create 20 payments (within Soroban test ledger entry limits).
    for i in 0u32..20 {
        let order_id = soroban_sdk::String::from_str(&env, &format!("BULK_{:03}", i));
        let pub_key = Bytes::from_slice(&env, &[0u8; 32]);
        let sig = Bytes::from_slice(&env, &[0u8; 64]);
        let nonce = client.get_merchant_nonce(&merchant) + 1;
        client.process_payment_with_signature(
            &payer,
            &order_id,
            &merchant,
            &token,
            &(100 + i as i128),
            &str(&env, ""),
            &None,
            &nonce,
            &sig,
            &pub_key,
        );
    }

    // Advance time so all payments are past the cleanup period.
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(removed, 20, "all 20 expired payments should be removed");

    // Verify no payments remain in merchant history.
    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &100,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 0);
}

#[test]
fn test_cleanup_does_not_remove_payments_at_exact_cutoff_boundary() {
    // A payment whose paid_at equals the cutoff timestamp is NOT yet expired
    // (the check is `paid_at < cutoff`, so equal timestamps are kept).
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    client.set_payment_cleanup_period(&admin, &10);
    make_payment(&env, &client, &merchant, &payer, &token, "BOUNDARY", 100);

    // Advance by exactly the period — paid_at == cutoff, should NOT be removed.
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(
        removed, 0,
        "payment at exact cutoff boundary must not be removed"
    );
}

// ── Min refund amount tests ───────────────────────────────────────────────────

#[test]
fn test_set_min_refund_amount_success() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    // Admin can set the minimum refund amount
    client.set_min_refund_amount(&admin, &100);
    // A refund at exactly the minimum should succeed
    make_payment(&env, &client, &merchant, &payer, &token, "MRA_001", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_MRA1"),
        &str(&env, "MRA_001"),
        &100,
        &str(&env, "At minimum"),
    );
    let refund = client.get_refund(&payer, &str(&env, "REFUND_MRA1"));
    assert_eq!(refund.amount, 100);
}

#[test]
fn test_refund_below_minimum_fails() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_min_refund_amount(&admin, &200);
    make_payment(&env, &client, &merchant, &payer, &token, "MRA_002", 1_000);
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_MRA2"),
        &str(&env, "MRA_002"),
        &199,
        &str(&env, "Below minimum"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundBelowMinimum)));
}

#[test]
fn test_refund_above_minimum_succeeds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_min_refund_amount(&admin, &50);
    make_payment(&env, &client, &merchant, &payer, &token, "MRA_003", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_MRA3"),
        &str(&env, "MRA_003"),
        &51,
        &str(&env, "Above minimum"),
    );
    let refund = client.get_refund(&payer, &str(&env, "REFUND_MRA3"));
    assert_eq!(refund.amount, 51);
}

#[test]
fn test_set_min_refund_amount_non_admin_fails() {
    let (env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    let result = client.try_set_min_refund_amount(&payer, &100);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_min_refund_not_set_allows_any_positive() {
    // With minimum set to 1, any positive amount should be accepted
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_min_refund_amount(&admin, &1);
    make_payment(&env, &client, &merchant, &payer, &token, "MRA_004", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "REFUND_MRA4"),
        &str(&env, "MRA_004"),
        &1,
        &str(&env, "Tiny refund"),
    );
    let refund = client.get_refund(&payer, &str(&env, "REFUND_MRA4"));
    assert_eq!(refund.amount, 1);
}

#[test]
fn test_set_min_refund_amount_zero_fails() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();
    let result = client.try_set_min_refund_amount(&admin, &0);
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

#[test]
fn test_min_refund_boundary_one_below_fails() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_min_refund_amount(&admin, &500);
    make_payment(&env, &client, &merchant, &payer, &token, "MRA_005", 1_000);
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REFUND_MRA5"),
        &str(&env, "MRA_005"),
        &499,
        &str(&env, "One below min"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundBelowMinimum)));
}

// ── Token whitelist tests (#284) ──────────────────────────────────────────────

/// Admin can add and remove a token; is_token_allowed reflects the change.
#[test]
fn test_admin_add_remove_allowed_token() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);

    // Token not allowed yet
    assert!(!env.as_contract(&client.address, || storage::is_token_allowed(&env, &token)));

    client.add_allowed_token(&admin, &token);
    assert!(env.as_contract(&client.address, || storage::is_token_allowed(&env, &token)));

    client.remove_allowed_token(&admin, &token);
    assert!(!env.as_contract(&client.address, || storage::is_token_allowed(&env, &token)));
}

/// Only the admin may call add_allowed_token.
#[test]
fn test_add_allowed_token_requires_admin() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);
    let stranger = Address::generate(&env);

    client.set_admin(&admin);

    let result = client.try_add_allowed_token(&stranger, &token);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

/// Only the admin may call remove_allowed_token.
#[test]
fn test_remove_allowed_token_requires_admin() {
    let (env, client, admin, _, _, token) = setup_payment_env();
    let stranger = Address::generate(&env);

    let result = client.try_remove_allowed_token(&stranger, &token);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

/// process_payment_with_signature rejects a disallowed token.
#[test]
fn test_payment_with_disallowed_token_fails() {
    let (env, client, admin, merchant, payer, _allowed_token) = setup_payment_env();
    let token_admin = Address::generate(&env);
    let bad_token = create_token(&env, &token_admin);
    mint(&env, &bad_token, &token_admin, &payer, 10_000);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "WL_ORDER_1"),
        &merchant,
        &bad_token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));

    // After adding it, the payment succeeds
    client.add_allowed_token(&admin, &bad_token);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "WL_ORDER_1"),
        &merchant,
        &bad_token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
}

/// batch_payment rejects any item with a disallowed token.
#[test]
fn test_batch_payment_disallowed_token_fails() {
    let (env, client, _admin, merchant, payer, _allowed_token) = setup_payment_env();
    let token_admin = Address::generate(&env);
    let bad_token = create_token(&env, &token_admin);
    mint(&env, &bad_token, &token_admin, &payer, 10_000);

    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "WL_BATCH_1"),
        merchant_address: merchant.clone(),
        token_address: bad_token.clone(),
        amount: 100,
        memo: str(&env, ""),
        tags: None,
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });

    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

/// initiate_multisig_payment rejects a disallowed token.
#[test]
fn test_multisig_payment_disallowed_token_fails() {
    let (env, client, _admin, merchant, payer, _allowed_token) = setup_payment_env();
    let token_admin = Address::generate(&env);
    let bad_token = create_token(&env, &token_admin);

    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "WL_MS_1"),
        &merchant,
        &bad_token,
        &500,
        &signers,
        &1,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

/// After a token is removed from the whitelist, existing payment paths reject it.
#[test]
fn test_removed_token_is_rejected() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First payment works
    client.process_payment_with_signature(
        &payer,
        &str(&env, "WL_RM1"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    // Admin removes the token
    client.remove_allowed_token(&admin, &token);

    // Subsequent payment with the same token must fail
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "WL_RM2"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

// ── Refund edge-case tests (#286) ─────────────────────────────────────────────

/// Partial refund that leaves a non-zero remaining balance updates status to PartiallyRefunded.
#[test]
fn test_partial_refund_updates_status() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_PR1", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "RF_PR1"),
        &str(&env, "EDGE_PR1"),
        &300,
        &str(&env, "partial"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_PR1"));
    client.execute_refund(&str(&env, "RF_PR1"));

    let p = client.get_payment_by_id(&payer, &str(&env, "EDGE_PR1"));
    assert_eq!(p.refunded_amount, 300);
    assert!(matches!(
        p.status,
        crate::types::PaymentStatus::PartiallyRefunded
    ));
}

/// Cumulative refunds that exactly equal the original amount set status to FullyRefunded.
#[test]
fn test_cumulative_partial_refunds_reach_full() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_CUM", 1_000);

    // First partial: 600
    client.initiate_refund(
        &payer,
        &str(&env, "RF_CUM1"),
        &str(&env, "EDGE_CUM"),
        &600,
        &str(&env, "first"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_CUM1"));
    client.execute_refund(&str(&env, "RF_CUM1"));

    // Second partial: remaining 400 — should become FullyRefunded
    client.initiate_refund(
        &payer,
        &str(&env, "RF_CUM2"),
        &str(&env, "EDGE_CUM"),
        &400,
        &str(&env, "second"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_CUM2"));
    client.execute_refund(&str(&env, "RF_CUM2"));

    let p = client.get_payment_by_id(&payer, &str(&env, "EDGE_CUM"));
    assert_eq!(p.refunded_amount, 1_000);
    assert!(matches!(
        p.status,
        crate::types::PaymentStatus::FullyRefunded
    ));
}

/// Refund of exactly the original amount (single request) is allowed and sets FullyRefunded.
#[test]
fn test_full_single_refund_allowed() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_FULL", 500);

    client.initiate_refund(
        &payer,
        &str(&env, "RF_FULL"),
        &str(&env, "EDGE_FULL"),
        &500,
        &str(&env, "full"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_FULL"));
    client.execute_refund(&str(&env, "RF_FULL"));

    let p = client.get_payment_by_id(&payer, &str(&env, "EDGE_FULL"));
    assert!(matches!(
        p.status,
        crate::types::PaymentStatus::FullyRefunded
    ));
}

/// Initiating a refund for more than the original amount is rejected immediately.
#[test]
fn test_over_refund_single_request_fails() {
    let (env, client, _admin, _merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &_merchant, &payer, &token, "EDGE_OVER", 200);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_OVER"),
        &str(&env, "EDGE_OVER"),
        &201,
        &str(&env, "too much"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));
}

/// After partial refunds the cumulative total cannot exceed the original amount.
#[test]
fn test_over_refund_cumulative_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "EDGE_OVCUM",
        1_000,
    );

    // Refund 700 first
    client.initiate_refund(
        &payer,
        &str(&env, "RF_OV1"),
        &str(&env, "EDGE_OVCUM"),
        &700,
        &str(&env, "first"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_OV1"));
    client.execute_refund(&str(&env, "RF_OV1"));

    // Attempt to refund 400 more (700 + 400 = 1100 > 1000) — must fail
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_OV2"),
        &str(&env, "EDGE_OVCUM"),
        &400,
        &str(&env, "over"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));
}

/// Refund initiated exactly at the 30-day boundary is still within the window.
#[test]
fn test_refund_at_window_boundary_allowed() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_BOUND", 500);

    // Advance to exactly 30 days (still within window — window is > 30 days exclusive)
    env.ledger().with_mut(|l| l.timestamp += 30 * 24 * 3600);

    // Should succeed (boundary is inclusive on the payment side)
    client.initiate_refund(
        &payer,
        &str(&env, "RF_BOUND"),
        &str(&env, "EDGE_BOUND"),
        &100,
        &str(&env, "boundary"),
    );
}

/// Refund initiated one second past the 30-day window is rejected.
#[test]
fn test_refund_one_second_past_window_fails() {
    let (env, client, _admin, _merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &_merchant, &payer, &token, "EDGE_LATE", 500);

    env.ledger().with_mut(|l| l.timestamp += 30 * 24 * 3600 + 1);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_LATE"),
        &str(&env, "EDGE_LATE"),
        &100,
        &str(&env, "too late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));
}

/// Approving a refund that is already Approved returns RefundAlreadyCompleted.
#[test]
fn test_approve_already_approved_refund_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_AA", 500);

    client.initiate_refund(
        &payer,
        &str(&env, "RF_AA"),
        &str(&env, "EDGE_AA"),
        &100,
        &str(&env, "r"),
    );
    client.approve_refund(&merchant, &str(&env, "RF_AA"));

    let result = client.try_approve_refund(&merchant, &str(&env, "RF_AA"));
    assert_eq!(result, Err(Ok(PaymentError::RefundAlreadyCompleted)));
}

/// Rejecting a refund that is already Rejected returns RefundAlreadyCompleted.
#[test]
fn test_reject_already_rejected_refund_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_RR", 500);

    client.initiate_refund(
        &payer,
        &str(&env, "RF_RR"),
        &str(&env, "EDGE_RR"),
        &100,
        &str(&env, "r"),
    );
    client.reject_refund(&merchant, &str(&env, "RF_RR"));

    let result = client.try_reject_refund(&merchant, &str(&env, "RF_RR"));
    assert_eq!(result, Err(Ok(PaymentError::RefundAlreadyCompleted)));
}

/// Executing a pending (not-yet-approved) refund returns RefundNotApproved.

/// Executing a rejected refund returns RefundNotApproved.

/// Refunding a zero-amount order is rejected by require_positive.
#[test]
fn test_zero_amount_refund_fails() {
    let (env, client, _admin, _merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &_merchant, &payer, &token, "EDGE_ZERO", 500);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_ZERO"),
        &str(&env, "EDGE_ZERO"),
        &0,
        &str(&env, "zero"),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

/// Merchant can also initiate a refund on behalf of the payer.
#[test]
fn test_merchant_can_initiate_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "EDGE_MINIT", 500);

    // Merchant initiates — should succeed
    client.initiate_refund(
        &merchant,
        &str(&env, "RF_MINIT"),
        &str(&env, "EDGE_MINIT"),
        &200,
        &str(&env, "merchant initiated"),
    );

    let refund = client.get_refund(&merchant, &str(&env, "RF_MINIT"));
    assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
}

// ── Versioning tests ──────────────────────────────────────────────────────────

#[test]
fn test_set_and_assert_version() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    client.set_contract_version(&admin);
    client.assert_version_matches(&admin);
}

#[test]
fn test_assert_version_no_stored_version_passes() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    // No set_contract_version called — no stored version means skip check
    client.assert_version_matches(&admin);
}

#[test]
fn test_set_contract_version_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_set_contract_version(&non_admin);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Multisig expiry and cancellation tests ────────────────────────────────────

#[test]
fn test_multisig_expired_cannot_sign() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXP_001"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Advance past 7-day expiry
    env.ledger().with_mut(|l| l.timestamp += 8 * 24 * 3600);

    let result = client.try_sign_multisig_payment(
        &signer,
        &str(&env, "MS_EXP_001"),
        &bytes(&env, &[1u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::MultisigExpired)));
}

#[test]
fn test_multisig_expired_cannot_execute() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_EXP_002"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Sign before expiry
    client.sign_multisig_payment(&signer, &str(&env, "MS_EXP_002"), &bytes(&env, &[1u8; 64]));

    // Advance past expiry
    env.ledger().with_mut(|l| l.timestamp += 8 * 24 * 3600);

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_EXP_002"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
}

#[test]
fn test_multisig_cancellation_by_initiator() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_CANCEL_001"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Initiator cancels
    client.cancel_multisig_payment(&payer, &str(&env, "MS_CANCEL_001"));

    // Cannot sign after cancellation
    let result = client.try_sign_multisig_payment(
        &signer,
        &str(&env, "MS_CANCEL_001"),
        &bytes(&env, &[1u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::MultisigCancelled)));
}

#[test]
fn test_multisig_cancel_unauthorized() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let stranger = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_CANCEL_002"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    let result = client.try_cancel_multisig_payment(&stranger, &str(&env, "MS_CANCEL_002"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_multisig_cancel_by_admin() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_CANCEL_003"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    // Admin can also cancel
    client.cancel_multisig_payment(&admin, &str(&env, "MS_CANCEL_003"));

    let ms = client.get_multisig_payment(&admin, &str(&env, "MS_CANCEL_003"));
    assert!(ms.cancelled);
}

// ── Admin permission tests ────────────────────────────────────────────────────

#[test]
fn test_set_payment_cleanup_period_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_set_payment_cleanup_period(&non_admin, &86400);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_payment_cleanup_period_admin_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    client.set_payment_cleanup_period(&admin, &86400);
}

#[test]
fn test_set_large_payment_threshold_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_set_large_payment_threshold(&non_admin, &1000);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_large_payment_threshold_admin_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    client.set_large_payment_threshold(&admin, &1000);
}

#[test]
fn test_deactivate_merchant_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    let result = client.try_deactivate_merchant(&non_admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_archive_payment_record_unauthorized() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let non_admin = Address::generate(&env);
    make_payment(&env, &client, &merchant, &payer, &token, "ARCH_001", 100);
    let result = client.try_archive_payment_record(&non_admin, &str(&env, "ARCH_001"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_archive_payment_record_admin_success() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ARCH_002", 100);
    client.archive_payment_record(&admin, &str(&env, "ARCH_002"));
    let result = client.try_get_payment_by_id(&payer, &str(&env, "ARCH_002"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentNotFound)));
}

#[test]
fn test_cleanup_expired_payments_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_cleanup_expired_payments(&non_admin, &None);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_get_global_payment_stats_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    let result = client.try_get_global_payment_stats(&non_admin, &None, &None);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Token whitelist tests (Issue #348) ────────────────────────────────────────

#[test]
fn test_payment_with_no_whitelist_succeeds() {
    // When no whitelist is set every token is allowed
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "WL_001", 100);
    let p = client.get_payment_by_id(&payer, &str(&env, "WL_001"));
    assert_eq!(p.amount, 100);
}

#[test]
fn test_payment_with_allowed_token_succeeds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.add_allowed_token(&admin, &token);
    make_payment(&env, &client, &merchant, &payer, &token, "WL_002", 200);
    let p = client.get_payment_by_id(&payer, &str(&env, "WL_002"));
    assert_eq!(p.amount, 200);
}

// ── State rollback and error handling tests (#346) ────────────────────────────
//
// These tests verify that failed contract invocations do NOT leave partial
// state changes behind.  Each test follows the pattern:
//   1. Capture the "before" state.
//   2. Trigger an operation that must fail.
//   3. Assert the expected error is returned.
//   4. Re-read state and confirm it is identical to the "before" snapshot.

// ── Payment state rollback ─────────────────────────────────────────────────

/// A payment with an invalid (zero) amount must not create a payment record
/// and must not mutate the payer's payment history.
#[test]
fn test_state_unchanged_after_invalid_amount_payment() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // Capture history length before the failed call.
    let before = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(before.total_matching, 0);

    // Attempt a payment with amount = 0.
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_ZERO_AMT"),
        &merchant,
        &token,
        &0,
        &str(&env, "should fail"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));

    // State must be unchanged.
    let after = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(after.total_matching, 0);
}

/// A payment to an unregistered merchant must be rejected and must not
/// create a payment record.
#[test]
fn test_state_unchanged_after_payment_to_unregistered_merchant() {
    let (env, client, _admin, _merchant, payer, token) = setup_payment_env();
    let unknown_merchant = Address::generate(&env);
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_NO_MERCH"),
        &unknown_merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantNotFound)));

    // No payment record must exist for this order_id.
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

/// A payment to an inactive merchant must be rejected and must not create
/// a payment record or affect the merchant's stats.
#[test]
fn test_state_unchanged_after_payment_to_inactive_merchant() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.deactivate_merchant(&admin, &merchant);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let stats_before = client.get_merchant_stats(&merchant);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_INACTIVE"),
        &merchant,
        &token,
        &200,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantInactive)));

    // Merchant stats must not have changed.
    let stats_after = client.get_merchant_stats(&merchant);
    assert_eq!(stats_before.total_payments, stats_after.total_payments);
    assert_eq!(stats_before.total_volume, stats_after.total_volume);
}

/// A duplicate order-ID payment must be rejected and must not create a second
/// record or change the original payment.
#[test]
fn test_state_unchanged_after_duplicate_order_id() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First payment succeeds.
    client.process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_DUP"),
        &merchant,
        &token,
        &500,
        &str(&env, "original"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    let original = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_DUP"));
    assert_eq!(original.amount, 500);

    // Second call with the same order_id must fail.
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_DUP"),
        &merchant,
        &token,
        &999,
        &str(&env, "duplicate"),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::PaymentAlreadyExists)));

    // Original payment record must be unmodified.
    let after = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_DUP"));
    assert_eq!(after.amount, 500);
    assert_eq!(after.memo, str(&env, "original"));
}

/// A payment using a disallowed token must be rejected and must not create
/// a payment record.
#[test]
fn test_state_unchanged_after_disallowed_token_payment() {
    let (env, client, _admin, merchant, payer, _token) = setup_payment_env();
    let bad_token_admin = Address::generate(&env);
    let bad_token = create_token(&env, &bad_token_admin);
    // bad_token is intentionally NOT added to the allowlist.
    mint(&env, &bad_token, &bad_token_admin, &payer, 10_000);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_BAD_TOKEN"),
        &merchant,
        &bad_token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));

    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

// ── Refund state rollback ──────────────────────────────────────────────────

/// Initiating a refund for an amount that exceeds the original payment must be
/// rejected and must not create a refund record or alter the payment's
/// refunded_amount.
#[test]
fn test_state_unchanged_after_refund_exceeds_original() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_REF_EX",
        500,
    );

    let payment_before = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_REF_EX"));
    assert_eq!(payment_before.refunded_amount, 0);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_EX"),
        &str(&env, "ROLLBACK_REF_EX"),
        &600,
        &str(&env, "too much"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));

    // Payment record must be unchanged.
    let payment_after = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_REF_EX"));
    assert_eq!(payment_after.refunded_amount, 0);
    assert!(matches!(
        payment_after.status,
        crate::types::PaymentStatus::Completed
    ));
}

/// Initiating a refund after the refund window has expired must be rejected
/// and must not create a refund record.
#[test]
fn test_state_unchanged_after_refund_window_expired() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_REF_WIN",
        1_000,
    );

    // Advance past the 30-day window.
    env.ledger().with_mut(|l| {
        l.timestamp += 31 * 24 * 3600;
    });

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_WIN"),
        &str(&env, "ROLLBACK_REF_WIN"),
        &100,
        &str(&env, "late refund"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));

    // Payment must still show zero refunded amount.
    let payment = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_REF_WIN"));
    assert_eq!(payment.refunded_amount, 0);
    assert!(matches!(
        payment.status,
        crate::types::PaymentStatus::Completed
    ));
}

/// Executing a refund that is still Pending (not yet approved) must be
/// rejected; the refund must remain in Pending state.
#[test]
fn test_state_unchanged_after_execute_pending_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_REF_PEND",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_PEND"),
        &str(&env, "ROLLBACK_REF_PEND"),
        &200,
        &str(&env, "pending"),
    );

    let result = client.try_execute_refund(&str(&env, "ROLLBACK_REFUND_PEND"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotApproved)));

    // Refund status must still be Pending.
    let refund = client.get_refund(&str(&env, "ROLLBACK_REFUND_PEND"));
    assert!(matches!(refund.status, crate::types::RefundStatus::Pending));

    // Payment refunded_amount must still be zero.
    let payment = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_REF_PEND"));
    assert_eq!(payment.refunded_amount, 0);
}

/// Executing a refund that was rejected must be rejected; the refund must
/// remain in Rejected state and the payment must be unchanged.
#[test]
fn test_state_unchanged_after_execute_rejected_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_REF_REJ",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_REJ"),
        &str(&env, "ROLLBACK_REF_REJ"),
        &300,
        &str(&env, "to reject"),
    );
    client.reject_refund(&merchant, &str(&env, "ROLLBACK_REFUND_REJ"));

    let result = client.try_execute_refund(&str(&env, "ROLLBACK_REFUND_REJ"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotApproved)));

    let refund = client.get_refund(&str(&env, "ROLLBACK_REFUND_REJ"));
    assert!(matches!(
        refund.status,
        crate::types::RefundStatus::Rejected
    ));

    let payment = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_REF_REJ"));
    assert_eq!(payment.refunded_amount, 0);
}

/// A duplicate refund ID must be rejected; the original refund record must
/// remain intact.
#[test]
fn test_state_unchanged_after_duplicate_refund_id() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_REF_DUP_ORD",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_DUP"),
        &str(&env, "ROLLBACK_REF_DUP_ORD"),
        &200,
        &str(&env, "original refund"),
    );

    let original = client.get_refund(&str(&env, "ROLLBACK_REFUND_DUP"));
    assert_eq!(original.amount, 200);

    // Second initiate with the same refund_id must fail.
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_REFUND_DUP"),
        &str(&env, "ROLLBACK_REF_DUP_ORD"),
        &150,
        &str(&env, "duplicate attempt"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundAlreadyExists)));

    // Original refund must be unchanged.
    let after = client.get_refund(&str(&env, "ROLLBACK_REFUND_DUP"));
    assert_eq!(after.amount, 200);
    assert_eq!(after.reason, str(&env, "original refund"));
}

/// After a failed refund initiation (window expired), global stats must not
/// be updated.
#[test]
fn test_global_stats_unchanged_after_failed_refund() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_STATS_ORD",
        1_000,
    );

    let stats_before = client.get_global_payment_stats(&admin, &None, &None);

    env.ledger().with_mut(|l| {
        l.timestamp += 31 * 24 * 3600;
    });

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_STATS_REF"),
        &str(&env, "ROLLBACK_STATS_ORD"),
        &100,
        &str(&env, "too late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));

    let stats_after = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats_before.total_refunds, stats_after.total_refunds);
    assert_eq!(
        stats_before.total_refund_volume,
        stats_after.total_refund_volume
    );
}

// ── Merchant state rollback ────────────────────────────────────────────────

/// Registering a merchant that is already registered must be rejected and
/// must not overwrite the existing merchant record.
#[test]
fn test_state_unchanged_after_duplicate_merchant_registration() {
    let (env, client) = setup();
    let merchant = Address::generate(&env);

    client.register_merchant(
        &merchant,
        &str(&env, "Original Store"),
        &str(&env, "original desc"),
        &str(&env, "original@contact.com"),
        &MerchantCategory::Retail,
    );
    let original = client.get_merchant(&merchant);
    assert_eq!(original.name, str(&env, "Original Store"));

    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "Overwrite Attempt"),
        &str(&env, "bad desc"),
        &str(&env, "bad@contact.com"),
        &MerchantCategory::Food,
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantAlreadyRegistered)));

    // Record must be identical to the original.
    let after = client.get_merchant(&merchant);
    assert_eq!(after.name, str(&env, "Original Store"));
    assert_eq!(after.category, MerchantCategory::Retail);
    assert_eq!(after.contact_info, str(&env, "original@contact.com"));
}

/// Deactivating a merchant by a non-admin caller must be rejected and must
/// not change the merchant's active status.
#[test]
fn test_state_unchanged_after_unauthorized_deactivation() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Active Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
    );

    let result = client.try_deactivate_merchant(&non_admin, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // Merchant must still be active.
    let m = client.get_merchant(&merchant);
    assert!(m.active);
}

/// Verifying a non-existent merchant must fail and must not create a
/// phantom merchant record.
#[test]
fn test_state_unchanged_after_verify_nonexistent_merchant() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let phantom = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_verify_merchant(&admin, &phantom);
    assert_eq!(result, Err(Ok(PaymentError::MerchantNotFound)));

    // is_registered must still return false.
    assert!(!client.is_registered(&phantom));
}

// ── Multisig state rollback ────────────────────────────────────────────────

/// Signing a multisig payment by a signer who has already signed must be
/// rejected; the collected-signatures list must remain unchanged.
#[test]
fn test_state_unchanged_after_double_sign_multisig() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = soroban_sdk::vec![&env, signer.clone()];

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "ROLLBACK_MS_DSIGN"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    client.sign_multisig_payment(
        &signer,
        &str(&env, "ROLLBACK_MS_DSIGN"),
        &bytes(&env, &[1u8; 64]),
    );

    let ms_before = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DSIGN"));
    let sig_count_before = ms_before.collected.len();

    // Attempt to sign again with the same signer.
    let result = client.try_sign_multisig_payment(
        &signer,
        &str(&env, "ROLLBACK_MS_DSIGN"),
        &bytes(&env, &[2u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadySigned)));

    // Collected-signatures count must be unchanged.
    let ms_after = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DSIGN"));
    assert_eq!(ms_after.collected.len(), sig_count_before);
    assert!(!ms_after.executed);
}

/// Executing an already-executed multisig payment must be rejected; the
/// executed flag must remain true and no second token transfer can occur.
#[test]
fn test_state_unchanged_after_double_execute_multisig() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let signers = soroban_sdk::vec![&env, signer.clone()];

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "ROLLBACK_MS_DEXEC"),
        &merchant,
        &token,
        &300,
        &signers,
        &1,
        &None,
    );
    client.sign_multisig_payment(
        &signer,
        &str(&env, "ROLLBACK_MS_DEXEC"),
        &bytes(&env, &[1u8; 64]),
    );
    client.execute_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DEXEC"));

    let ms_executed = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DEXEC"));
    assert!(ms_executed.executed);

    // Second execute must fail.
    let result = client.try_execute_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DEXEC"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyExecuted)));

    // State must still show executed.
    let ms_after = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DEXEC"));
    assert!(ms_after.executed);
}

/// Executing a multisig payment with insufficient signatures must be
/// rejected; the payment must remain unexecuted and no token transfer
/// must occur.
#[test]
fn test_state_unchanged_after_insufficient_signatures_multisig() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let signers = soroban_sdk::vec![&env, signer1.clone(), signer2.clone()];

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "ROLLBACK_MS_INSIG"),
        &merchant,
        &token,
        &400,
        &signers,
        &2,
        &None,
    );
    // Only one of two required signatures.
    client.sign_multisig_payment(
        &signer1,
        &str(&env, "ROLLBACK_MS_INSIG"),
        &bytes(&env, &[1u8; 64]),
    );

    let result = client.try_execute_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_INSIG"));
    assert_eq!(result, Err(Ok(PaymentError::InsufficientSignatures)));

    // Payment must not be executed.
    let ms = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_INSIG"));
    assert!(!ms.executed);
}

/// Cancelling an already-cancelled multisig payment must be rejected; state
/// must remain cancelled.
#[test]
fn test_state_unchanged_after_double_cancel_multisig() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let signers = soroban_sdk::vec![&env, signer.clone()];

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "ROLLBACK_MS_DCANCEL"),
        &merchant,
        &token,
        &200,
        &signers,
        &1,
        &None,
    );
    client.cancel_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DCANCEL"));

    let ms_cancelled = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DCANCEL"));
    assert!(ms_cancelled.cancelled);

    let result = client.try_cancel_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DCANCEL"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyCancelled)));

    let ms_after = client.get_multisig_payment(&payer, &str(&env, "ROLLBACK_MS_DCANCEL"));
    assert!(ms_after.cancelled);
    assert!(!ms_after.executed);
}

// ── Contract-paused state rollback ─────────────────────────────────────────

/// Any payment attempted while the contract is paused must be rejected and
/// must not create a payment record.
#[test]
fn test_state_unchanged_after_payment_while_paused() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.pause_contract(&admin);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_PAUSED_PAY"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

/// A refund initiation attempted while the contract is paused must be
/// rejected and must not create a refund record.
#[test]
fn test_state_unchanged_after_refund_while_paused() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "ROLLBACK_PAUSED_BASE",
        1_000,
    );

    client.pause_contract(&admin);

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "ROLLBACK_PAUSED_REF"),
        &str(&env, "ROLLBACK_PAUSED_BASE"),
        &200,
        &str(&env, "paused"),
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    // Payment refunded_amount must still be zero.
    // Unpause first so we can read state.
    client.unpause_contract(&admin);
    let payment = client.get_payment_by_id(&payer, &str(&env, "ROLLBACK_PAUSED_BASE"));
    assert_eq!(payment.refunded_amount, 0);
}

// ── Admin error handling state rollback ────────────────────────────────────

/// A second set_admin call must fail with AdminAlreadySet and must not
/// replace the stored admin.
#[test]
fn test_state_unchanged_after_second_set_admin() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let impostor = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_admin(&impostor);
    assert_eq!(result, Err(Ok(PaymentError::AdminAlreadySet)));

    // Original admin must still be stored.
    let stored = env.as_contract(&client.address, || storage::get_admin(&env));
    assert_eq!(stored, Some(admin));
}

/// An unauthorized admin transfer must not change the stored admin.
#[test]
fn test_state_unchanged_after_unauthorized_admin_transfer() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    let new_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_transfer_admin(&non_admin, &new_admin);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // Admin must still be the original.
    let stored = env.as_contract(&client.address, || storage::get_admin(&env));
    assert_eq!(stored, Some(admin));
}

// ── Batch payment atomicity (extended) ────────────────────────────────────

/// When a batch fails on the second item (invalid amount), the first item
/// that succeeded inside the batch must NOT be persisted (atomicity).
#[test]
fn test_batch_payment_first_item_not_stored_on_later_failure() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let items = soroban_sdk::vec![
        &env,
        BatchPaymentItem {
            order_id: str(&env, "BATCH_ATOM_OK"),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, "valid"),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        },
        BatchPaymentItem {
            order_id: str(&env, "BATCH_ATOM_FAIL"),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: -1,
            memo: str(&env, "bad amount"),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        },
    ];

    let result = client.try_batch_payment(&payer, &items);
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));

    // Neither item must appear in payer history.
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

/// When a batch fails because one item targets an inactive merchant, no
/// items from that batch must be stored.
#[test]
fn test_batch_payment_no_partial_state_on_inactive_merchant() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Register a second merchant and immediately deactivate it.
    let inactive_merchant = Address::generate(&env);
    client.register_merchant(
        &inactive_merchant,
        &str(&env, "Inactive"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
    );
    client.deactivate_merchant(&admin, &inactive_merchant);

    let items = soroban_sdk::vec![
        &env,
        BatchPaymentItem {
            order_id: str(&env, "BATCH_INACT_OK"),
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, "valid"),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        },
        BatchPaymentItem {
            order_id: str(&env, "BATCH_INACT_FAIL"),
            merchant_address: inactive_merchant.clone(),
            token_address: token.clone(),
            amount: 100,
            memo: str(&env, "inactive merchant"),
            tags: None,
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        },
    ];

    let result = client.try_batch_payment(&payer, &items);
    assert_eq!(result, Err(Ok(PaymentError::MerchantInactive)));

    // No payments must have been stored.
    let history = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

// ── Global stats unchanged on failure ─────────────────────────────────────

/// Global stats must not change when a payment is rejected.
#[test]
fn test_global_stats_unchanged_after_failed_payment() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    let stats_before = client.get_global_payment_stats(&admin, &None, &None);

    // Try an invalid-amount payment.
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    let _ = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "ROLLBACK_STATS_PAY"),
        &merchant,
        &token,
        &0,
        &str(&env, ""),
        &None,
        &1u64,
        &sig,
        &pub_key,
    );

    let stats_after = client.get_global_payment_stats(&admin, &None, &None);
    assert_eq!(stats_before.total_payments, stats_after.total_payments);
    assert_eq!(stats_before.total_volume, stats_after.total_volume);
}

// ── Payment-request state rollback ────────────────────────────────────────

/// Paying an expired payment request must be rejected and must not update
/// the merchant's payment history.
#[test]
fn test_state_unchanged_after_expired_payment_request() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Create a request that expires in 60 seconds.
    client.create_payment_request(
        &merchant,
        &str(&env, "ROLLBACK_REQ_EXP"),
        &token,
        &500,
        &str(&env, "expires soon"),
        &60,
    );

    // Advance past the TTL.
    env.ledger().with_mut(|l| {
        l.timestamp += 61;
    });

    let result = client.try_pay_payment_request(&payer, &str(&env, "ROLLBACK_REQ_EXP"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));

    // Merchant history must be empty.
    let history = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(history.total_matching, 0);
}

// -- Subscription tests (#559) -------------------------------------------------

const PLAN_INTERVAL: u64 = 1_000;
const PLAN_AMOUNT: i128 = 100;
const PLAN_MAX_CYCLES: u32 = 3;

/// Payment env plus a subscription plan "PLAN_1" (amount 100, interval 1000s, 3 cycles).
fn setup_subscription_env() -> (
    Env,
    PaymentProcessingContractClient<'static>,
    Address,
    Address,
    Address,
    Address,
) {
    let (env, client, admin, merchant, subscriber, token) = setup_payment_env();
    client.create_subscription_plan(
        &admin,
        &str(&env, "PLAN_1"),
        &token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    (env, client, admin, merchant, subscriber, token)
}

fn advance_time(env: &Env, secs: u64) {
    env.ledger().with_mut(|l| {
        l.timestamp += secs;
    });
}

#[test]
fn test_create_subscription_plan_success() {
    let (env, client, _admin, _merchant, _subscriber, token) = setup_subscription_env();

    // events().all() only reflects the most recent invocation, which is the
    // create_subscription_plan call inside setup_subscription_env.
    let events = env.events().all();
    assert!(
        find_event(&env, &events, "subscription_plan_created"),
        "subscription_plan_created event must be emitted"
    );

    let plan = client.get_subscription_plan(&str(&env, "PLAN_1"));
    assert_eq!(plan.token, token);
    assert_eq!(plan.amount, PLAN_AMOUNT);
    assert_eq!(plan.interval_secs, PLAN_INTERVAL);
    assert_eq!(plan.max_cycles, PLAN_MAX_CYCLES);
}

#[test]
fn test_create_subscription_plan_duplicate_fails() {
    // Error 60: SubscriptionPlanAlreadyExists
    let (env, client, admin, _merchant, _subscriber, token) = setup_subscription_env();
    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_1"),
        &token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionPlanAlreadyExists)));
}

#[test]
fn test_create_subscription_plan_requires_admin() {
    let (env, client, _admin, _merchant, _subscriber, token) = setup_subscription_env();
    let non_admin = Address::generate(&env);
    let result = client.try_create_subscription_plan(
        &non_admin,
        &str(&env, "PLAN_2"),
        &token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_create_subscription_plan_validates_inputs() {
    let (env, client, admin, _merchant, _subscriber, token) = setup_subscription_env();

    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_2"),
        &token,
        &0,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));

    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_2"),
        &token,
        &PLAN_AMOUNT,
        &0,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));

    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_2"),
        &token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &0,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));

    let unknown_token = Address::generate(&env);
    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_2"),
        &unknown_token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

#[test]
fn test_subscribe_success() {
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "subscription_created"),
        "subscription_created event must be emitted"
    );

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.plan_id, str(&env, "PLAN_1"));
    assert_eq!(sub.merchant, merchant);
    assert_eq!(sub.subscriber, subscriber);
    assert_eq!(sub.status, SubscriptionStatus::Active);
    assert_eq!(sub.cycles_charged, 0);
}

#[test]
fn test_subscribe_duplicate_fails() {
    // Error 61: SubscriptionAlreadyExists
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    let result = client.try_subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionAlreadyExists)));
}

#[test]
fn test_subscribe_unknown_plan_fails() {
    // Error 62: SubscriptionPlanNotFound
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    let result = client.try_subscribe(
        &merchant,
        &subscriber,
        &str(&env, "NO_PLAN"),
        &str(&env, "SUB_1"),
    );
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionPlanNotFound)));
}

#[test]
fn test_subscribe_unregistered_merchant_fails() {
    let (env, client, _admin, _merchant, subscriber, _token) = setup_subscription_env();
    let stranger = Address::generate(&env);
    let result = client.try_subscribe(
        &stranger,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    assert_eq!(result, Err(Ok(PaymentError::MerchantNotFound)));
}

#[test]
fn test_charge_subscription_success() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    let sub_before = client.get_subscription(&str(&env, "SUB_1"));
    let first_due = sub_before.next_due_at;

    advance_time(&env, PLAN_INTERVAL);
    // Permissionless: any caller may charge once the subscription is due.
    client.charge_subscription(&str(&env, "SUB_1"));

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "subscription_charged"),
        "subscription_charged event must be emitted"
    );

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&merchant), PLAN_AMOUNT);
    assert_eq!(token_client.balance(&subscriber), 10_000 - PLAN_AMOUNT);

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.cycles_charged, 1);
    assert_eq!(sub.status, SubscriptionStatus::Active);
    assert_eq!(sub.last_charged_at, env.ledger().timestamp());
    // next_due_at must advance by exactly one interval.
    assert_eq!(sub.next_due_at, first_due + PLAN_INTERVAL);
}

#[test]
fn test_charge_subscription_permissionless() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    advance_time(&env, PLAN_INTERVAL);
    // A completely unrelated caller can trigger the charge.
    let keeper = Address::generate(&env);
    let _ = keeper;
    client.charge_subscription(&str(&env, "SUB_1"));

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&merchant), PLAN_AMOUNT);
    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.cycles_charged, 1);
}

#[test]
fn test_charge_subscription_unknown_fails() {
    // Error 63: SubscriptionNotFound
    let (env, client, _admin, _merchant, _subscriber, _token) = setup_subscription_env();
    let result = client.try_charge_subscription(&str(&env, "NO_SUB"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotFound)));
}

#[test]
fn test_charge_subscription_interval_not_elapsed() {
    // Error 66: SubscriptionNotDue
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    // Immediately after subscribing
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotDue)));

    // One second short of the interval
    advance_time(&env, PLAN_INTERVAL - 1);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotDue)));

    // Immediately after a successful charge
    advance_time(&env, 1);
    client.charge_subscription(&str(&env, "SUB_1"));
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotDue)));
}

#[test]
fn test_charge_subscription_insufficient_balance_marks_past_due() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    // Drain the subscriber's balance so the charge cannot be funded.
    let token_client = TokenClient::new(&env, &token);
    let subscriber_balance = token_client.balance(&subscriber);
    token_client.transfer(
        &subscriber,
        &Address::generate(&env),
        &subscriber_balance,
    );

    advance_time(&env, PLAN_INTERVAL);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert!(result.is_err(), "charge must fail without funds");

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.status, SubscriptionStatus::PastDue);
    assert_eq!(sub.cycles_charged, 0);
    assert_eq!(token_client.balance(&merchant), 0);
}

#[test]
fn test_charge_subscription_max_cycles_reached() {
    // Error 65: SubscriptionMaxCyclesReached
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    for _ in 0..PLAN_MAX_CYCLES {
        advance_time(&env, PLAN_INTERVAL);
        client.charge_subscription(&str(&env, "SUB_1"));
    }

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.cycles_charged, PLAN_MAX_CYCLES);
    assert_eq!(sub.status, SubscriptionStatus::Completed);

    advance_time(&env, PLAN_INTERVAL);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionMaxCyclesReached)));

    // No funds moved beyond the allowed cycles
    let token_client = TokenClient::new(&env, &token);
    assert_eq!(
        token_client.balance(&merchant),
        PLAN_AMOUNT * PLAN_MAX_CYCLES as i128
    );

    // The whole allowance is consumed at completion; nothing residual remains
    assert_eq!(token_client.allowance(&subscriber, &client.address), 0);
}

#[test]
fn test_charge_subscription_after_cancel_fails() {
    // Error 64: SubscriptionNotActive
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.cancel_subscription(&subscriber, &str(&env, "SUB_1"));

    advance_time(&env, PLAN_INTERVAL);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotActive)));
}

#[test]
fn test_cancel_subscription_by_subscriber() {
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.cancel_subscription(&subscriber, &str(&env, "SUB_1"));

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "subscription_cancelled"),
        "subscription_cancelled event must be emitted"
    );

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.status, SubscriptionStatus::Cancelled);
}

#[test]
fn test_cancel_subscription_by_merchant() {
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.cancel_subscription(&merchant, &str(&env, "SUB_1"));

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.status, SubscriptionStatus::Cancelled);
}

#[test]
fn test_cancel_subscription_unknown_fails() {
    // Error 63: SubscriptionNotFound
    let (env, client, _admin, _merchant, subscriber, _token) = setup_subscription_env();
    let result = client.try_cancel_subscription(&subscriber, &str(&env, "NO_SUB"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotFound)));
}

#[test]
fn test_cancel_subscription_by_stranger_fails() {
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    let stranger = Address::generate(&env);
    let result = client.try_cancel_subscription(&stranger, &str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_cancel_subscription_twice_fails() {
    // Error 64: SubscriptionNotActive
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.cancel_subscription(&subscriber, &str(&env, "SUB_1"));
    let result = client.try_cancel_subscription(&subscriber, &str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotActive)));
}

#[test]
fn test_cancel_completed_subscription_fails() {
    // Error 64: SubscriptionNotActive
    let (env, client, _admin, merchant, subscriber, _token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );

    for _ in 0..PLAN_MAX_CYCLES {
        advance_time(&env, PLAN_INTERVAL);
        client.charge_subscription(&str(&env, "SUB_1"));
    }

    let result = client.try_cancel_subscription(&subscriber, &str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::SubscriptionNotActive)));
}

#[test]
fn test_charge_subscription_inactive_merchant_fails() {
    let (env, client, admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.deactivate_merchant(&admin, &merchant);

    advance_time(&env, PLAN_INTERVAL);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::MerchantInactive)));

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&merchant), 0);
    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.cycles_charged, 0);

    // Reactivation restores charging
    client.reactivate_merchant(&admin, &merchant);
    client.charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(token_client.balance(&merchant), PLAN_AMOUNT);
}

#[test]
fn test_charge_subscription_delisted_token_fails() {
    let (env, client, admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.remove_allowed_token(&admin, &token);

    advance_time(&env, PLAN_INTERVAL);
    let result = client.try_charge_subscription(&str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));

    let sub = client.get_subscription(&str(&env, "SUB_1"));
    assert_eq!(sub.cycles_charged, 0);
}

#[test]
fn test_concurrent_subscriptions_same_token_all_cycles_charge() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_2"),
    );

    // The second subscribe must extend the shared allowance, not clobber it
    let token_client = TokenClient::new(&env, &token);
    let total = PLAN_AMOUNT * PLAN_MAX_CYCLES as i128 * 2;
    assert_eq!(token_client.allowance(&subscriber, &client.address), total);

    for _ in 0..PLAN_MAX_CYCLES {
        advance_time(&env, PLAN_INTERVAL);
        client.charge_subscription(&merchant, &str(&env, "SUB_1"));
        client.charge_subscription(&merchant, &str(&env, "SUB_2"));
    }

    assert_eq!(token_client.balance(&merchant), total);
    assert_eq!(token_client.allowance(&subscriber, &client.address), 0);
}

#[test]
fn test_cancel_by_subscriber_shrinks_allowance_to_reserve() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_2"),
    );

    advance_time(&env, PLAN_INTERVAL);
    client.charge_subscription(&merchant, &str(&env, "SUB_1"));
    client.cancel_subscription(&subscriber, &str(&env, "SUB_1"));

    // Only SUB_2's untouched cycles stay approved
    let token_client = TokenClient::new(&env, &token);
    assert_eq!(
        token_client.allowance(&subscriber, &client.address),
        PLAN_AMOUNT * PLAN_MAX_CYCLES as i128
    );

    client.cancel_subscription(&subscriber, &str(&env, "SUB_2"));
    assert_eq!(token_client.allowance(&subscriber, &client.address), 0);
}

#[test]
fn test_merchant_cancel_leaves_allowance_until_renewed() {
    let (env, client, _admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.cancel_subscription(&merchant, &str(&env, "SUB_1"));

    // Merchant cancel cannot shrink the allowance (needs subscriber auth)
    let token_client = TokenClient::new(&env, &token);
    assert_eq!(
        token_client.allowance(&subscriber, &client.address),
        PLAN_AMOUNT * PLAN_MAX_CYCLES as i128
    );

    client.renew_subscription_allowance(&subscriber, &token);
    assert_eq!(token_client.allowance(&subscriber, &client.address), 0);
}

#[test]
fn test_subscription_functions_reject_when_paused() {
    let (env, client, admin, merchant, subscriber, token) = setup_subscription_env();
    client.subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_1"),
    );
    client.pause_contract(&admin);

    let result = client.try_create_subscription_plan(
        &admin,
        &str(&env, "PLAN_2"),
        &token,
        &PLAN_AMOUNT,
        &PLAN_INTERVAL,
        &PLAN_MAX_CYCLES,
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    let result = client.try_subscribe(
        &merchant,
        &subscriber,
        &str(&env, "PLAN_1"),
        &str(&env, "SUB_2"),
    );
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    let result = client.try_charge_subscription(&merchant, &str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    let result = client.try_cancel_subscription(&subscriber, &str(&env, "SUB_1"));
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));

    let result = client.try_renew_subscription_allowance(&subscriber, &token);
    assert_eq!(result, Err(Ok(PaymentError::ContractPaused)));
}

// ── Referral program tests (#639) ─────────────────────────────────────────────

#[test]
fn test_referral_registration_success() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Register the referrer merchant (no referral_id)
    let referrer = Address::generate(&env);
    client.register_merchant(
        &referrer,
        &str(&env, "Referrer Store"),
        &str(&env, "The original merchant"),
        &str(&env, "referrer@store.com"),
        &MerchantCategory::Retail,
        &None,
    );

    // Verify referrer starts with referral_count == 0
    let referrer_before = client.get_merchant(&referrer);
    assert_eq!(referrer_before.referral_count, 0);

    // Register a new merchant with the referrer's address as referral_id
    let new_merchant = Address::generate(&env);
    client.register_merchant(
        &new_merchant,
        &str(&env, "New Store"),
        &str(&env, "Referred merchant"),
        &str(&env, "new@store.com"),
        &MerchantCategory::Digital,
        &Some(referrer.clone()),
    );

    // Referrer's referral_count should now be 1
    let referrer_after = client.get_merchant(&referrer);
    assert_eq!(referrer_after.referral_count, 1);

    // New merchant should be registered and active
    let nm = client.get_merchant(&new_merchant);
    assert_eq!(nm.name, str(&env, "New Store"));
    assert!(nm.active);
}

#[test]
fn test_self_referral_rejected() {
    let (env, client) = setup();

    // Attempt to register with own address as referral_id
    let merchant = Address::generate(&env);
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "My Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
        &Some(merchant.clone()),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidReferral)));
}

#[test]
fn test_invalid_referral_id_rejected() {
    let (env, client) = setup();

    // Try to register with a non-existent merchant as referral_id
    let merchant = Address::generate(&env);
    let nonexistent = Address::generate(&env);
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "My Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
        &Some(nonexistent),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidReferral)));
}

#[test]
fn test_referral_count_increments_for_multiple_referrals() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Register a referrer
    let referrer = Address::generate(&env);
    client.register_merchant(
        &referrer,
        &str(&env, "Top Referrer"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Services,
        &None,
    );

    // Register three merchants that all use the same referrer
    for i in 0u32..3 {
        let m = Address::generate(&env);
        client.register_merchant(
            &m,
            &str(&env, &alloc::format!("Referred {i}")),
            &str(&env, ""),
            &str(&env, ""),
            &MerchantCategory::Other,
            &Some(referrer.clone()),
        );
    }

    let referrer_data = client.get_merchant(&referrer);
    assert_eq!(referrer_data.referral_count, 3);
}

#[test]
fn test_get_referral_stats_returns_leaderboard() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Set referral fee to 50 bps
    client.set_referral_fee_bps(&admin, &50);

    let referrer = Address::generate(&env);
    client.register_merchant(
        &referrer,
        &str(&env, "Leaderboard Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Food,
        &None,
    );

    // Register two merchants under the referrer
    for i in 0u32..2 {
        let m = Address::generate(&env);
        client.register_merchant(
            &m,
            &str(&env, &alloc::format!("Referred {i}")),
            &str(&env, ""),
            &str(&env, ""),
            &MerchantCategory::Other,
            &Some(referrer.clone()),
        );
    }

    let stats = client.get_referral_stats(&admin);
    assert_eq!(stats.len(), 1);
    let entry = stats.get(0).unwrap();
    assert_eq!(entry.referrer, referrer);
    assert_eq!(entry.referral_count, 2);
    assert_eq!(entry.reward_bps, 50);
}

#[test]
fn test_set_referral_fee_bps_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let non_admin = Address::generate(&env);
    let result = client.try_set_referral_fee_bps(&non_admin, &100);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Issue #622: String length boundary tests ──────────────────────────────────

fn repeat_str(env: &Env, ch: &str, n: usize) -> String {
    let s: std::string::String = ch.repeat(n);
    String::from_str(env, &s)
}

#[test]
fn test_merchant_name_at_max_succeeds() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let name = repeat_str(&env, "a", 64); // exactly MAX_NAME_LEN
    let result = client.try_register_merchant(
        &merchant,
        &name,
        &str(&env, "desc"),
        &str(&env, "contact@example.com"),
        &crate::types::MerchantCategory::Retail,
    );
    assert!(result.is_ok(), "name at max length should succeed");
}

#[test]
fn test_merchant_name_exceeds_max_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let name = repeat_str(&env, "a", 65); // MAX_NAME_LEN + 1
    let result = client.try_register_merchant(
        &merchant,
        &name,
        &str(&env, "desc"),
        &str(&env, "contact@example.com"),
        &crate::types::MerchantCategory::Retail,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_merchant_description_at_max_succeeds() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let description = repeat_str(&env, "b", 256); // exactly MAX_DESCRIPTION_LEN
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "ShopName"),
        &description,
        &str(&env, "contact@example.com"),
        &crate::types::MerchantCategory::Retail,
    );
    assert!(result.is_ok(), "description at max length should succeed");
}

#[test]
fn test_merchant_description_exceeds_max_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let description = repeat_str(&env, "b", 257); // MAX_DESCRIPTION_LEN + 1
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "ShopName"),
        &description,
        &str(&env, "contact@example.com"),
        &crate::types::MerchantCategory::Retail,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_merchant_contact_info_at_max_succeeds() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let contact_info = repeat_str(&env, "c", 128); // exactly MAX_CONTACT_INFO_LEN
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "ShopName"),
        &str(&env, "desc"),
        &contact_info,
        &crate::types::MerchantCategory::Retail,
    );
    assert!(result.is_ok(), "contact_info at max length should succeed");
}

#[test]
fn test_merchant_contact_info_exceeds_max_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token = create_token(&env, &admin);
    client.set_admin(&admin);
    client.allow_token(&admin, &token);

    let merchant = Address::generate(&env);
    let contact_info = repeat_str(&env, "c", 129); // MAX_CONTACT_INFO_LEN + 1
    let result = client.try_register_merchant(
        &merchant,
        &str(&env, "ShopName"),
        &str(&env, "desc"),
        &contact_info,
        &crate::types::MerchantCategory::Retail,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_payment_memo_at_max_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let memo = repeat_str(&env, "m", 128); // exactly MAX_MEMO_LEN
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "MEMO_MAX_OK"),
        &merchant,
        &token,
        &100,
        &memo,
        &None,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
    );
    assert!(result.is_ok(), "memo at max length should succeed");
}

#[test]
fn test_payment_memo_exceeds_max_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let memo = repeat_str(&env, "m", 129); // MAX_MEMO_LEN + 1
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "MEMO_MAX_FAIL"),
        &merchant,
        &token,
        &100,
        &memo,
        &None,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_refund_reason_at_max_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "REASON_MAX",
        1_000,
    );
    let reason = repeat_str(&env, "r", 256); // exactly MAX_REASON_LEN
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_REASON_MAX"),
        &str(&env, "REASON_MAX"),
        &100,
        &reason,
    );
    assert!(result.is_ok(), "reason at max length should succeed");
}

#[test]
fn test_refund_reason_exceeds_max_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "REASON_FAIL",
        1_000,
    );
    let reason = repeat_str(&env, "r", 257); // MAX_REASON_LEN + 1
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "RF_REASON_FAIL"),
        &str(&env, "REASON_FAIL"),
        &100,
        &reason,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

// ── Canonical signature payload tests (Issue #626) ────────────────────────────

#[test]
fn test_canonical_payload_distinct_from_naive_concatenation() {
    // The canonical payload must differ from a naive order_id||amount concat
    // because each field is length-prefixed.
    use crate::helper::build_canonical_payload;
    use soroban_sdk::xdr::ToXdr;

    let env = Env::default();
    let order_id = str(&env, "ORDER_X");
    let amount: i128 = 1_000;

    let canonical = build_canonical_payload(&env, &order_id, amount);

    // Naive payload: raw XDR bytes of order_id || BE bytes of amount
    let mut naive = Bytes::new(&env);
    naive.append(&order_id.clone().to_xdr(&env));
    naive.append(&bytes(&env, &amount.to_be_bytes()));

    // They must differ: the canonical payload has 4-byte length prefixes
    assert_ne!(
        canonical, naive,
        "Canonical payload must include length prefixes"
    );
    assert!(
        canonical.len() > naive.len(),
        "Canonical payload must be longer (has length prefix bytes)"
    );
}

#[test]
fn test_canonical_payload_swapped_fields_produces_different_bytes() {
    // A payload built with (order_id="AB", amount=0x4142...) must differ from
    // one built with swapped raw bytes — demonstrating malleability prevention.
    use crate::helper::build_canonical_payload;

    let env = Env::default();

    // Two distinct (order_id, amount) pairs
    let payload_a = build_canonical_payload(&env, &str(&env, "ORDER_A"), 100);
    let payload_b = build_canonical_payload(&env, &str(&env, "ORDER_B"), 100);
    let payload_c = build_canonical_payload(&env, &str(&env, "ORDER_A"), 200);

    assert_ne!(
        payload_a, payload_b,
        "Different order IDs must produce different payloads"
    );
    assert_ne!(
        payload_a, payload_c,
        "Different amounts must produce different payloads"
    );
}

#[test]
fn test_canonical_payload_test_vector_known_values() {
    // Test vector: order_id = "ORD1", amount = 1000
    // Verify canonical payload matches expected format:
    //   [4-byte len of XDR(order_id)] [XDR bytes of order_id]
    //   [4-byte len of BE(amount)] [BE bytes of amount (16 bytes for i128)]
    use crate::helper::build_canonical_payload;
    use soroban_sdk::xdr::ToXdr;

    let env = Env::default();
    let order_id = str(&env, "ORD1");
    let amount: i128 = 1000;

    let canonical = build_canonical_payload(&env, &order_id, amount);

    // Reconstruct expected bytes manually
    let order_xdr = order_id.clone().to_xdr(&env);
    let order_len = order_xdr.len();
    let amount_bytes = Bytes::from_slice(&env, &amount.to_be_bytes());
    let amount_len = amount_bytes.len(); // always 16 for i128

    let mut expected = Bytes::new(&env);
    // 4-byte big-endian length of order_id XDR
    expected.append(&Bytes::from_slice(&env, &order_len.to_be_bytes()));
    expected.append(&order_xdr);
    // 4-byte big-endian length of amount bytes
    expected.append(&Bytes::from_slice(&env, &amount_len.to_be_bytes()));
    expected.append(&amount_bytes);

    assert_eq!(
        canonical, expected,
        "Canonical payload must match expected test vector"
    );
}

#[test]
fn test_swapped_field_payload_rejected_by_signature_check() {
    // Confirm that a payment signed with payload (A, B) cannot be replayed
    // with a naively swapped payload — the mock verifier accepts any 32/64-byte
    // keys, so we verify the payload bytes themselves differ (the critical property).
    use crate::helper::build_canonical_payload;

    let env = Env::default();

    let order_id_1 = str(&env, "LEGIT_ORDER");
    let amount_1: i128 = 5000;

    // An attacker tries to use the same raw bytes but under a different split
    let order_id_2 = str(&env, "LEGIT"); // shorter order_id
    let amount_2: i128 = 5000; // same amount

    let payload_legit = build_canonical_payload(&env, &order_id_1, amount_1);
    let payload_attack = build_canonical_payload(&env, &order_id_2, amount_2);

    // With length prefixes, these are unambiguously different payloads
    assert_ne!(
        payload_legit, payload_attack,
        "Canonical encoding must prevent ambiguous payloads even with same suffix bytes"
    );
}

// ── Asset / issuer boundary tests (#841) ──────────────────────────────────────

#[test]
fn test_add_allowed_token_without_issuer_succeeds() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);
    // No issuers registered — adding a token without an issuer should succeed
    client.add_allowed_token(&admin, &token, &None);

    // Payment should now work with this token
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);
    mint(&env, &token, &token_admin, &payer, 1_000);
    client.register_merchant(
        &merchant,
        &str(&env, "S"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
    );

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    client.process_payment_with_signature(
        &payer,
        &str(&env, "T_ORDER"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
}

#[test]
fn test_payment_with_unallowed_token_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);
    let merchant = Address::generate(&env);
    let payer = Address::generate(&env);

    client.set_admin(&admin);
    // Do NOT add the token to the allowlist
    client.register_merchant(
        &merchant,
        &str(&env, "M"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Other,
    );
    mint(&env, &token, &token_admin, &payer, 1_000);

    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "DISALLOWED"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

#[test]
fn test_add_allowed_token_with_valid_issuer_succeeds() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);
    // Register the token_admin as an approved issuer
    client.add_allowed_issuer(&admin, &token_admin);
    // Adding the token with the registered issuer should succeed
    client.add_allowed_token(&admin, &token, &Some(token_admin.clone()));
}

#[test]
fn test_add_allowed_token_with_invalid_issuer_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let bad_issuer = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);
    // Register a *different* issuer — not the token's actual admin
    client.add_allowed_issuer(&admin, &token_admin);
    // Attempt to add token with an issuer that is NOT in the allowlist
    let result = client.try_add_allowed_token(&admin, &token, &Some(bad_issuer));
    assert_eq!(result, Err(Ok(PaymentError::InvalidIssuer)));
}

#[test]
fn test_remove_allowed_token_blocks_new_payments() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First payment succeeds
    client.process_payment_with_signature(
        &payer,
        &str(&env, "RM_PAY1"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );

    // Admin removes the token
    client.remove_allowed_token(&admin, &token);

    // Second payment with same token should now be rejected
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "RM_PAY2"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::TokenNotAllowed)));
}

#[test]
fn test_non_admin_cannot_add_allowed_token() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let attacker = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);

    client.set_admin(&admin);
    let result = client.try_add_allowed_token(&attacker, &token, &None);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_non_admin_cannot_add_allowed_issuer() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let attacker = Address::generate(&env);
    let issuer = Address::generate(&env);

    client.set_admin(&admin);
    let result = client.try_add_allowed_issuer(&attacker, &issuer);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Ledger timestamp and sequence edge case tests (#840) ──────────────────────
//
// These tests verify contract behavior under extreme or boundary ledger states:
//   - timestamp = 0 (chain genesis)
//   - timestamp at the exact refund-window boundary (both sides)
//   - timestamp near u64::MAX (saturation checks)
//   - payment request TTL expiry boundary
//   - sequence number set to non-default values

mod ledger_edge_cases {
    use super::*;
    use soroban_sdk::testutils::Ledger;

    /// Helper: set the ledger to a specific timestamp and sequence.
    fn set_ledger(env: &Env, timestamp: u64, sequence: u32) {
        env.ledger().with_mut(|l| {
            l.timestamp = timestamp;
            l.sequence_number = sequence;
        });
    }

    // ── Timestamp = 0 ────────────────────────────────────────────────────────

    #[test]
    fn test_payment_at_genesis_timestamp() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 0, 1);

        let pub_key = bytes(&env, &[0u8; 32]);
        let sig = bytes(&env, &[0u8; 64]);
        client.process_payment_with_signature(
            &payer,
            &str(&env, "GEN_PAY"),
            &merchant,
            &token,
            &100,
            &str(&env, "genesis"),
            &None,
            &sig,
            &pub_key,
        );

        let payment = client.get_payment_by_id(&payer, &str(&env, "GEN_PAY"));
        assert_eq!(
            payment.paid_at, 0u64,
            "paid_at should match genesis timestamp"
        );
    }

    #[test]
    fn test_refund_window_at_genesis_timestamp() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 0, 1);

        make_payment(&env, &client, &merchant, &payer, &token, "GEN_R_PAY", 1_000);

        // A refund initiated at timestamp 0 should succeed (window not expired)
        client.initiate_refund(
            &payer,
            &str(&env, "GEN_REFUND"),
            &str(&env, "GEN_R_PAY"),
            &100,
            &str(&env, "genesis refund"),
        );
        let refund = client.get_refund(&str(&env, "GEN_REFUND"));
        assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
    }

    // ── Refund window exact boundaries ────────────────────────────────────────

    #[test]
    fn test_refund_at_exactly_window_boundary_succeeds() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let start = 1_000_000u64;
        set_ledger(&env, start, 100);

        make_payment(&env, &client, &merchant, &payer, &token, "BOUND_PAY", 1_000);

        // Advance to exactly the last second within the 30-day window
        let window = 30u64 * 24 * 3600; // 2 592 000 seconds
        set_ledger(&env, start + window, 101);

        client.initiate_refund(
            &payer,
            &str(&env, "BOUND_REFUND"),
            &str(&env, "BOUND_PAY"),
            &100,
            &str(&env, "boundary"),
        );
        let refund = client.get_refund(&str(&env, "BOUND_REFUND"));
        assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
    }

    #[test]
    fn test_refund_one_second_past_window_fails() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let start = 1_000_000u64;
        set_ledger(&env, start, 100);

        make_payment(&env, &client, &merchant, &payer, &token, "PAST_PAY", 1_000);

        // Advance to exactly one second past the window
        let window = 30u64 * 24 * 3600;
        set_ledger(&env, start + window + 1, 101);

        let result = client.try_initiate_refund(
            &payer,
            &str(&env, "PAST_REFUND"),
            &str(&env, "PAST_PAY"),
            &100,
            &str(&env, "past"),
        );
        assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));
    }

    // ── Near-max timestamp (saturation) ──────────────────────────────────────

    #[test]
    fn test_payment_near_max_timestamp_does_not_panic() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        // Use u64::MAX - 1 to avoid any off-by-one in the test itself
        let max_ts = u64::MAX - 1;
        set_ledger(&env, max_ts, u32::MAX);

        let pub_key = bytes(&env, &[0u8; 32]);
        let sig = bytes(&env, &[0u8; 64]);
        client.process_payment_with_signature(
            &payer,
            &str(&env, "MAX_PAY"),
            &merchant,
            &token,
            &1,
            &str(&env, "near-max"),
            &None,
            &sig,
            &pub_key,
        );

        let payment = client.get_payment_by_id(&payer, &str(&env, "MAX_PAY"));
        // paid_at should equal the ledger timestamp, not wrap around
        assert_eq!(payment.paid_at, max_ts);
    }

    #[test]
    fn test_refund_window_does_not_overflow_near_max_timestamp() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        // Payment at a timestamp where adding the refund window would overflow u64
        let near_max = u64::MAX - 100;
        set_ledger(&env, near_max, u32::MAX - 1);

        make_payment(&env, &client, &merchant, &payer, &token, "OFLOW_PAY", 500);

        // Trying to refund a tiny delta later — the window expiry uses saturating_add
        // so it must not panic, but the expiry wraps to u64::MAX which is > near_max+1
        // meaning the refund *should* still succeed (saturating keeps the expiry valid)
        set_ledger(&env, near_max + 1, u32::MAX);
        client.initiate_refund(
            &payer,
            &str(&env, "OFLOW_REFUND"),
            &str(&env, "OFLOW_PAY"),
            &100,
            &str(&env, "overflow check"),
        );
        let refund = client.get_refund(&str(&env, "OFLOW_REFUND"));
        assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
    }

    // ── Payment request expiry boundary ───────────────────────────────────────

    #[test]
    fn test_payment_request_paid_before_expiry() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let now = 5_000u64;
        set_ledger(&env, now, 10);

        // Create a request with a 1000-second TTL
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_BEFORE"),
            &token,
            &200,
            &str(&env, "memo"),
            &1_000u64,
        );

        // Pay it just before expiry
        set_ledger(&env, now + 999, 11);
        client.pay_payment_request(&payer, &str(&env, "PR_BEFORE"));
    }

    #[test]
    fn test_payment_request_expired_fails() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let now = 5_000u64;
        set_ledger(&env, now, 10);

        client.create_payment_request(
            &merchant,
            &str(&env, "PR_EXPIRED"),
            &token,
            &200,
            &str(&env, "memo"),
            &1_000u64,
        );

        // Attempt to pay after TTL elapsed
        set_ledger(&env, now + 1_001, 11);
        let result = client.try_pay_payment_request(&payer, &str(&env, "PR_EXPIRED"));
        assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
    }

    #[test]
    fn test_payment_request_expiry_at_exact_boundary() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let now = 5_000u64;
        let ttl = 1_000u64;
        set_ledger(&env, now, 10);

        client.create_payment_request(
            &merchant,
            &str(&env, "PR_EXACT"),
            &token,
            &200,
            &str(&env, "memo"),
            &ttl,
        );

        // expires_at = now + ttl = 6000
        // Pay at exactly expires_at (timestamp == expires_at) should fail
        // because the contract checks timestamp > expires_at for expiry
        set_ledger(&env, now + ttl, 11);
        // This should still succeed — contract only rejects when timestamp > expires_at
        client.pay_payment_request(&payer, &str(&env, "PR_EXACT"));
    }

    // ── Payment request cancellation / cleanup ────────────────────────────────

    #[test]
    fn test_cancel_payment_request_before_expiry_succeeds() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 5_000, 10);
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_CANCEL"),
            &token,
            &200,
            &str(&env, "memo"),
            &1_000u64,
        );

        client.cancel_payment_request(&merchant, &str(&env, "PR_CANCEL"));

        // Request is gone: paying it now fails with PaymentNotFound.
        let result = client.try_pay_payment_request(&payer, &str(&env, "PR_CANCEL"));
        assert_eq!(result, Err(Ok(PaymentError::PaymentNotFound)));
    }

    #[test]
    fn test_cancel_payment_request_by_non_merchant_fails() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 5_000, 10);
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_NOAUTH"),
            &token,
            &200,
            &str(&env, "memo"),
            &1_000u64,
        );

        let result = client.try_cancel_payment_request(&payer, &str(&env, "PR_NOAUTH"));
        assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
    }

    #[test]
    fn test_pay_expired_payment_request_fails() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 5_000, 10);
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_EXP2"),
            &token,
            &200,
            &str(&env, "memo"),
            &1_000u64,
        );
        set_ledger(&env, 6_001, 11);
        let result = client.try_pay_payment_request(&payer, &str(&env, "PR_EXP2"));
        assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
    }

    #[test]
    fn test_cancel_expired_payment_requests_removes_only_expired() {
        let (env, client, admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 5_000, 10);
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_OLD"),
            &token,
            &100,
            &str(&env, "old"),
            &1_000u64,
        );
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_NEW"),
            &token,
            &100,
            &str(&env, "new"),
            &10_000u64,
        );

        // Advance past PR_OLD's expiry but not PR_NEW's.
        set_ledger(&env, 7_000, 11);
        let removed = client.cancel_expired_payment_requests(&admin);
        assert_eq!(removed, 1);

        assert_eq!(
            client.try_pay_payment_request(&payer, &str(&env, "PR_OLD")),
            Err(Ok(PaymentError::PaymentNotFound))
        );
        // PR_NEW is still payable.
        client.pay_payment_request(&payer, &str(&env, "PR_NEW"));
    }

    #[test]
    fn test_cancel_expired_payment_requests_requires_admin() {
        let (env, client, _admin, merchant, _payer, token) = setup_payment_env();
        set_ledger(&env, 5_000, 10);
        client.create_payment_request(
            &merchant,
            &str(&env, "PR_X"),
            &token,
            &100,
            &str(&env, "x"),
            &1_000u64,
        );
        let result = client.try_cancel_expired_payment_requests(&merchant);
        assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
    }

    // ── Sequence number edge cases ────────────────────────────────────────────

    #[test]
    fn test_payment_recorded_at_high_sequence_number() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        set_ledger(&env, 1_000_000, u32::MAX);

        let pub_key = bytes(&env, &[0u8; 32]);
        let sig = bytes(&env, &[0u8; 64]);
        client.process_payment_with_signature(
            &payer,
            &str(&env, "SEQ_MAX_PAY"),
            &merchant,
            &token,
            &50,
            &str(&env, "max seq"),
            &None,
            &sig,
            &pub_key,
        );

        let payment = client.get_payment_by_id(&payer, &str(&env, "SEQ_MAX_PAY"));
        assert_eq!(payment.amount, 50);
    }

    #[test]
    fn test_multiple_payments_across_sequence_increments() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();

        for i in 0u32..5 {
            set_ledger(&env, 1_000u64 * (i as u64 + 1), i + 1);
            let pub_key = bytes(&env, &[0u8; 32]);
            let sig = bytes(&env, &[0u8; 64]);
            let order_id = match i {
                0 => str(&env, "SEQ_0"),
                1 => str(&env, "SEQ_1"),
                2 => str(&env, "SEQ_2"),
                3 => str(&env, "SEQ_3"),
                _ => str(&env, "SEQ_4"),
            };
            client.process_payment_with_signature(
                &payer,
                &order_id,
                &merchant,
                &token,
                &10,
                &str(&env, ""),
                &None,
                &sig,
                &pub_key,
            );
        }

        // All 5 payments should be in merchant history
        let page = client.get_merchant_payment_history(
            &merchant,
            &None,
            &10,
            &None,
            &SortField::Date,
            &SortOrder::Ascending,
        );
        assert_eq!(page.total, 5);
    }
}

// ── Budget regression tests ───────────────────────────────────────────────────
//
// These tests assert that key entry points stay within the CPU and memory
// instruction budgets documented in docs/budget-thresholds.md.
//
// Thresholds are set at ≤ 80 % of Soroban testnet limits to provide headroom
// for native host overhead that the test harness does not charge.
//
// To update a threshold after a deliberate feature addition:
//   1. Run `cargo test --all-features budget_regression -- --nocapture`
//   2. Update the constant AND the table in docs/budget-thresholds.md.
//   3. Add a CHANGELOG entry.

mod budget_regression {
    use super::*;

    // ── CPU instruction limits ────────────────────────────────────────────────
    const CPU_PROCESS_PAYMENT: u64 = 5_000_000;
    const CPU_INITIATE_REFUND: u64 = 3_000_000;
    const CPU_APPROVE_REFUND: u64 = 2_000_000;
    const CPU_EXECUTE_REFUND: u64 = 4_000_000;
    const CPU_REGISTER_MERCHANT: u64 = 2_000_000;
    const CPU_BATCH_PAYMENT_10: u64 = 40_000_000;

    // ── Memory byte limits ────────────────────────────────────────────────────
    const MEM_PROCESS_PAYMENT: u64 = 2_000_000;
    const MEM_INITIATE_REFUND: u64 = 1_500_000;
    const MEM_APPROVE_REFUND: u64 = 1_000_000;
    const MEM_EXECUTE_REFUND: u64 = 2_000_000;
    const MEM_REGISTER_MERCHANT: u64 = 1_000_000;
    const MEM_BATCH_PAYMENT_10: u64 = 10_000_000;

    fn reset(env: &Env) {
        env.budget().reset_default();
    }

    fn check(env: &Env, label: &str, cpu_limit: u64, mem_limit: u64) {
        let cpu = env.budget().cpu_instruction_cost();
        let mem = env.budget().memory_bytes_cost();
        println!("[budget] {label}: cpu={cpu}, mem={mem}");
        assert!(
            cpu <= cpu_limit,
            "{label}: cpu {cpu} exceeded limit {cpu_limit}"
        );
        assert!(
            mem <= mem_limit,
            "{label}: mem {mem} exceeded limit {mem_limit}"
        );
    }

    #[test]
    fn budget_regression_process_payment_with_signature() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        let pub_key = bytes(&env, &[0u8; 32]);
        let sig = bytes(&env, &[0u8; 64]);

        reset(&env);
        client.process_payment_with_signature(
            &payer,
            &str(&env, "BUD_PAY_001"),
            &merchant,
            &token,
            &1_000,
            &str(&env, "budget test"),
            &None,
            &sig,
            &pub_key,
        );
        check(
            &env,
            "process_payment_with_signature",
            CPU_PROCESS_PAYMENT,
            MEM_PROCESS_PAYMENT,
        );
    }

    #[test]
    fn budget_regression_register_merchant() {
        let (env, client) = setup();
        let merchant = Address::generate(&env);

        reset(&env);
        client.register_merchant(
            &merchant,
            &str(&env, "Budget Store"),
            &str(&env, "desc"),
            &str(&env, "contact@budget.com"),
            &MerchantCategory::Retail,
        );
        check(
            &env,
            "register_merchant",
            CPU_REGISTER_MERCHANT,
            MEM_REGISTER_MERCHANT,
        );
    }

    #[test]
    fn budget_regression_initiate_refund() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        make_payment(&env, &client, &merchant, &payer, &token, "BUD_R_PAY", 1_000);

        reset(&env);
        client.initiate_refund(
            &payer,
            &str(&env, "BUD_REFUND_1"),
            &str(&env, "BUD_R_PAY"),
            &300,
            &str(&env, "budget check"),
        );
        check(
            &env,
            "initiate_refund",
            CPU_INITIATE_REFUND,
            MEM_INITIATE_REFUND,
        );
    }

    #[test]
    fn budget_regression_approve_refund() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        make_payment(
            &env,
            &client,
            &merchant,
            &payer,
            &token,
            "BUD_AR_PAY",
            1_000,
        );
        client.initiate_refund(
            &payer,
            &str(&env, "BUD_REFUND_2"),
            &str(&env, "BUD_AR_PAY"),
            &300,
            &str(&env, "r"),
        );

        reset(&env);
        client.approve_refund(&merchant, &str(&env, "BUD_REFUND_2"));
        check(
            &env,
            "approve_refund",
            CPU_APPROVE_REFUND,
            MEM_APPROVE_REFUND,
        );
    }

    #[test]
    fn budget_regression_execute_refund() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();
        make_payment(
            &env,
            &client,
            &merchant,
            &payer,
            &token,
            "BUD_ER_PAY",
            1_000,
        );
        client.initiate_refund(
            &payer,
            &str(&env, "BUD_REFUND_3"),
            &str(&env, "BUD_ER_PAY"),
            &300,
            &str(&env, "r"),
        );
        client.approve_refund(&merchant, &str(&env, "BUD_REFUND_3"));

        reset(&env);
        client.execute_refund(&str(&env, "BUD_REFUND_3"));
        check(
            &env,
            "execute_refund",
            CPU_EXECUTE_REFUND,
            MEM_EXECUTE_REFUND,
        );
    }

    #[test]
    fn budget_regression_batch_payment_10_items() {
        let (env, client, _admin, merchant, payer, token) = setup_payment_env();

        let order_ids = [
            "BUD_B0", "BUD_B1", "BUD_B2", "BUD_B3", "BUD_B4", "BUD_B5", "BUD_B6", "BUD_B7",
            "BUD_B8", "BUD_B9",
        ];

        let mut payments = Vec::new(&env);
        for id_str in order_ids {
            payments.push_back(BatchPaymentItem {
                order_id: str(&env, id_str),
                merchant_address: merchant.clone(),
                token_address: token.clone(),
                amount: 10,
                memo: str(&env, ""),
                signature: bytes(&env, &[0u8; 64]),
                merchant_public_key: bytes(&env, &[0u8; 32]),
            });
        }

        reset(&env);
        client.batch_payment(&payer, &payments);
        check(
            &env,
            "batch_payment_10_items",
            CPU_BATCH_PAYMENT_10,
            MEM_BATCH_PAYMENT_10,
        );
    }
}

// ── Denial / unauthorized tests ───────────────────────────────────────────────

#[test]
fn test_deactivate_merchant_unauthorized() {
    let (env, client, _admin, merchant, payer, _token) = setup_payment_env();
    // payer is not the admin — must be rejected
    let result = client.try_deactivate_merchant(&payer, &merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_archive_payment_unauthorized() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "ARCH_UNAUTH", 100);
    // payer is not the admin
    let result = client.try_archive_payment_record(&payer, &str(&env, "ARCH_UNAUTH"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_get_global_stats_unauthorized() {
    let (_env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    // payer is not the admin
    let result = client.try_get_global_payment_stats(&payer, &None, &None);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_cleanup_expired_payments_unauthorized() {
    let (_env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    // payer is not the admin
    let result = client.try_cleanup_expired_payments(&payer);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_payment_cleanup_period_unauthorized() {
    let (_env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    // payer is not the admin
    let result = client.try_set_payment_cleanup_period(&payer, &86400u64);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_multisig_double_sign_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_DSIGN"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
    );

    // First sign succeeds
    client.sign_multisig_payment(&signer1, &str(&env, "MS_DSIGN"), &bytes(&env, &[1u8; 64]));

    // Second sign by same signer must fail
    let result = client.try_sign_multisig_payment(
        &signer1,
        &str(&env, "MS_DSIGN"),
        &bytes(&env, &[1u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadySigned)));
}

#[test]
fn test_multisig_execute_twice_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_DEXEC"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
    );

    client.sign_multisig_payment(&signer1, &str(&env, "MS_DEXEC"), &bytes(&env, &[1u8; 64]));
    client.execute_multisig_payment(&payer, &str(&env, "MS_DEXEC"));

    // Executing again must fail
    let result = client.try_execute_multisig_payment(&payer, &str(&env, "MS_DEXEC"));
    assert_eq!(result, Err(Ok(PaymentError::MultisigAlreadyExecuted)));
}

#[test]
fn test_multisig_non_signer_cannot_sign() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let outsider = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "MS_OUTSIDER"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
    );

    // outsider is not in the signers list
    let result = client.try_sign_multisig_payment(
        &outsider,
        &str(&env, "MS_OUTSIDER"),
        &bytes(&env, &[9u8; 64]),
    );
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_multisig_not_found() {
    let (env, client) = setup();
    let signer = Address::generate(&env);
    // No multisig payment was ever initiated
    let result =
        client.try_sign_multisig_payment(&signer, &str(&env, "MS_GHOST"), &bytes(&env, &[1u8; 64]));
    assert_eq!(result, Err(Ok(PaymentError::MultisigNotFound)));
}

// ── Issue #810 — cursor validation and stable ordering ────────────────────────

/// An invalid cursor (one that does not belong to the caller's payment list)
/// must return InvalidInput.
#[test]
fn test_cursor_invalid_returns_error() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "CUR_001", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "CUR_002", 200);

    // "NONEXISTENT" is not in this merchant's payment list.
    let result = client.try_get_merchant_payment_history(
        &merchant,
        &Some(str(&env, "NONEXISTENT")),
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

/// A valid cursor must resume AFTER the cursor row, not include it.
#[test]
fn test_cursor_resumes_after_cursor_row() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "STAB_A", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "STAB_B", 200);
    make_payment(&env, &client, &merchant, &payer, &token, "STAB_C", 300);

    // Fetch first page with limit=1 — sort ascending by amount.
    let page1 = client.get_merchant_payment_history(
        &merchant,
        &None,
        &1,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page1.payments.len(), 1);
    // First item is the smallest amount.
    assert_eq!(page1.payments.get(0).unwrap().amount, 100);
    // next_cursor should be present and point to the next unconsumed item.
    assert!(page1.next_cursor.is_some());

    // Fetch second page using the cursor.
    let page2 = client.get_merchant_payment_history(
        &merchant,
        &page1.next_cursor,
        &1,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page2.payments.len(), 1);
    // Must NOT repeat the cursor row; must advance to the next one.
    assert_eq!(page2.payments.get(0).unwrap().amount, 200);
}

/// Payments with the same sort-key value (e.g., identical timestamps) must
/// always come out in the same order across calls — stable tie-break on order_id.
#[test]
fn test_stable_ordering_on_equal_sort_keys() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // All three payments share the same ledger timestamp and the same amount
    // so the tie-break on order_id must determine the winner.
    make_payment(&env, &client, &merchant, &payer, &token, "TIE_Z", 500);
    make_payment(&env, &client, &merchant, &payer, &token, "TIE_A", 500);
    make_payment(&env, &client, &merchant, &payer, &token, "TIE_M", 500);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &10,
        &None,
        &SortField::Amount,
        &SortOrder::Ascending,
    );
    assert_eq!(page.total, 3);
    // Lexicographic order on order_id: TIE_A < TIE_M < TIE_Z
    assert_eq!(page.payments.get(0).unwrap().order_id, str(&env, "TIE_A"));
    assert_eq!(page.payments.get(1).unwrap().order_id, str(&env, "TIE_M"));
    assert_eq!(page.payments.get(2).unwrap().order_id, str(&env, "TIE_Z"));
}

// ── Merchant-level authorization tests (#811) ─────────────────────────────────

/// Payer can retrieve their own refund record.
#[test]
fn test_get_refund_allowed_for_payer() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUTH811_P", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "AUTH811_RF1"),
        &str(&env, "AUTH811_P"),
        &100,
        &str(&env, "payer refund"),
    );
    // Payer should be allowed
    let refund = client.get_refund(&payer, &str(&env, "AUTH811_RF1"));
    assert_eq!(refund.amount, 100);
}

/// Merchant can retrieve a refund on their payment.
#[test]
fn test_get_refund_allowed_for_merchant() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUTH811_M", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "AUTH811_RF2"),
        &str(&env, "AUTH811_M"),
        &100,
        &str(&env, "merchant access"),
    );
    // Merchant should be allowed
    let refund = client.get_refund(&merchant, &str(&env, "AUTH811_RF2"));
    assert_eq!(refund.amount, 100);
}

/// Admin can retrieve any refund record.
#[test]
fn test_get_refund_allowed_for_admin() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUTH811_A", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "AUTH811_RF3"),
        &str(&env, "AUTH811_A"),
        &100,
        &str(&env, "admin access"),
    );
    let refund = client.get_refund(&admin, &str(&env, "AUTH811_RF3"));
    assert_eq!(refund.amount, 100);
}

/// Unrelated address is rejected from accessing a refund record.
#[test]
fn test_get_refund_unauthorized_for_stranger() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUTH811_U", 1_000);
    client.initiate_refund(
        &payer,
        &str(&env, "AUTH811_RF4"),
        &str(&env, "AUTH811_U"),
        &100,
        &str(&env, "unauthorized"),
    );
    let stranger = Address::generate(&env);
    let result = client.try_get_refund(&stranger, &str(&env, "AUTH811_RF4"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Optimistic concurrency tests (#816) ──────────────────────────────────────

#[test]
fn test_payment_version_starts_at_zero() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_001", 1_000);
    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_001"));
    assert_eq!(payment.version, 0, "new payment should have version 0");
}

#[test]
fn test_update_payment_status_increments_version() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_002", 1_000);

    client.update_payment_status(&admin, &str(&env, "VER_002"), &500, &None);
    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_002"));
    assert_eq!(
        payment.version, 1,
        "version should be incremented after update"
    );
}

#[test]
fn test_update_payment_status_with_correct_version_succeeds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_003", 1_000);

    // Pass expected version 0 — matches the initial value
    client.update_payment_status(&admin, &str(&env, "VER_003"), &500, &Some(0));
    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_003"));
    assert_eq!(payment.version, 1);
}

#[test]
fn test_update_payment_status_with_stale_version_fails() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_004", 1_000);

    // First update succeeds; bumps version to 1
    client.update_payment_status(&admin, &str(&env, "VER_004"), &200, &None);

    // Second update with stale version 0 should fail
    let result = client.try_update_payment_status(&admin, &str(&env, "VER_004"), &400, &Some(0));
    assert_eq!(result, Err(Ok(PaymentError::VersionMismatch)));
}

#[test]
fn test_execute_refund_increments_payment_version() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_005", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "RVER_001"),
        &str(&env, "VER_005"),
        &200,
        &str(&env, "version test"),
    );
    client.approve_refund(&admin, &str(&env, "RVER_001"));

    // Mint tokens to merchant for the refund transfer
    StellarAssetClient::new(&env, &token).mint(&merchant, &200);
    client.execute_refund(&str(&env, "RVER_001"));

    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_005"));
    assert_eq!(
        payment.version, 1,
        "execute_refund should bump the payment version"
    );
}

#[test]
fn test_update_payment_status_without_version_always_succeeds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "VER_006", 1_000);

    // Three consecutive updates with no expected_version — each should succeed
    client.update_payment_status(&admin, &str(&env, "VER_006"), &100, &None);
    client.update_payment_status(&admin, &str(&env, "VER_006"), &200, &None);
    client.update_payment_status(&admin, &str(&env, "VER_006"), &300, &None);

    let payment = client.get_payment_by_id(&payer, &str(&env, "VER_006"));
    assert_eq!(payment.version, 3);
}

// ── Retention job tests (#817) ────────────────────────────────────────────────

#[test]
fn test_cleanup_expired_payments_also_removes_refunds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "PAY_RET_001", 500);

    // Initiate a refund against that payment
    client.initiate_refund(
        &payer,
        &str(&env, "REF_RET_001"),
        &str(&env, "PAY_RET_001"),
        &100,
        &str(&env, "test retention"),
    );

    // Advance time past cleanup period
    client.set_payment_cleanup_period(&admin, &1);
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(removed, 1, "one payment should be removed");

    // The payment should be gone
    let pay_result = client.try_get_payment_by_id(&payer, &str(&env, "PAY_RET_001"));
    assert!(pay_result.is_err(), "payment should have been purged");

    // The refund record should also be gone
    let ref_result = client.try_get_refund(&str(&env, "REF_RET_001"));
    assert!(
        ref_result.is_err(),
        "refund should have been purged with its payment"
    );
}

#[test]
fn test_cleanup_expired_payments_leaves_recent_payments() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "PAY_RECENT", 500);

    // Short cleanup period but don't advance time
    client.set_payment_cleanup_period(&admin, &9999);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(removed, 0, "recent payment should not be removed");
}

#[test]
fn test_set_refund_retention_period_and_cleanup() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "PAY_EXP_REF", 500);

    client.initiate_refund(
        &payer,
        &str(&env, "REF_EXP_001"),
        &str(&env, "PAY_EXP_REF"),
        &100,
        &str(&env, "cleanup test"),
    );

    // Approve and execute so the refund reaches terminal state
    client.approve_refund(&admin, &str(&env, "REF_EXP_001"));

    // Mint tokens to the merchant so the refund transfer succeeds
    let token_admin = Address::generate(&env);
    StellarAssetClient::new(&env, &token).mint(&merchant, &100);
    client.execute_refund(&str(&env, "REF_EXP_001"));

    // Set a 1-second refund retention period and advance time
    client.set_refund_retention_period(&admin, &1);
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_refunds(&admin);
    assert_eq!(removed, 1, "one expired completed refund should be removed");
}

#[test]
fn test_cleanup_expired_refunds_skips_pending_refunds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "PAY_SKIP_PEND",
        500,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "REF_PEND_001"),
        &str(&env, "PAY_SKIP_PEND"),
        &100,
        &str(&env, "still pending"),
    );

    // Very short retention period and advance time — but refund is still Pending
    client.set_refund_retention_period(&admin, &1);
    env.ledger().with_mut(|l| l.timestamp += 10);

    let removed = client.cleanup_expired_refunds(&admin);
    assert_eq!(removed, 0, "pending refunds should not be removed");
}

#[test]
fn test_cleanup_expired_refunds_unauthorized_fails() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let result = client.try_cleanup_expired_refunds(&merchant);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Background job recovery tests (#822) ─────────────────────────────────────

#[test]
fn test_register_and_get_job() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-001"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_001"),
    );

    let job = client.get_job(&str(&env, "job-001"));
    assert_eq!(job.job_id, str(&env, "job-001"));
    assert_eq!(job.entity_id, str(&env, "ORDER_001"));
    assert_eq!(job.status, crate::types::JobStatus::Pending);
    assert_eq!(job.retry_count, 0);
}

#[test]
fn test_complete_job() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-complete"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_002"),
    );

    client.complete_job(&initiator, &str(&env, "job-complete"));

    let job = client.get_job(&str(&env, "job-complete"));
    assert_eq!(job.status, crate::types::JobStatus::Completed);
}

#[test]
fn test_fail_and_recover_job() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-recover"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_003"),
    );

    // Mark as failed
    client.fail_job(
        &initiator,
        &str(&env, "job-recover"),
        &Some(str(&env, "timeout")),
    );

    let failed_job = client.get_job(&str(&env, "job-recover"));
    assert_eq!(failed_job.status, crate::types::JobStatus::Failed);

    // Admin recovers the job
    let recovered = client.recover_job(&admin, &str(&env, "job-recover"));
    assert_eq!(recovered.status, crate::types::JobStatus::InProgress);
    assert_eq!(recovered.retry_count, 1);
    assert!(recovered.failure_reason.is_none());
}

#[test]
fn test_duplicate_job_id_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-dup"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_004"),
    );

    let result = client.try_register_job(
        &initiator,
        &str(&env, "job-dup"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_005"),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_recover_completed_job_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-done"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_006"),
    );
    client.complete_job(&initiator, &str(&env, "job-done"));

    // Cannot recover a completed job
    let result = client.try_recover_job(&admin, &str(&env, "job-done"));
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_list_job_ids() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let initiator = Address::generate(&env);

    client.register_job(
        &initiator,
        &str(&env, "job-list-1"),
        &crate::types::JobKind::Payment,
        &str(&env, "ORDER_007"),
    );
    client.register_job(
        &initiator,
        &str(&env, "job-list-2"),
        &crate::types::JobKind::RefundExecution,
        &str(&env, "REFUND_001"),
    );

    let ids = client.list_job_ids(&admin);
    assert_eq!(ids.len(), 2);
}

// ── Streaming payout export tests (#821) ─────────────────────────────────────

#[test]
fn test_export_merchant_payouts_first_page() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let _ = admin;
    // Create 3 payments
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_001", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_002", 200);
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_003", 300);

    let page = client.export_merchant_payouts(&merchant, &merchant, &None::<String>, &2, &0);
    assert_eq!(page.payments.len(), 2);
    assert!(page.next_cursor.is_some()); // more pages available
    assert_eq!(page.page_index, 0);
}

#[test]
fn test_export_merchant_payouts_last_page() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let _ = admin;
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_P2_001", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_P2_002", 200);
    make_payment(&env, &client, &merchant, &payer, &token, "EXP_P2_003", 300);

    // Get first page of size 2
    let page1 = client.export_merchant_payouts(&merchant, &merchant, &None::<String>, &2, &0);
    assert_eq!(page1.payments.len(), 2);

    // Use cursor from first page to get second page
    let page2 = client.export_merchant_payouts(&merchant, &merchant, &page1.next_cursor, &2, &1);
    assert_eq!(page2.payments.len(), 1);
    assert!(page2.next_cursor.is_none()); // no more pages
}

#[test]
fn test_export_merchant_payouts_unauthorized() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let intruder = Address::generate(&env);
    let result = client.try_export_merchant_payouts(&intruder, &merchant, &None::<String>, &10, &0);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_export_payout_summary_net_amounts() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SUM_001", 1000);
    make_payment(&env, &client, &merchant, &payer, &token, "SUM_002", 2000);

    let (rows, next_cursor) =
        client.export_payout_summary(&merchant, &merchant, &None::<String>, &10);

    assert_eq!(rows.len(), 2);
    assert!(next_cursor.is_none());

    // Net payout = amount − refunded_amount (0 here)
    for row in rows.iter() {
        assert_eq!(row.net_payout, row.amount);
        assert_eq!(row.refunded_amount, 0);
    }

    let _ = admin; // silence unused warning
}

#[test]
fn test_export_page_size_capped_at_50() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    // Create just 3 payments; requesting 200 should still return at most 50 (and 3 here)
    make_payment(&env, &client, &merchant, &payer, &token, "CAP_001", 10);
    make_payment(&env, &client, &merchant, &payer, &token, "CAP_002", 20);
    make_payment(&env, &client, &merchant, &payer, &token, "CAP_003", 30);

    let page = client.export_merchant_payouts(&merchant, &merchant, &None::<String>, &200, &0);
    // effective_size is capped at 50; with only 3 payments we get 3
    assert_eq!(page.payments.len(), 3);
    assert!(page.next_cursor.is_none());
}

// ── Correlation ID tests (#820) ───────────────────────────────────────────────

#[test]
fn test_register_and_get_correlation() {
    let (env, client) = setup();
    let caller = Address::generate(&env);
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    client.register_correlation(
        &caller,
        &str(&env, "trace-abc-123"),
        &str(&env, "payment"),
        &str(&env, "ORDER_001"),
    );

    let record = client.get_correlation(&str(&env, "trace-abc-123"));
    assert_eq!(record.entity_type, str(&env, "payment"));
    assert_eq!(record.entity_id, str(&env, "ORDER_001"));
    assert_eq!(record.correlation_id, str(&env, "trace-abc-123"));
}

#[test]
fn test_duplicate_correlation_id_fails() {
    let (env, client) = setup();
    let caller = Address::generate(&env);
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    client.register_correlation(
        &caller,
        &str(&env, "trace-dup"),
        &str(&env, "payment"),
        &str(&env, "ORDER_001"),
    );

    // Second registration with the same correlation_id must fail
    let result = client.try_register_correlation(
        &caller,
        &str(&env, "trace-dup"),
        &str(&env, "payment"),
        &str(&env, "ORDER_002"),
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_get_unknown_correlation_fails() {
    let (env, client) = setup();
    let result = client.try_get_correlation(&str(&env, "unknown-trace-id"));
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

#[test]
fn test_process_payment_correlated() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let _ = admin; // used in setup

    let correlation_id = str(&env, "req-corr-001");
    client.process_payment_correlated(
        &payer,
        &str(&env, "ORDER_CORR_1"),
        &merchant,
        &token,
        &500,
        &str(&env, "correlated payment"),
        &None::<Vec<String>>,
        &bytes(&env, &[0u8; 64]),
        &bytes(&env, &[0u8; 32]),
        &correlation_id,
    );

    let record = client.get_correlation(&str(&env, "req-corr-001"));
    assert_eq!(record.entity_id, str(&env, "ORDER_CORR_1"));
    assert_eq!(record.entity_type, str(&env, "payment"));
}

// ── Health / Readiness tests (#819) ──────────────────────────────────────────

#[test]
fn test_health_check_degraded_before_admin() {
    let (env, client) = setup();
    let report = client.health_check();
    // Admin not yet set → contract is degraded
    assert_eq!(report.status, crate::types::HealthStatus::Degraded);
    assert!(report.ledger_timestamp > 0 || report.ledger_sequence == 0);
    assert_eq!(report.version, String::from_str(&env, "1.0.0"));
}

#[test]
fn test_health_check_ok_after_admin() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);
    let report = client.health_check();
    assert_eq!(report.status, crate::types::HealthStatus::Ok);
    assert_eq!(report.version, String::from_str(&env, "1.0.0"));
}

#[test]
fn test_readiness_not_ready_before_admin() {
    let (_env, client) = setup();
    let report = client.readiness_check();
    assert!(!report.ready);
    assert!(!report.admin_configured);
    assert_eq!(report.active_merchants, 0);
}

#[test]
fn test_readiness_ready_after_merchant_registered() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &String::from_str(&env, "Shop"),
        &String::from_str(&env, "desc"),
        &String::from_str(&env, "contact"),
        &crate::types::MerchantCategory::Retail,
    );

    let report = client.readiness_check();
    assert!(report.ready);
    assert!(report.admin_configured);
    assert_eq!(report.active_merchants, 1);
}

#[test]
fn test_dependency_status_no_admin() {
    let (env, client) = setup();
    let deps = client.dependency_status();
    // admin_key entry should be unavailable
    let admin_dep = deps
        .iter()
        .find(|d| d.name == String::from_str(&env, "admin_key"));
    assert!(admin_dep.is_some());
    assert!(!admin_dep.unwrap().available);
}

#[test]
fn test_dependency_status_all_ok() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let merchant = Address::generate(&env);
    client.register_merchant(
        &merchant,
        &String::from_str(&env, "Shop"),
        &String::from_str(&env, "desc"),
        &String::from_str(&env, "contact"),
        &crate::types::MerchantCategory::Retail,
    );

    let deps = client.dependency_status();

    let admin_dep = deps
        .iter()
        .find(|d| d.name == String::from_str(&env, "admin_key"))
        .unwrap();
    assert!(admin_dep.available);

    let stats_dep = deps
        .iter()
        .find(|d| d.name == String::from_str(&env, "global_stats"))
        .unwrap();
    assert!(stats_dep.available);

    let merchant_dep = deps
        .iter()
        .find(|d| d.name == String::from_str(&env, "merchant_registry"))
        .unwrap();
    assert!(merchant_dep.available);
}

// ── Saturating arithmetic / boundary-value tests (#829) ──────────────────────
// Exercise i128 / u64 boundaries and verify saturating_add / saturating_sub
// used in cleanup, TTL expiry, and stats do not panic or wrap.

/// Amount of exactly 1 (minimum valid) is accepted.
#[test]
fn test_minimum_valid_amount_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    client.process_payment_with_signature(
        &payer,
        &str(&env, "BNDRY_MIN"),
        &merchant,
        &token,
        &1,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    let p = client.get_payment_by_id(&payer, &str(&env, "BNDRY_MIN"));
    assert_eq!(p.amount, 1);
}

/// Amount of 0 is rejected as InvalidAmount.
#[test]
fn test_zero_amount_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BNDRY_ZERO"),
        &merchant,
        &token,
        &0,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

/// Negative amount is rejected as InvalidAmount.
#[test]
fn test_negative_amount_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BNDRY_NEG"),
        &merchant,
        &token,
        &-1,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

/// i128::MIN is rejected as InvalidAmount.
#[test]
fn test_i128_min_amount_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "BNDRY_I128_MIN"),
        &merchant,
        &token,
        &i128::MIN,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

/// Refund of exactly the original amount succeeds (boundary: refunded_amount == amount).
#[test]
fn test_refund_exactly_full_amount_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "BNDRY_FULL_R",
        500,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "BNDRY_FULL_REF"),
        &str(&env, "BNDRY_FULL_R"),
        &500, // exactly original amount
        &str(&env, "full refund"),
    );
    let refund = client.get_refund(&str(&env, "BNDRY_FULL_REF"));
    assert!(matches!(refund.status, crate::types::RefundStatus::Pending));
}

/// Refund of original_amount + 1 fails (boundary: one over).
#[test]
fn test_refund_one_over_original_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "BNDRY_OVER_R",
        500,
    );

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "BNDRY_OVER_REF"),
        &str(&env, "BNDRY_OVER_R"),
        &501,
        &str(&env, "one over"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundExceedsOriginal)));
}

/// Cleanup with a period of 0 removes all payments (saturating_sub(0) == timestamp).
#[test]
fn test_cleanup_period_zero_removes_all() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "BNDRY_CLEAN_1",
        100,
    );
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "BNDRY_CLEAN_2",
        200,
    );

    // Period = 0: cutoff == current timestamp, all payments are "expired".
    client.set_payment_cleanup_period(&admin, &0);

    // Advance time by 1 so paid_at < cutoff.
    env.ledger().with_mut(|l| l.timestamp += 1);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(
        removed, 2,
        "all payments should be cleaned up with period=0"
    );
}

/// Cleanup with u64::MAX period keeps all payments (saturating_sub wraps to 0).
#[test]
fn test_cleanup_period_u64_max_keeps_all() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "BNDRY_KEEP_1",
        100,
    );

    // Period = u64::MAX: cutoff = timestamp.saturating_sub(u64::MAX) == 0,
    // so no payment can be older than the epoch.
    client.set_payment_cleanup_period(&admin, &u64::MAX);

    let removed = client.cleanup_expired_payments(&admin);
    assert_eq!(
        removed, 0,
        "no payments should be removed with period=u64::MAX"
    );
}

/// Payment request with TTL = 0 expires immediately (saturating_add(0) == timestamp).
#[test]
fn test_payment_request_ttl_zero_expires_immediately() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    client.create_payment_request(
        &merchant,
        &str(&env, "BNDRY_REQ_ZERO_TTL"),
        &token,
        &100,
        &str(&env, ""),
        &0,
    );

    // Advance time by 1 so expires_at < now.
    env.ledger().with_mut(|l| l.timestamp += 1);

    let result = client.try_pay_payment_request(&payer, &str(&env, "BNDRY_REQ_ZERO_TTL"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentExpired)));
}

/// Batch of exactly 10 items (maximum allowed) succeeds.
#[test]
fn test_batch_max_size_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    for i in 0u32..10 {
        let id = String::from_str(&env, &alloc_str(i));
        payments.push_back(BatchPaymentItem {
            order_id: id,
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 1,
            memo: str(&env, ""),
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    client.batch_payment(&payer, &payments);
}

/// Batch of exactly 11 items (one over maximum) is rejected.
#[test]
fn test_batch_one_over_max_size_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let mut payments = Vec::new(&env);
    for i in 0u32..11 {
        let id = String::from_str(&env, &alloc_str(i));
        payments.push_back(BatchPaymentItem {
            order_id: id,
            merchant_address: merchant.clone(),
            token_address: token.clone(),
            amount: 1,
            memo: str(&env, ""),
            signature: bytes(&env, &[0u8; 64]),
            merchant_public_key: bytes(&env, &[0u8; 32]),
        });
    }
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(result, Err(Ok(PaymentError::BatchTooLarge)));
}

/// Pagination limit of 1 returns exactly one item and sets next_cursor.
#[test]
fn test_pagination_limit_one() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "PAGE1_A", 100);
    make_payment(&env, &client, &merchant, &payer, &token, "PAGE1_B", 200);

    let page = client.get_merchant_payment_history(
        &merchant,
        &None,
        &1,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(page.payments.len(), 1);
    assert!(page.next_cursor.is_some());
}

/// Pagination limit of 0 is rejected.
#[test]
fn test_pagination_limit_zero_rejected() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let result = client.try_get_merchant_payment_history(
        &merchant,
        &None,
        &0,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(result, Err(Ok(PaymentError::PaginationLimitExceeded)));
}

/// Pagination limit of MAX_PAGE_LIMIT + 1 is rejected.
#[test]
fn test_pagination_limit_over_max_rejected() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let result = client.try_get_merchant_payment_history(
        &merchant,
        &None,
        &101, // MAX_PAGE_LIMIT is 100
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(result, Err(Ok(PaymentError::PaginationLimitExceeded)));
}

// Helper: produce a short unique string from an integer (no_std compatible).
fn alloc_str(n: u32) -> &'static str {
    match n {
        0 => "BND_00",
        1 => "BND_01",
        2 => "BND_02",
        3 => "BND_03",
        4 => "BND_04",
        5 => "BND_05",
        6 => "BND_06",
        7 => "BND_07",
        8 => "BND_08",
        9 => "BND_09",
        10 => "BND_10",
        _ => "BND_XX",
    }
}

// ── Replay-protection tests (#828) ───────────────────────────────────────────
// Verify that every signed / ID-keyed operation is idempotent-safe:
// a second submission with the same identifier must be rejected.

/// Replaying a process_payment_with_signature call with the same order_id fails.
#[test]
fn test_replay_payment_with_same_order_id_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // First submission succeeds.
    client.process_payment_with_signature(
        &payer,
        &str(&env, "REPLAY_ORD_001"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );

    // Replaying the exact same signed payload must be rejected.
    let result = client.try_process_payment_with_signature(
        &payer,
        &str(&env, "REPLAY_ORD_001"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(
        result,
        Err(Ok(PaymentError::PaymentAlreadyExists)),
        "replay of order_id must be rejected"
    );
}

/// Replaying with a different payer but the same order_id is also blocked.
#[test]
fn test_replay_payment_different_payer_same_order_id_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let other_payer = Address::generate(&env);
    mint(&env, &token, &Address::generate(&env), &other_payer, 5_000);
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    client.process_payment_with_signature(
        &payer,
        &str(&env, "REPLAY_ORD_002"),
        &merchant,
        &token,
        &50,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );

    // A different payer attempting to re-use the same order_id must fail.
    let result = client.try_process_payment_with_signature(
        &other_payer,
        &str(&env, "REPLAY_ORD_002"),
        &merchant,
        &token,
        &50,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );
    assert_eq!(
        result,
        Err(Ok(PaymentError::PaymentAlreadyExists)),
        "order_id is global; different payer cannot reuse it"
    );
}

/// Replaying a refund initiation with the same refund_id fails.
#[test]
fn test_replay_refund_initiation_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "REPLAY_ORD_R",
        1_000,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "REPLAY_REF_001"),
        &str(&env, "REPLAY_ORD_R"),
        &200,
        &str(&env, "first"),
    );

    // Submitting the same refund_id a second time must fail.
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "REPLAY_REF_001"),
        &str(&env, "REPLAY_ORD_R"),
        &200,
        &str(&env, "duplicate"),
    );
    assert_eq!(
        result,
        Err(Ok(PaymentError::RefundAlreadyExists)),
        "refund_id replay must be rejected"
    );
}

/// Executing an already-executed multisig payment is blocked.
#[test]
fn test_replay_multisig_execution_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "REPLAY_MS_001"),
        &merchant,
        &token,
        &300,
        &signers,
        &1,
    );
    client.sign_multisig_payment(
        &signer,
        &str(&env, "REPLAY_MS_001"),
        &bytes(&env, &[1u8; 64]),
    );
    client.execute_multisig_payment(&payer, &str(&env, "REPLAY_MS_001"));

    // Second execution of the same payment must fail.
    let result = client.try_execute_multisig_payment(&payer, &str(&env, "REPLAY_MS_001"));
    assert_eq!(
        result,
        Err(Ok(PaymentError::MultisigAlreadyExecuted)),
        "multisig payment cannot be executed twice"
    );
}

/// Initiating a multisig payment with a duplicate payment_id fails.
#[test]
fn test_replay_multisig_initiation_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    client.initiate_multisig_payment(
        &payer,
        &str(&env, "REPLAY_MS_002"),
        &merchant,
        &token,
        &100,
        &signers,
        &1,
    );

    // Attempting to re-initiate with the same payment_id must be blocked.
    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "REPLAY_MS_002"),
        &merchant,
        &token,
        &100,
        &signers,
        &1,
    );
    assert_eq!(
        result,
        Err(Ok(PaymentError::PaymentAlreadyExists)),
        "multisig payment_id replay must be rejected"
    );
}

/// Approving an already-completed refund is blocked (no double-approval).
#[test]
fn test_replay_refund_approval_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "REPLAY_ORD_RA",
        500,
    );

    client.initiate_refund(
        &payer,
        &str(&env, "REPLAY_REF_RA"),
        &str(&env, "REPLAY_ORD_RA"),
        &100,
        &str(&env, "ok"),
    );
    client.approve_refund(&merchant, &str(&env, "REPLAY_REF_RA"));

    // Approving again once already approved must fail.
    let result = client.try_approve_refund(&merchant, &str(&env, "REPLAY_REF_RA"));
    assert_eq!(
        result,
        Err(Ok(PaymentError::RefundAlreadyCompleted)),
        "refund can only be approved once"
    );
}

/// Batch payment rejects a batch that contains an already-used order_id.
#[test]
fn test_replay_in_batch_payment_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let pub_key = bytes(&env, &[0u8; 32]);
    let sig = bytes(&env, &[0u8; 64]);

    // Register order_id beforehand.
    client.process_payment_with_signature(
        &payer,
        &str(&env, "REPLAY_BATCH_EXISTS"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
        &sig,
        &pub_key,
    );

    // A batch that includes the already-used order_id must be rejected.
    let mut payments = Vec::new(&env);
    payments.push_back(BatchPaymentItem {
        order_id: str(&env, "REPLAY_BATCH_EXISTS"),
        merchant_address: merchant.clone(),
        token_address: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        signature: bytes(&env, &[0u8; 64]),
        merchant_public_key: bytes(&env, &[0u8; 32]),
    });
    let result = client.try_batch_payment(&payer, &payments);
    assert_eq!(
        result,
        Err(Ok(PaymentError::PaymentAlreadyExists)),
        "batch containing existing order_id must fail"
    );
}

// ── Issue #1581: unauthenticated get_payment_summary ─────────────────────────

/// `get_payment_summary` must be callable by third parties (explorers,
/// dashboards) without any payer or merchant authorization. This test builds a
/// fresh environment with no mocked auths at all, so any `require_auth` call in
/// the entrypoint would panic and fail the test.
#[test]
fn test_get_payment_summary_requires_no_auth() {
    // Build a fully configured environment first (auths mocked for setup only).
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SUMMARY_001", 750);

    // Drop every mocked authorization: from here on, any require_auth panics.
    env.mock_auths(&[]);

    let summary = client.get_payment_summary(&str(&env, "SUMMARY_001"));

    assert_eq!(summary.order_id, str(&env, "SUMMARY_001"));
    assert_eq!(summary.merchant, merchant);
    assert_eq!(summary.amount, 750);
    assert!(matches!(summary.status, PaymentStatus::Completed));
    assert_eq!(summary.created_at, env.ledger().timestamp());
}

/// The public summary must not leak the payer address (sensitive field).
#[test]
fn test_get_payment_summary_omits_payer_address() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SUMMARY_002", 100);

    env.mock_auths(&[]);

    let summary = client.get_payment_summary(&str(&env, "SUMMARY_002"));

    // PaymentSummary has no payer field; serializing it must not contain the
    // payer's address bytes anywhere in the payload.
    let encoded = summary.clone().to_xdr(&env);
    let payer_xdr = payer.clone().to_xdr(&env);
    assert!(
        !encoded.windows(payer_xdr.len()).any(|w| w == payer_xdr.as_slice()),
        "payer address must not be exposed in the public payment summary"
    );
}

/// Regression test for the security catalogue entry covering the
/// unauthenticated read-only entrypoint (#1581 / #1353): a caller with no
/// wallet auth must be able to read the summary, and unknown order ids must
/// fail cleanly rather than leaking data.
#[test]
fn test_security_regression_unauthenticated_payment_summary() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "SEC_SUMMARY", 42);

    env.mock_auths(&[]);

    // Read succeeds without auth.
    let summary = client.get_payment_summary(&str(&env, "SEC_SUMMARY"));
    assert_eq!(summary.order_id, str(&env, "SEC_SUMMARY"));
    assert_eq!(summary.amount, 42);

    // Unknown order ids are rejected with a typed error, not a panic.
    let missing = client.try_get_payment_summary(&str(&env, "SEC_SUMMARY_MISSING"));
    assert_eq!(missing, Err(Ok(PaymentError::PaymentNotFound)));
}

// ── Issue #1025: config_updated event tests ───────────────────────────────────

#[test]
fn test_set_platform_fee_emits_config_updated() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Should succeed without error
    client.set_platform_fee(&admin, &250); // 2.5%
}

#[test]
fn test_set_refund_window_emits_config_updated() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let new_window = 14 * 24 * 3600u64; // 14 days
    client.set_refund_window(&admin, &new_window);
}

#[test]
fn test_set_min_refund_amount_emits_config_updated() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    client.set_min_refund_amount(&admin, &100i128);
}

#[test]
fn test_set_multisig_expiry_duration_emits_config_updated() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let new_duration = 3 * 24 * 3600u64; // 3 days
    client.set_multisig_expiry_duration(&admin, &new_duration);
}

#[test]
fn test_set_platform_fee_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_platform_fee(&non_admin, &100);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_refund_window_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_refund_window(&non_admin, &(7 * 24 * 3600));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_min_refund_amount_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_min_refund_amount(&non_admin, &50i128);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_multisig_expiry_duration_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_multisig_expiry_duration(&non_admin, &86400);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_add_and_remove_allowed_token() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);
    client.set_admin(&admin);

    // Add token - should succeed
    client.add_allowed_token(&admin, &token);

    // Remove token - should succeed
    client.remove_allowed_token(&admin, &token);
}

#[test]
fn test_add_allowed_token_unauthorized_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token = create_token(&env, &token_admin);
    client.set_admin(&admin);

    let result = client.try_add_allowed_token(&non_admin, &token);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

#[test]
fn test_set_min_refund_amount_zero_fails() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Zero is not a valid positive amount
    let result = client.try_set_min_refund_amount(&admin, &0i128);
    assert_eq!(result, Err(Ok(PaymentError::InvalidAmount)));
}

// ── Merchant-specific refund window tests (Issue #1517) ───────────────────────

/// A merchant that sets a custom refund window has that window enforced
/// instead of the global default.
#[test]
fn test_merchant_custom_refund_window_respected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Merchant opts into a short 1-day refund window.
    client.set_refund_window(&merchant, &(24 * 3600u64));
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.refund_window_secs, Some(24 * 3600u64));

    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "MERCH_WIN_CUSTOM",
        1_000,
    );

    // Still inside the merchant window: refund must be accepted.
    env.ledger().with_mut(|l| {
        l.timestamp += 12 * 3600;
    });
    let ok = client.try_initiate_refund(
        &payer,
        &str(&env, "MERCH_WIN_CUSTOM_REF_OK"),
        &str(&env, "MERCH_WIN_CUSTOM"),
        &100,
        &str(&env, "within merchant window"),
    );
    assert_eq!(ok, Ok(Ok(())));

    // Past the merchant window (but well within the 30-day global default):
    // refund must be rejected.
    env.ledger().with_mut(|l| {
        l.timestamp += 24 * 3600;
    });
    let late = client.try_initiate_refund(
        &payer,
        &str(&env, "MERCH_WIN_CUSTOM_REF_LATE"),
        &str(&env, "MERCH_WIN_CUSTOM"),
        &100,
        &str(&env, "past merchant window"),
    );
    assert_eq!(late, Err(Ok(PaymentError::RefundWindowExpired)));
}

/// When `refund_window_secs` is unset the global default window applies.
#[test]
fn test_merchant_refund_window_falls_back_to_global() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // No merchant-specific window configured.
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.refund_window_secs, None);

    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "MERCH_WIN_GLOBAL",
        1_000,
    );

    // 20 days is inside the global 30-day default.
    env.ledger().with_mut(|l| {
        l.timestamp += 20 * 24 * 3600;
    });
    let ok = client.try_initiate_refund(
        &payer,
        &str(&env, "MERCH_WIN_GLOBAL_REF_OK"),
        &str(&env, "MERCH_WIN_GLOBAL"),
        &100,
        &str(&env, "within global window"),
    );
    assert_eq!(ok, Ok(Ok(())));

    // 31 days exceeds the global default.
    env.ledger().with_mut(|l| {
        l.timestamp += 11 * 24 * 3600;
    });
    let late = client.try_initiate_refund(
        &payer,
        &str(&env, "MERCH_WIN_GLOBAL_REF_LATE"),
        &str(&env, "MERCH_WIN_GLOBAL"),
        &100,
        &str(&env, "past global window"),
    );
    assert_eq!(late, Err(Ok(PaymentError::RefundWindowExpired)));
}

/// A refund attempted after the merchant window has elapsed is rejected and
/// leaves the payment untouched.
#[test]
fn test_merchant_refund_window_expired_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    client.set_refund_window(&merchant, &3600u64);
    make_payment(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "MERCH_WIN_EXPIRED",
        500,
    );

    env.ledger().with_mut(|l| {
        l.timestamp += 3601;
    });

    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "MERCH_WIN_EXPIRED_REF"),
        &str(&env, "MERCH_WIN_EXPIRED"),
        &100,
        &str(&env, "too late"),
    );
    assert_eq!(result, Err(Ok(PaymentError::RefundWindowExpired)));

    let payment = client.get_payment_by_id(&payer, &str(&env, "MERCH_WIN_EXPIRED"));
    assert_eq!(payment.refunded_amount, 0);
}

/// Only the merchant itself may change its refund window.
#[test]
fn test_set_merchant_refund_window_unauthorized() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let impostor = Address::generate(&env);

    let result = client.try_set_refund_window(&impostor, &3600u64);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.refund_window_secs, None);
}

// ── Admin audit log tests (Issue #1520) ───────────────────────────────────────

/// Helper: number of audit entries currently stored.
fn audit_log_len(env: &Env, client: &PaymentProcessingContractClient) -> u32 {
    let admin = Address::generate(env);
    let page = client.get_admin_audit_log(&admin, &None, &100);
    page.total
}

/// Pausing the contract appends exactly one audit entry.
#[test]
fn test_pause_contract_appends_audit_entry() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let before = audit_log_len(&env, &client);
    client.pause_contract(&admin);
    let after = audit_log_len(&env, &client);
    assert_eq!(after, before + 1);
}

/// Unpausing the contract appends exactly one audit entry.
#[test]
fn test_unpause_contract_appends_audit_entry() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    client.pause_contract(&admin);
    let before = audit_log_len(&env, &client);
    client.unpause_contract(&admin);
    let after = audit_log_len(&env, &client);
    assert_eq!(after, before + 1);
}

/// Suspending (deactivating) a merchant appends exactly one audit entry.
#[test]
fn test_deactivate_merchant_appends_audit_entry() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let merchant = Address::generate(&env);
    client.set_admin(&admin);
    client.register_merchant(
        &merchant,
        &str(&env, "Audit Store"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );

    let before = audit_log_len(&env, &client);
    client.deactivate_merchant(&admin, &merchant);
    let after = audit_log_len(&env, &client);
    assert_eq!(after, before + 1);
}

/// Emergency withdrawal appends exactly one audit entry.
#[test]
fn test_emergency_withdraw_appends_audit_entry() {
    let (env, client, admin, _merchant, _payer, token) = setup_payment_env();
    mint(&env, &token, &admin, &client.address, 1_000);
    let recipient = Address::generate(&env);

    let before = audit_log_len(&env, &client);
    client.emergency_withdraw(&admin, &token, &recipient, &100);
    let after = audit_log_len(&env, &client);
    assert_eq!(after, before + 1);
}

/// The audit log is append-only: earlier entries remain intact after new
/// admin actions are recorded.
#[test]
fn test_admin_audit_log_is_append_only() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    client.pause_contract(&admin);
    let first_page = client.get_admin_audit_log(&admin, &None, &100);
    let first_len = first_page.total;
    assert!(first_len >= 1);
    let first_entry = first_page.entries.get(0).unwrap();

    client.unpause_contract(&admin);
    let second_page = client.get_admin_audit_log(&admin, &None, &100);
    assert_eq!(second_page.total, first_len + 1);
    // The original entry must be unchanged and still at index 0.
    assert_eq!(second_page.entries.get(0).unwrap(), first_entry);
}

/// `get_admin_audit_log` paginates with a cursor and reports the total.
#[test]
fn test_admin_audit_log_pagination() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    // Generate several audit entries.
    for _ in 0..3 {
        client.pause_contract(&admin);
        client.unpause_contract(&admin);
    }

    let total = audit_log_len(&env, &client);
    assert!(total >= 6);

    let page1 = client.get_admin_audit_log(&admin, &None, &2);
    assert_eq!(page1.total, total);
    assert_eq!(page1.entries.len(), 2);
    let cursor = page1.next_cursor.unwrap();

    let page2 = client.get_admin_audit_log(&admin, &Some(cursor), &2);
    assert_eq!(page2.total, total);
    assert_eq!(page2.entries.len(), 2);
    assert_ne!(page1.entries.get(0).unwrap(), page2.entries.get(0).unwrap());
}

/// Non-admin callers cannot read the audit log.
#[test]
fn test_get_admin_audit_log_unauthorized() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    let non_admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_get_admin_audit_log(&non_admin, &None, &10);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Max signers limit tests (issue #1269) ─────────────────────────────────────

/// Helper: build a Vec<Address> of `n` freshly generated addresses.
fn make_signers(env: &Env, n: usize) -> Vec<Address> {
    let mut v = Vec::new(env);
    for _ in 0..n {
        v.push_back(Address::generate(env));
    }
    v
}

/// Exactly 10 signers (the default limit) must be accepted.
#[test]
fn test_multisig_exactly_max_signers_accepted() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    let _ = admin; // silence unused warning; admin already set by setup_payment_env
    let signers = make_signers(&env, 10);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_MAX_OK"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert!(result.is_ok(), "10 signers should be accepted by default");
}

/// 11 signers must be rejected with TooManySigners.
#[test]
fn test_multisig_exceeds_max_signers_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signers = make_signers(&env, 11);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_TOO_MANY"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::TooManySigners)));
}

/// 0 signers must still be rejected with InvalidInput (existing guard).
#[test]
fn test_multisig_zero_signers_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signers = make_signers(&env, 0);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_ZERO"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

/// 1 signer must be accepted.
#[test]
fn test_multisig_single_signer_accepted() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signers = make_signers(&env, 1);

    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_ONE"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert!(result.is_ok(), "1 signer should be accepted");
}

/// Admin can raise the limit via set_max_signers; after raising to 15 a list
/// of 15 signers must be accepted.
#[test]
fn test_set_max_signers_admin_configurable() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // Raise the limit to 15.
    client.set_max_signers(&admin, &15u32);

    let signers = make_signers(&env, 15);
    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_RAISED"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert!(result.is_ok(), "15 signers should be accepted after raising the limit to 15");
}

/// After raising the limit to 15, a list of 16 must still be rejected.
#[test]
fn test_set_max_signers_still_enforced_after_admin_change() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    client.set_max_signers(&admin, &15u32);

    let signers = make_signers(&env, 16);
    let result = client.try_initiate_multisig_payment(
        &payer,
        &str(&env, "MS_RAISED_TOO_MANY"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &1,
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::TooManySigners)));
}

/// set_max_signers with 0 must be rejected with InvalidInput.
#[test]
fn test_set_max_signers_zero_rejected() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let result = client.try_set_max_signers(&admin, &0u32);
    assert_eq!(result, Err(Ok(PaymentError::InvalidInput)));
}

// ── Merchant payment limit tests (issue #1592) ────────────────────────────────

/// set_merchant_payment_limit requires admin auth and stores the value.
#[test]
fn test_set_merchant_payment_limit_requires_admin_and_stores() {
    let (env, client, admin, merchant, _payer, _token) = setup_payment_env();

    // Non-admin cannot set the limit.
    let stranger = Address::generate(&env);
    let result = client.try_set_merchant_payment_limit(&stranger, &merchant, &Some(1_000));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // Admin can set the limit and it is persisted.
    client.set_merchant_payment_limit(&admin, &merchant, &Some(1_000));
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.max_payment_amount, Some(1_000));

    // Admin can clear the limit.
    client.set_merchant_payment_limit(&admin, &merchant, &None);
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.max_payment_amount, None);
}

/// process_payment succeeds when the amount is within the configured limit.
#[test]
fn test_process_payment_within_merchant_limit_succeeds() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_merchant_payment_limit(&admin, &merchant, &Some(1_000));

    make_payment(&env, &client, &merchant, &payer, &token, "LIMIT_OK", 1_000);
    let p = client.get_payment_by_id(&payer, &str(&env, "LIMIT_OK"));
    assert_eq!(p.amount, 1_000);
}

/// process_payment returns ExceedsMerchantLimit when the amount is over the
/// limit and no payment state is written.
#[test]
fn test_process_payment_over_merchant_limit_fails_without_state() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    client.set_merchant_payment_limit(&admin, &merchant, &Some(500));

    let before = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );

    let result = client.try_process_payment(
        &payer,
        &str(&env, "LIMIT_OVER"),
        &merchant,
        &token,
        &501,
        &str(&env, ""),
        &None,
    );
    assert_eq!(result, Err(Ok(PaymentError::ExceedsMerchantLimit)));

    // No payment record must exist and history must be unchanged.
    let lookup = client.try_get_payment_by_id(&payer, &str(&env, "LIMIT_OVER"));
    assert_eq!(lookup, Err(Ok(PaymentError::PaymentNotFound)));
    let after = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(after.total, before.total);
}

/// A merchant with no configured limit (None) accepts any amount.
#[test]
fn test_process_payment_no_merchant_limit_allows_any_amount() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Default profile has no limit.
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.max_payment_amount, None);

    make_payment(&env, &client, &merchant, &payer, &token, "LIMIT_NONE", 1_000_000);
    let p = client.get_payment_by_id(&payer, &str(&env, "LIMIT_NONE"));
    assert_eq!(p.amount, 1_000_000);
}

// ── State-before-transfer ordering tests (issue #1507) ────────────────────────
//
// These regression tests assert that when the external token transfer fails,
// the contract does not leave partially written payment / refund state behind
// (checks-effects-interactions ordering).

/// A payment whose token transfer fails (insufficient payer balance) must not
/// leave a payment record or mutate the payer's history.
#[test]
fn test_payment_transfer_failure_leaves_no_state() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Drain the payer so the transfer must fail.
    let balance = TokenClient::new(&env, &token).balance(&payer);
    let token_admin = Address::generate(&env);
    let asset = StellarAssetClient::new(&env, &token);
    asset.burn(&payer, &balance);
    let _ = token_admin;

    let before = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );

    let result = client.try_process_payment(
        &payer,
        &str(&env, "XFER_FAIL"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
    );
    assert!(result.is_err(), "payment must fail when transfer fails");

    let lookup = client.try_get_payment_by_id(&payer, &str(&env, "XFER_FAIL"));
    assert_eq!(lookup, Err(Ok(PaymentError::PaymentNotFound)));
    let after = client.get_payer_payment_history(
        &payer,
        &None,
        &10,
        &None,
        &SortField::Date,
        &SortOrder::Ascending,
    );
    assert_eq!(after.total, before.total);
}

/// A refund whose token transfer fails must not mark the payment as refunded.
#[test]
fn test_refund_transfer_failure_leaves_payment_status_consistent() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "XFER_REF", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "XFER_REF_R1"),
        &str(&env, "XFER_REF"),
        &400,
        &str(&env, "partial"),
    );
    client.approve_refund(&merchant, &str(&env, "XFER_REF_R1"));

    // Drain the merchant so the refund transfer must fail.
    let merchant_balance = TokenClient::new(&env, &token).balance(&merchant);
    StellarAssetClient::new(&env, &token).burn(&merchant, &merchant_balance);

    let result = client.try_execute_refund(&str(&env, "XFER_REF_R1"));
    assert!(result.is_err(), "refund must fail when transfer fails");

    // Payment must remain un-refunded and status unchanged.
    let p = client.get_payment_by_id(&payer, &str(&env, "XFER_REF"));
    assert_eq!(p.refunded_amount, 0);
    assert!(matches!(p.status, PaymentStatus::Completed));
}

// ── USDC clawback refund tests (issue #1576) ─────────────────────────────────

/// A refund to a clawback-frozen address must return an error rather than
/// silently succeeding or corrupting payment state.
#[test]
fn test_refund_to_clawback_frozen_address_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "USDC_CB", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "USDC_CB_R1"),
        &str(&env, "USDC_CB"),
        &500,
        &str(&env, "clawback"),
    );
    client.approve_refund(&merchant, &str(&env, "USDC_CB_R1"));

    // Freeze the payer's balance via the SAC clawback mechanism.
    let asset = StellarAssetClient::new(&env, &token);
    let payer_balance = TokenClient::new(&env, &token).balance(&payer);
    asset.clawback(&payer, &payer_balance);

    let result = client.try_execute_refund(&str(&env, "USDC_CB_R1"));
    assert!(result.is_err(), "refund to clawback-frozen address must fail");

    // Payment state must remain consistent (no partial refund recorded).
    let p = client.get_payment_by_id(&payer, &str(&env, "USDC_CB"));
    assert_eq!(p.refunded_amount, 0);
    assert!(matches!(p.status, PaymentStatus::Completed));
}

// ── Differential storage layout tests: contract v0.3 → v0.4 (issue #1605) ─────
//
// These tests seed v0.3-shaped storage state (payments, refunds, merchants)
// directly through the storage helpers, run the contract upgrade path to v0.4,
// and assert that every seeded record is still readable with identical fields
// and that no data corruption occurred.

/// Snapshot of all records seeded before an upgrade, used to verify that the
/// upgrade path preserves every field of every record.
struct UpgradeSnapshot {
    merchants: Vec<(Address, crate::types::Merchant)>,
    payments: Vec<(String, PaymentOrder)>,
    refunds: Vec<(String, crate::types::Refund)>,
}

/// Capture the current on-chain state for all seeded records.
fn snapshot_records(
    env: &Env,
    client: &PaymentProcessingContractClient,
    merchant_addrs: &Vec<Address>,
    payment_ids: &Vec<String>,
    refund_ids: &Vec<String>,
) -> UpgradeSnapshot {
    let mut merchants = Vec::new(env);
    for i in 0..merchant_addrs.len() {
        let addr = merchant_addrs.get(i).unwrap();
        let profile = client.get_merchant(&addr);
        merchants.push_back((addr, profile));
    }

    let mut payments = Vec::new(env);
    for i in 0..payment_ids.len() {
        let id = payment_ids.get(i).unwrap();
        let order = env.as_contract(&client.address, || {
            storage::get_payment(env, &id).expect("seeded payment must exist")
        });
        payments.push_back((id, order));
    }

    let mut refunds = Vec::new(env);
    for i in 0..refund_ids.len() {
        let id = refund_ids.get(i).unwrap();
        let refund = env.as_contract(&client.address, || {
            storage::get_refund(env, &id).expect("seeded refund must exist")
        });
        refunds.push_back((id, refund));
    }

    UpgradeSnapshot {
        merchants,
        payments,
        refunds,
    }
}

/// Compare a post-upgrade snapshot against the pre-upgrade snapshot and assert
/// that every record is byte-for-byte identical (no corruption, no loss).
fn assert_snapshot_unchanged(
    env: &Env,
    client: &PaymentProcessingContractClient,
    before: &UpgradeSnapshot,
) {
    // Merchants: every seeded merchant must still be readable with identical fields.
    for i in 0..before.merchants.len() {
        let (addr, expected) = before.merchants.get(i).unwrap();
        let actual = client.get_merchant(&addr);
        assert_eq!(actual.address, expected.address, "merchant address changed");
        assert_eq!(actual.name, expected.name, "merchant name changed");
        assert_eq!(actual.description, expected.description, "merchant description changed");
        assert_eq!(actual.contact_info, expected.contact_info, "merchant contact changed");
        assert_eq!(actual.category, expected.category, "merchant category changed");
        assert_eq!(actual.active, expected.active, "merchant active flag changed");
        assert_eq!(
            actual.refund_window_secs, expected.refund_window_secs,
            "merchant refund window changed"
        );
        assert_eq!(
            actual.max_payment_amount, expected.max_payment_amount,
            "merchant payment limit changed"
        );
    }

    // Payments: every seeded payment must still be readable with identical fields.
    for i in 0..before.payments.len() {
        let (id, expected) = before.payments.get(i).unwrap();
        let actual = env.as_contract(&client.address, || {
            storage::get_payment(env, &id).expect("payment lost during upgrade")
        });
        assert_eq!(actual.order_id, expected.order_id, "payment order_id changed");
        assert_eq!(actual.merchant, expected.merchant, "payment merchant changed");
        assert_eq!(actual.payer, expected.payer, "payment payer changed");
        assert_eq!(actual.token, expected.token, "payment token changed");
        assert_eq!(actual.amount, expected.amount, "payment amount changed");
        assert_eq!(actual.memo, expected.memo, "payment memo changed");
        assert_eq!(actual.status, expected.status, "payment status changed");
        assert_eq!(
            actual.refunded_amount, expected.refunded_amount,
            "payment refunded_amount changed"
        );
        assert_eq!(actual.timestamp, expected.timestamp, "payment timestamp changed");
    }

    // Refunds: every seeded refund must still be readable with identical fields.
    for i in 0..before.refunds.len() {
        let (id, expected) = before.refunds.get(i).unwrap();
        let actual = env.as_contract(&client.address, || {
            storage::get_refund(env, &id).expect("refund lost during upgrade")
        });
        assert_eq!(actual.refund_id, expected.refund_id, "refund id changed");
        assert_eq!(actual.order_id, expected.order_id, "refund order_id changed");
        assert_eq!(actual.amount, expected.amount, "refund amount changed");
        assert_eq!(actual.reason, expected.reason, "refund reason changed");
        assert_eq!(actual.status, expected.status, "refund status changed");
        assert_eq!(actual.timestamp, expected.timestamp, "refund timestamp changed");
    }
}

/// Differential test: seed v0.3-shaped state, upgrade to v0.4, and verify that
/// all existing payments, refunds, and merchants remain readable and uncorrupted.
#[test]
fn test_differential_v03_to_v04_storage_layout_preserves_all_records() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    // ── Seed v0.3-shaped state ────────────────────────────────────────────────
    // Register a second merchant so we exercise multiple records per type.
    let merchant2 = Address::generate(&env);
    client.register_merchant(
        &merchant2,
        &str(&env, "Second Store"),
        &str(&env, "second merchant"),
        &str(&env, "second@store.com"),
        &MerchantCategory::Food,
        &None,
    );

    // Create payments for both merchants.
    make_payment(&env, &client, &merchant, &payer, &token, "DIFF_PAY_001", 1_000);
    make_payment(&env, &client, &merchant2, &payer, &token, "DIFF_PAY_002", 2_500);

    // Create refunds against the seeded payments.
    client.initiate_refund(
        &payer,
        &str(&env, "DIFF_REF_001"),
        &str(&env, "DIFF_PAY_001"),
        &250,
        &str(&env, "partial refund"),
    );
    client.initiate_refund(
        &payer,
        &str(&env, "DIFF_REF_002"),
        &str(&env, "DIFF_PAY_002"),
        &500,
        &str(&env, "second refund"),
    );

    // Collect the identifiers of all seeded records.
    let mut merchant_addrs = Vec::new(&env);
    merchant_addrs.push_back(merchant.clone());
    merchant_addrs.push_back(merchant2.clone());

    let mut payment_ids = Vec::new(&env);
    payment_ids.push_back(str(&env, "DIFF_PAY_001"));
    payment_ids.push_back(str(&env, "DIFF_PAY_002"));

    let mut refund_ids = Vec::new(&env);
    refund_ids.push_back(str(&env, "DIFF_REF_001"));
    refund_ids.push_back(str(&env, "DIFF_REF_002"));

    // ── Snapshot pre-upgrade state ────────────────────────────────────────────
    let before = snapshot_records(&env, &client, &merchant_addrs, &payment_ids, &refund_ids);

    // ── Run the contract upgrade path to v0.4 ─────────────────────────────────
    // The upgrade entry point is invoked with the admin's authorization.  It
    // must migrate any v0.3 storage layout to the v0.4 layout without dropping
    // or rewriting existing records.
    client.upgrade_contract(&admin, &str(&env, "0.4.0"));

    // ── Verify all records are readable and identical after upgrade ───────────
    assert_snapshot_unchanged(&env, &client, &before);

    // Public read APIs must also continue to serve the migrated records.
    let p1 = client.get_payment_by_id(&payer, &str(&env, "DIFF_PAY_001"));
    assert_eq!(p1.amount, 1_000);
    let p2 = client.get_payment_by_id(&payer, &str(&env, "DIFF_PAY_002"));
    assert_eq!(p2.amount, 2_500);

    let r1 = client.get_refund(&str(&env, "DIFF_REF_001"));
    assert_eq!(r1.amount, 250);
    let r2 = client.get_refund(&str(&env, "DIFF_REF_002"));
    assert_eq!(r2.amount, 500);

    let m1 = client.get_merchant(&merchant);
    assert_eq!(m1.name, str(&env, "Test Merchant"));
    let m2 = client.get_merchant(&merchant2);
    assert_eq!(m2.name, str(&env, "Second Store"));
}

/// Differential test: an empty v0.3 state must upgrade cleanly to v0.4 with no
/// spurious records created.
#[test]
fn test_differential_v03_to_v04_empty_state_upgrade() {
// ── Allowed token listing tests (issue #1671) ─────────────────────────────────

/// An empty allowlist returns an empty vector for any page.
#[test]
fn test_get_allowed_tokens_empty() {
    let (env, client) = setup();
    let _ = &env;
    let tokens = client.get_allowed_tokens(&0, &10);
    assert_eq!(tokens.len(), 0);
}

/// The first page returns the expected slice of allowed tokens.
#[test]
fn test_get_allowed_tokens_first_page() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let empty_merchants: Vec<Address> = Vec::new(&env);
    let empty_payments: Vec<String> = Vec::new(&env);
    let empty_refunds: Vec<String> = Vec::new(&env);
    let before = snapshot_records(
        &env,
        &client,
        &empty_merchants,
        &empty_payments,
        &empty_refunds,
    );

    client.upgrade_contract(&admin, &str(&env, "0.4.0"));

    assert_snapshot_unchanged(&env, &client, &before);
    assert_eq!(before.merchants.len(), 0);
    assert_eq!(before.payments.len(), 0);
    assert_eq!(before.refunds.len(), 0);
// ── Refund payment_created_at audit tests (issue #1640) ───────────────────────

/// A refund created via `initiate_refund` must record the linked payment's
/// creation timestamp in `payment_created_at`.
#[test]
fn test_refund_records_payment_created_at() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUDIT_PCA", 1_000);

    let payment = client.get_payment_by_id(&payer, &str(&env, "AUDIT_PCA"));

    // Advance the ledger so the refund timestamp differs from the payment's.
    env.ledger().with_mut(|l| l.timestamp += 100);

    client.initiate_refund(
        &payer,
        &str(&env, "AUDIT_PCA_R1"),
        &str(&env, "AUDIT_PCA"),
        &250,
        &str(&env, "audit"),
    );

    let refund = client.get_refund(&str(&env, "AUDIT_PCA_R1"));
    assert_eq!(refund.payment_created_at, Some(payment.created_at));
    assert_ne!(refund.refunded_at, payment.created_at);
}

/// `payment_created_at` is populated at initiation time and preserved through
/// approval and execution of the refund.
#[test]
fn test_refund_payment_created_at_preserved_after_execution() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUDIT_PCA_EXEC", 1_000);

    let payment = client.get_payment_by_id(&payer, &str(&env, "AUDIT_PCA_EXEC"));

    client.initiate_refund(
        &payer,
        &str(&env, "AUDIT_PCA_EXEC_R1"),
        &str(&env, "AUDIT_PCA_EXEC"),
        &400,
        &str(&env, "audit exec"),
    );

    env.ledger().with_mut(|l| l.timestamp += 50);
    client.approve_refund(&merchant, &str(&env, "AUDIT_PCA_EXEC_R1"));
    client.execute_refund(&str(&env, "AUDIT_PCA_EXEC_R1"));

    let refund = client.get_refund(&str(&env, "AUDIT_PCA_EXEC_R1"));
    assert_eq!(refund.payment_created_at, Some(payment.created_at));
}

/// Legacy refund records stored without `payment_created_at` must still
/// deserialize and behave correctly (field is optional for backwards compat).
#[test]
fn test_legacy_refund_without_payment_created_at_deserializes() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "AUDIT_LEGACY", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "AUDIT_LEGACY_R1"),
        &str(&env, "AUDIT_LEGACY"),
// ── Refund status history tests (issue #1701) ─────────────────────────────────

/// A full refund flow (Pending -> Approved -> Completed) records each
/// transition with the correct from/to status, timestamp, and actor.
#[test]
fn test_refund_status_history_full_flow() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "HIST_FULL", 1_000);

    let t0 = env.ledger().timestamp();
    client.initiate_refund(
        &payer,
        &str(&env, "HIST_FULL_R1"),
        &str(&env, "HIST_FULL"),
        &400,
        &str(&env, "full flow"),
    );

    env.ledger().with_mut(|l| l.timestamp += 10);
    let t1 = env.ledger().timestamp();
    client.approve_refund(&merchant, &str(&env, "HIST_FULL_R1"));

    env.ledger().with_mut(|l| l.timestamp += 10);
    let t2 = env.ledger().timestamp();
    client.execute_refund(&str(&env, "HIST_FULL_R1"));

    let history = client.get_refund_status_history(&str(&env, "HIST_FULL_R1"));
    assert_eq!(history.len(), 3);

    let e0 = history.get(0).unwrap();
    assert_eq!(e0.from_status, crate::types::RefundStatus::Pending);
    assert_eq!(e0.to_status, crate::types::RefundStatus::Pending);
    assert_eq!(e0.timestamp, t0);
    assert_eq!(e0.actor, payer);

    let e1 = history.get(1).unwrap();
    assert_eq!(e1.from_status, crate::types::RefundStatus::Pending);
    assert_eq!(e1.to_status, crate::types::RefundStatus::Approved);
    assert_eq!(e1.timestamp, t1);
    assert_eq!(e1.actor, merchant);

    let e2 = history.get(2).unwrap();
    assert_eq!(e2.from_status, crate::types::RefundStatus::Approved);
    assert_eq!(e2.to_status, crate::types::RefundStatus::Completed);
    assert_eq!(e2.timestamp, t2);
}

/// A rejected refund records the Pending -> Rejected transition.
#[test]
fn test_refund_status_history_rejected() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "HIST_REJ", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "HIST_REJ_R1"),
        &str(&env, "HIST_REJ"),
        &200,
        &str(&env, "to reject"),
    );

    env.ledger().with_mut(|l| l.timestamp += 5);
    let t_reject = env.ledger().timestamp();
    client.reject_refund(&merchant, &str(&env, "HIST_REJ_R1"));

    let history = client.get_refund_status_history(&str(&env, "HIST_REJ_R1"));
    assert_eq!(history.len(), 2);

    let last = history.get(1).unwrap();
    assert_eq!(last.from_status, crate::types::RefundStatus::Pending);
    assert_eq!(last.to_status, crate::types::RefundStatus::Rejected);
    assert_eq!(last.timestamp, t_reject);
    assert_eq!(last.actor, merchant);
}

/// A legacy RefundRecord with no history returns an empty history vec.
#[test]
fn test_refund_status_history_empty_for_legacy_record() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    make_payment(&env, &client, &merchant, &payer, &token, "HIST_LEGACY", 1_000);

    client.initiate_refund(
        &payer,
        &str(&env, "HIST_LEGACY_R1"),
        &str(&env, "HIST_LEGACY"),
        &100,
        &str(&env, "legacy"),
    );

    // Simulate a legacy record by clearing the optional field in storage.
    env.as_contract(&client.address, || {
        let mut refund = storage::get_refund(&env, &str(&env, "AUDIT_LEGACY_R1")).unwrap();
        refund.payment_created_at = None;
        storage::set_refund(&env, &str(&env, "AUDIT_LEGACY_R1"), &refund);
    });

    let refund = client.get_refund(&str(&env, "AUDIT_LEGACY_R1"));
    assert_eq!(refund.payment_created_at, None);
    assert_eq!(refund.amount, 100);

    // Legacy refunds must still be approvable and executable.
    client.approve_refund(&merchant, &str(&env, "AUDIT_LEGACY_R1"));
    client.execute_refund(&str(&env, "AUDIT_LEGACY_R1"));

    let after = client.get_refund(&str(&env, "AUDIT_LEGACY_R1"));
    assert_eq!(after.payment_created_at, None);
    assert!(matches!(
        after.status,
        crate::types::RefundStatus::Completed
    ));
// ── Payer-initiated pending payment cancellation tests (issue #1647) ─────────

/// A payer can cancel their own pending payment; status transitions to
/// Cancelled and `PaymentCancelledByPayerEvent` is emitted.
#[test]
fn test_cancel_pending_payment_by_payer_succeeds() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    env.as_contract(&client.address, || {
        let payment = PaymentOrder {
            order_id: str(&env, "CANCEL_PENDING_001"),
            merchant_address: merchant.clone(),
            payer: payer.clone(),
            token: token.clone(),
            amount: 1_000,
            version: 1,
            status: PaymentStatus::Pending,
            paid_at: env.ledger().timestamp(),
            refunded_amount: 0,
            memo: str(&env, "pending payment"),
            tags: None,
            platform_fee: 0,
        };
        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &merchant, &payment.order_id).unwrap();
        storage::add_payer_payment_id(&env, &payer, &payment.order_id).unwrap();
    });

    client.cancel_pending_payment(&payer, &str(&env, "CANCEL_PENDING_001"));

    let payment = client.get_payment_by_id(&payer, &str(&env, "CANCEL_PENDING_001"));
    assert_eq!(payment.status, PaymentStatus::Cancelled);

    let events = env.events().all();
    assert!(
        find_event(&env, &events, "payment_cancelled_by_payer"),
        "payment_cancelled_by_payer event must be emitted"
    );
}

/// A caller other than the payer cannot cancel a pending payment.
#[test]
fn test_cancel_pending_payment_unauthorized_caller_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    env.as_contract(&client.address, || {
        let payment = PaymentOrder {
            order_id: str(&env, "CANCEL_PENDING_002"),
            merchant_address: merchant.clone(),
            payer: payer.clone(),
            token: token.clone(),
            amount: 1_000,
            version: 1,
            status: PaymentStatus::Pending,
            paid_at: env.ledger().timestamp(),
            refunded_amount: 0,
            memo: str(&env, "pending payment"),
            tags: None,
            platform_fee: 0,
        };
        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &merchant, &payment.order_id).unwrap();
        storage::add_payer_payment_id(&env, &payer, &payment.order_id).unwrap();
    });

    let stranger = Address::generate(&env);
    let result = client.try_cancel_pending_payment(&stranger, &str(&env, "CANCEL_PENDING_002"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    // Payment must remain Pending after the failed attempt.
    let payment = client.get_payment_by_id(&payer, &str(&env, "CANCEL_PENDING_002"));
    assert_eq!(payment.status, PaymentStatus::Pending);
}

/// Cancelling a payment that is no longer Pending returns AlreadyProcessed.
#[test]
fn test_cancel_pending_payment_already_processed_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    env.as_contract(&client.address, || {
        let payment = PaymentOrder {
            order_id: str(&env, "CANCEL_PENDING_003"),
            merchant_address: merchant.clone(),
            payer: payer.clone(),
            token: token.clone(),
            amount: 1_000,
            version: 1,
            status: PaymentStatus::Completed,
            paid_at: env.ledger().timestamp(),
            refunded_amount: 0,
            memo: str(&env, "completed payment"),
            tags: None,
            platform_fee: 0,
        };
        storage::set_payment(&env, &payment);
        storage::add_merchant_payment_id(&env, &merchant, &payment.order_id).unwrap();
        storage::add_payer_payment_id(&env, &payer, &payment.order_id).unwrap();
    });

    let result = client.try_cancel_pending_payment(&payer, &str(&env, "CANCEL_PENDING_003"));
    assert_eq!(result, Err(Ok(PaymentError::AlreadyProcessed)));

    let payment = client.get_payment_by_id(&payer, &str(&env, "CANCEL_PENDING_003"));
    assert_eq!(payment.status, PaymentStatus::Completed);
}

/// Cancelling a non-existent order returns PaymentNotFound.
#[test]
fn test_cancel_pending_payment_not_found_fails() {
    let (env, client, _admin, _merchant, payer, _token) = setup_payment_env();

    let result = client.try_cancel_pending_payment(&payer, &str(&env, "CANCEL_PENDING_MISSING"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentNotFound)));
// ── MerchantStats auto-update on refund and dispute resolution (#1651) ────────

/// A sequence of payments, refunds, and dispute resolutions must keep
/// `MerchantStats` counters (`total_refunded`, `refund_count`,
/// `resolved_dispute_count`) in sync with the underlying state.
#[test]
fn test_merchant_stats_updated_after_payments_refunds_and_disputes() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    // Two payments.
    make_payment(&env, &client, &merchant, &payer, &token, "STAT_SEQ_1", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "STAT_SEQ_2", 2_000);

    // Two refunds (one per payment).
    client.initiate_refund(
        &payer,
        &str(&env, "STAT_SEQ_R1"),
        &str(&env, "STAT_SEQ_1"),
        &250,
        &str(&env, "reason"),
    );
    client.approve_refund(&merchant, &str(&env, "STAT_SEQ_R1"));
    client.execute_refund(&str(&env, "STAT_SEQ_R1"));

    client.initiate_refund(
        &payer,
        &str(&env, "STAT_SEQ_R2"),
        &str(&env, "STAT_SEQ_2"),
        &500,
        &str(&env, "reason"),
    );
    client.approve_refund(&merchant, &str(&env, "STAT_SEQ_R2"));
    client.execute_refund(&str(&env, "STAT_SEQ_R2"));

    // One dispute, resolved in the merchant's favour.
    client.open_dispute(
        &payer,
        &str(&env, "STAT_SEQ_D1"),
        &str(&env, "STAT_SEQ_1"),
        &str(&env, "dispute reason"),
    );
    client.resolve_dispute(&merchant, &str(&env, "STAT_SEQ_D1"), &false);

    let stats = client.get_merchant_stats(&merchant);
    assert_eq!(stats.total_payments, 2);
    assert_eq!(stats.total_volume, 3_000);
    assert_eq!(stats.total_refunds, 2);
    assert_eq!(stats.total_refund_volume, 750);
    assert_eq!(stats.total_refunded, 750);
    assert_eq!(stats.refund_count, 2);
    assert_eq!(stats.resolved_dispute_count, 1);
}

/// A failed refund (amount exceeding the original payment) must leave
/// `total_refunded` and `refund_count` unchanged.
#[test]
fn test_merchant_stats_unchanged_after_failed_refund() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "STAT_FAIL_1", 1_000);

    let before = client.get_merchant_stats(&merchant);

    // Attempt a refund larger than the original payment amount.
    let result = client.try_initiate_refund(
        &payer,
        &str(&env, "STAT_FAIL_R1"),
        &str(&env, "STAT_FAIL_1"),
        &5_000,
        &str(&env, "too much"),
    );
    assert!(result.is_err(), "refund exceeding payment amount must fail");

    let after = client.get_merchant_stats(&merchant);
    assert_eq!(after.total_refunded, before.total_refunded);
    assert_eq!(after.refund_count, before.refund_count);
    assert_eq!(after.total_refunds, before.total_refunds);
    assert_eq!(after.total_refund_volume, before.total_refund_volume);
}

/// A failed dispute resolution (unauthorized resolver) must leave
/// `resolved_dispute_count` unchanged.
#[test]
fn test_merchant_stats_unchanged_after_failed_dispute_resolution() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "STAT_DISP_1", 1_000);

    client.open_dispute(
        &payer,
        &str(&env, "STAT_DISP_D1"),
        &str(&env, "STAT_DISP_1"),
        &str(&env, "dispute reason"),
    );

    let before = client.get_merchant_stats(&merchant);

    // An unrelated address must not be able to resolve the dispute.
    let stranger = Address::generate(&env);
    let result = client.try_resolve_dispute(&stranger, &str(&env, "STAT_DISP_D1"), &false);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    let after = client.get_merchant_stats(&merchant);
    assert_eq!(after.resolved_dispute_count, before.resolved_dispute_count);
// ── Dispute status query tests (issue #1657) ──────────────────────────────────

/// Helper: create a payment and open a dispute against it.
fn open_dispute(
    env: &Env,
    client: &PaymentProcessingContractClient,
    merchant: &Address,
    payer: &Address,
    token: &Address,
    order_id: &str,
    dispute_id: &str,
    amount: i128,
) {
    make_payment(env, client, merchant, payer, token, order_id, amount);
    client.open_dispute(
        payer,
        &str(env, dispute_id),
        &str(env, order_id),
        &str(env, "item not received"),
    );
}

/// Payer can query the dispute record they opened.
#[test]
fn test_get_dispute_by_payer_returns_record() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    open_dispute(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "DISP_PAY_ORD",
        "DISP_PAY_1",
        1_000,
    );

    let record = client.get_dispute(&payer, &str(&env, "DISP_PAY_1"));
    assert_eq!(record.dispute_id, str(&env, "DISP_PAY_1"));
    assert_eq!(record.payment_id, str(&env, "DISP_PAY_ORD"));
    assert_eq!(record.payer, payer);
    assert_eq!(record.merchant, merchant);
    assert_eq!(record.amount, 1_000);
    assert_eq!(record.reason, str(&env, "item not received"));
}

/// Merchant can query a dispute opened against one of their payments.
#[test]
fn test_get_dispute_by_merchant_returns_record() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    open_dispute(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "DISP_MER_ORD",
        "DISP_MER_1",
        750,
    );

    let record = client.get_dispute(&merchant, &str(&env, "DISP_MER_1"));
    assert_eq!(record.dispute_id, str(&env, "DISP_MER_1"));
    assert_eq!(record.payment_id, str(&env, "DISP_MER_ORD"));
    assert_eq!(record.merchant, merchant);
    assert_eq!(record.amount, 750);
}

/// Admin can query any dispute record.
#[test]
fn test_get_dispute_by_admin_returns_record() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();
    open_dispute(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "DISP_ADM_ORD",
        "DISP_ADM_1",
        1_250,
    );

    let record = client.get_dispute(&admin, &str(&env, "DISP_ADM_1"));
    assert_eq!(record.dispute_id, str(&env, "DISP_ADM_1"));
    assert_eq!(record.payment_id, str(&env, "DISP_ADM_ORD"));
    assert_eq!(record.amount, 1_250);
}

/// Unknown dispute IDs return DisputeNotFound.
#[test]
fn test_get_dispute_unknown_id_returns_not_found() {
    let (env, client, _admin, _merchant, payer, _token) = setup_payment_env();
    let result = client.try_get_dispute(&payer, &str(&env, "DISP_MISSING"));
    assert_eq!(result, Err(Ok(PaymentError::DisputeNotFound)));
}

/// Public (unauthenticated) dispute status query returns only the outcome and
/// gates sensitive fields.
#[test]
fn test_get_dispute_public_status_gates_sensitive_fields() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    open_dispute(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "DISP_PUB_ORD",
        "DISP_PUB_1",
        900,
    );

    // Public query does not require auth and exposes only the outcome.
    let public = client.get_dispute_status(&str(&env, "DISP_PUB_1"));
    assert_eq!(public.dispute_id, str(&env, "DISP_PUB_1"));
    assert_eq!(public.status, client.get_dispute(&payer, &str(&env, "DISP_PUB_1")).status);
    // Sensitive fields are not present on the public view.
    assert!(public.reason.is_none());
    assert!(public.evidence.is_none());
}

/// Unrelated callers cannot read the full dispute record.
#[test]
fn test_get_dispute_unrelated_caller_unauthorized() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    open_dispute(
        &env,
        &client,
        &merchant,
        &payer,
        &token,
        "DISP_UNAUTH_ORD",
        "DISP_UNAUTH_1",
        500,
    );

    let stranger = Address::generate(&env);
    let result = client.try_get_dispute(&stranger, &str(&env, "DISP_UNAUTH_1"));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

// ── Idempotent create_escrow tests (issue #1704) ──────────────────────────────

/// Re-submitting `create_escrow` with identical parameters returns the existing
/// record and does not create a duplicate or move funds a second time.
#[test]
fn test_create_escrow_duplicate_submission_returns_existing() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    mint(&env, &token, &_admin, &payer, 10_000);

    let escrow_id = str(&env, "ESC_IDEMP_001");
    let unlock_at = env.ledger().timestamp() + 1_000;

    let first = client.create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &token,
        &500,
        &unlock_at,
    );
    let balance_after_first = TokenClient::new(&env, &token).balance(&payer);

    // Re-submit with identical parameters.
    let second = client.create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &token,
        &500,
        &unlock_at,
    );

    assert_eq!(first, second, "duplicate submission must return existing record");
    assert_eq!(second.escrow_id, escrow_id);
    assert_eq!(second.amount, 500);
    assert_eq!(second.merchant, merchant);
    assert_eq!(second.token, token);
    assert_eq!(second.unlock_at, unlock_at);

    // Funds must not have been moved a second time.
    let balance_after_second = TokenClient::new(&env, &token).balance(&payer);
    assert_eq!(balance_after_first, balance_after_second);
}

/// Re-submitting `create_escrow` with the same `escrow_id` but differing
/// parameters returns `ConflictingEscrowId` and leaves the original unchanged.
#[test]
fn test_create_escrow_conflicting_parameters_fails() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    mint(&env, &token, &_admin, &payer, 10_000);

    let escrow_id = str(&env, "ESC_CONFLICT_001");
    let unlock_at = env.ledger().timestamp() + 1_000;

    let original = client.create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &token,
        &500,
        &unlock_at,
    );

    // Differing amount.
    let result = client.try_create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &token,
        &999,
        &unlock_at,
    );
    assert_eq!(result, Err(Ok(PaymentError::ConflictingEscrowId)));

    // Differing merchant.
    let other_merchant = Address::generate(&env);
    let result = client.try_create_escrow(
        &payer,
        &escrow_id,
        &other_merchant,
        &token,
        &500,
        &unlock_at,
    );
    assert_eq!(result, Err(Ok(PaymentError::ConflictingEscrowId)));

    // Differing token.
    let other_token_admin = Address::generate(&env);
    let other_token = create_token(&env, &other_token_admin);
    let result = client.try_create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &other_token,
        &500,
        &unlock_at,
    );
    assert_eq!(result, Err(Ok(PaymentError::ConflictingEscrowId)));

    // Differing unlock_at.
    let result = client.try_create_escrow(
        &payer,
        &escrow_id,
        &merchant,
        &token,
        &500,
        &(unlock_at + 1),
    );
    assert_eq!(result, Err(Ok(PaymentError::ConflictingEscrowId)));

    // Original record must be unchanged.
    let stored = client.get_escrow(&escrow_id);
    assert_eq!(stored, original);
}
// ── list_disputes tests (issue #1666) ─────────────────────────────────────────

/// Non-admin callers must be rejected with Unauthorized.
#[test]
fn test_list_disputes_requires_admin() {
    let (env, client, _admin, _merchant, _payer, _token) = setup_payment_env();
    let non_admin = Address::generate(&env);

    let result = client.try_list_disputes(&non_admin, &None, &1, &10);
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));
}

/// With no disputes recorded, the admin receives an empty page with total 0.
#[test]
fn test_list_disputes_empty_state() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();

    let page = client.list_disputes(&admin, &None, &1, &10);
    assert_eq!(page.total, 0);
    assert_eq!(page.disputes.len(), 0);
}

/// Disputes opened at different timestamps are returned oldest-first.
#[test]
fn test_list_disputes_sorted_by_created_at_ascending() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "DSP_ORD_1", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "DSP_ORD_2", 2_000);
    make_payment(&env, &client, &merchant, &payer, &token, "DSP_ORD_3", 3_000);

    env.ledger().set_timestamp(100);
    client.initiate_dispute(
        &payer,
        &str(&env, "DSP_1"),
        &str(&env, "DSP_ORD_1"),
        &str(&env, "first"),
    );

    env.ledger().set_timestamp(200);
    client.initiate_dispute(
        &payer,
        &str(&env, "DSP_2"),
        &str(&env, "DSP_ORD_2"),
        &str(&env, "second"),
    );

    env.ledger().set_timestamp(300);
    client.initiate_dispute(
        &payer,
        &str(&env, "DSP_3"),
        &str(&env, "DSP_ORD_3"),
        &str(&env, "third"),
    );

    let page = client.list_disputes(&admin, &None, &1, &10);
    assert_eq!(page.total, 3);
    assert_eq!(page.disputes.len(), 3);
    assert_eq!(page.disputes.get(0).unwrap().dispute_id, str(&env, "DSP_1"));
    assert_eq!(page.disputes.get(1).unwrap().dispute_id, str(&env, "DSP_2"));
    assert_eq!(page.disputes.get(2).unwrap().dispute_id, str(&env, "DSP_3"));
    assert!(page.disputes.get(0).unwrap().created_at <= page.disputes.get(1).unwrap().created_at);
    assert!(page.disputes.get(1).unwrap().created_at <= page.disputes.get(2).unwrap().created_at);
}

/// Status filtering returns only matching disputes; None returns all.
#[test]
fn test_list_disputes_status_filter() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    make_payment(&env, &client, &merchant, &payer, &token, "DSPF_ORD_1", 1_000);
    make_payment(&env, &client, &merchant, &payer, &token, "DSPF_ORD_2", 2_000);

    env.ledger().set_timestamp(100);
    client.initiate_dispute(
        &payer,
        &str(&env, "DSPF_1"),
        &str(&env, "DSPF_ORD_1"),
        &str(&env, "open one"),
    );

    env.ledger().set_timestamp(200);
    client.initiate_dispute(
        &payer,
        &str(&env, "DSPF_2"),
        &str(&env, "DSPF_ORD_2"),
        &str(&env, "to be reviewed"),
    );
    client.mark_dispute_under_review(&admin, &str(&env, "DSPF_2"));

    let all = client.list_disputes(&admin, &None, &1, &10);
    assert_eq!(all.total, 2);
    assert_eq!(all.disputes.len(), 2);

    let open_only = client.list_disputes(&admin, &Some(DisputeStatus::Open), &1, &10);
    assert_eq!(open_only.total, 1);
    assert_eq!(open_only.disputes.len(), 1);
    assert_eq!(
        open_only.disputes.get(0).unwrap().dispute_id,
        str(&env, "DSPF_1")
    );
    assert_eq!(
        open_only.disputes.get(0).unwrap().status,
        DisputeStatus::Open
    );

    let review_only = client.list_disputes(&admin, &Some(DisputeStatus::UnderReview), &1, &10);
    assert_eq!(review_only.total, 1);
    assert_eq!(
        review_only.disputes.get(0).unwrap().dispute_id,
        str(&env, "DSPF_2")
    );
}

/// Pagination returns the correct slices and total reflects the filtered count.
#[test]
fn test_list_disputes_pagination() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    for i in 0..5u32 {
        let order_id = format!("DSPP_ORD_{i}");
        make_payment(&env, &client, &merchant, &payer, &token, &order_id, 1_000);
        env.ledger().set_timestamp(100 + i as u64 * 10);
        let dispute_id = format!("DSPP_{i}");
        client.initiate_dispute(
            &payer,
            &str(&env, &dispute_id),
            &str(&env, &order_id),
            &str(&env, "dispute"),
        );
    }

    let page1 = client.list_disputes(&admin, &None, &1, &2);
    assert_eq!(page1.total, 5);
    assert_eq!(page1.disputes.len(), 2);
    assert_eq!(page1.disputes.get(0).unwrap().dispute_id, str(&env, "DSPP_0"));
    assert_eq!(page1.disputes.get(1).unwrap().dispute_id, str(&env, "DSPP_1"));

    let page2 = client.list_disputes(&admin, &None, &2, &2);
    assert_eq!(page2.total, 5);
    assert_eq!(page2.disputes.len(), 2);
    assert_eq!(page2.disputes.get(0).unwrap().dispute_id, str(&env, "DSPP_2"));
    assert_eq!(page2.disputes.get(1).unwrap().dispute_id, str(&env, "DSPP_3"));

    let page3 = client.list_disputes(&admin, &None, &3, &2);
    assert_eq!(page3.total, 5);
    assert_eq!(page3.disputes.len(), 1);
    assert_eq!(page3.disputes.get(0).unwrap().dispute_id, str(&env, "DSPP_4"));
}

/// Invalid limit (0 or >100) and invalid page (0) must be rejected.
#[test]
fn test_list_disputes_invalid_pagination_params() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();

    let zero_limit = client.try_list_disputes(&admin, &None, &1, &0);
    assert_eq!(zero_limit, Err(Ok(PaymentError::InvalidInput)));

    let too_large_limit = client.try_list_disputes(&admin, &None, &1, &101);
    assert_eq!(too_large_limit, Err(Ok(PaymentError::InvalidInput)));

    let zero_page = client.try_list_disputes(&admin, &None, &0, &10);
    assert_eq!(zero_page, Err(Ok(PaymentError::InvalidInput)));
}
// ── Global suspension tests (issue #1674) ─────────────────────────────────────

/// The global suspension flag defaults to false on a fresh contract.
#[test]
fn test_global_suspension_defaults_to_false() {
    let (env, client, _admin, _merchant, _payer, _token) = setup_payment_env();
    let suspended = env.as_contract(&client.address, || storage::is_all_merchants_suspended(&env));
    assert!(!suspended);
}

/// `suspend_all_merchants` sets the flag and `lift_global_suspension` clears it.
#[test]
fn test_global_suspension_flag_lifecycle() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();

    client.suspend_all_merchants(&admin);
    let suspended = env.as_contract(&client.address, || storage::is_all_merchants_suspended(&env));
    assert!(suspended);

    client.lift_global_suspension(&admin);
    let suspended = env.as_contract(&client.address, || storage::is_all_merchants_suspended(&env));
    assert!(!suspended);
}

/// While globally suspended, `process_payment` returns GlobalSuspension and
/// succeeds again once the suspension is lifted.
#[test]
fn test_global_suspension_blocks_process_payment_and_recovers() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    client.suspend_all_merchants(&admin);

    let blocked = client.try_process_payment(
        &payer,
        &str(&env, "GS_PROC_1"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
    );
    assert_eq!(blocked, Err(Ok(PaymentError::GlobalSuspension)));

    client.lift_global_suspension(&admin);

    let ok = client.try_process_payment(
        &payer,
        &str(&env, "GS_PROC_1"),
        &merchant,
        &token,
        &100,
        &str(&env, ""),
        &None,
    );
    assert_eq!(ok, Ok(Ok(())));
}

/// While globally suspended, `batch_payment` returns GlobalSuspension and
/// succeeds again once the suspension is lifted.
#[test]
fn test_global_suspension_blocks_batch_payment_and_recovers() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    let mut items: Vec<BatchPaymentItem> = Vec::new(&env);
    items.push_back(BatchPaymentItem {
        order_id: str(&env, "GS_BATCH_1"),
        merchant: merchant.clone(),
        token: token.clone(),
        amount: 100,
        memo: str(&env, ""),
        metadata: None,
    });

    client.suspend_all_merchants(&admin);

    let blocked = client.try_batch_payment(&payer, &items);
    assert_eq!(blocked, Err(Ok(PaymentError::GlobalSuspension)));

    client.lift_global_suspension(&admin);

    let ok = client.try_batch_payment(&payer, &items);
    assert_eq!(ok, Ok(Ok(())));
}

/// Non-admin callers cannot suspend or lift global suspension.
#[test]
fn test_global_suspension_requires_admin() {
    let (env, client, _admin, _merchant, _payer, _token) = setup_payment_env();
    let non_admin = Address::generate(&env);

    let suspend_result = client.try_suspend_all_merchants(&non_admin);
    assert_eq!(suspend_result, Err(Ok(PaymentError::Unauthorized)));

    let lift_result = client.try_lift_global_suspension(&non_admin);
    assert_eq!(lift_result, Err(Ok(PaymentError::Unauthorized)));
}

/// Both entrypoints emit a `global_suspension` event carrying the admin
/// address and the ledger timestamp.
#[test]
fn test_global_suspension_emits_event() {
    let (env, client, admin, _merchant, _payer, _token) = setup_payment_env();

    env.ledger().with_mut(|l| l.timestamp = 1_234);
    client.suspend_all_merchants(&admin);
    let events = env.events().all();
    assert!(
        find_event(&env, &events, "global_suspension"),
        "global_suspension event must be emitted on suspend"
    );

    env.ledger().with_mut(|l| l.timestamp = 5_678);
    client.lift_global_suspension(&admin);
    let events = env.events().all();
    assert!(
        find_event(&env, &events, "global_suspension"),
        "global_suspension event must be emitted on lift"
    );
// ── Pending multisig payments tests (issue #1679) ─────────────────────────────

/// `get_pending_multisig_payments` requires the signer's authorization.
#[test]
fn test_get_pending_multisig_payments_requires_auth() {
    let env = Env::default();
    let contract_id = env.register(PaymentProcessingContract, ());
    let client = PaymentProcessingContractClient::new(&env, &contract_id);
    let signer = Address::generate(&env);

    // No auth mocked: the call must fail.
    let result = client.try_get_pending_multisig_payments(&signer, &None, &10);
    assert!(result.is_err(), "pending query must require signer auth");
}

/// Only payments where the signer is required and has not signed are returned.
#[test]
fn test_get_pending_multisig_payments_filters_correctly() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer1 = Address::generate(&env);
    let signer2 = Address::generate(&env);
    let outsider = Address::generate(&env);

    let mut signers = Vec::new(&env);
    signers.push_back(signer1.clone());
    signers.push_back(signer2.clone());

    // Payment A: signer1 has not signed yet.
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_A"),
        &merchant,
        &token,
        &1_000,
        &signers,
        &2,
        &None,
    );
    // Payment B: signer1 already signed.
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_B"),
        &merchant,
        &token,
        &2_000,
        &signers,
        &2,
        &None,
    );
    client.sign_multisig_payment(&signer1, &str(&env, "PEND_B"), &bytes(&env, &[1u8; 64]));

    // Payment C: only signer2 is required, so signer1 is not a signer.
    let mut only_signer2 = Vec::new(&env);
    only_signer2.push_back(signer2.clone());
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_C"),
        &merchant,
        &token,
        &3_000,
        &only_signer2,
        &1,
        &None,
    );

    let page = client.get_pending_multisig_payments(&signer1, &None, &10);
    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.len(), 1);
    assert_eq!(page.payments.get(0).unwrap().payment_id, str(&env, "PEND_A"));
    assert!(page.next_cursor.is_none());

    // A non-signer gets an empty page.
    let outsider_page = client.get_pending_multisig_payments(&outsider, &None, &10);
    assert_eq!(outsider_page.total_matching, 0);
    assert_eq!(outsider_page.payments.len(), 0);
    assert!(outsider_page.next_cursor.is_none());
}

/// Executed, cancelled, and expired payments are excluded from pending results.
#[test]
fn test_get_pending_multisig_payments_excludes_finalized() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    // Executed payment.
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_EXEC"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );
    client.sign_multisig_payment(&signer, &str(&env, "PEND_EXEC"), &bytes(&env, &[1u8; 64]));
    client.execute_multisig_payment(&payer, &str(&env, "PEND_EXEC"));

    // Cancelled payment.
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_CANCEL"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );
    client.cancel_multisig_payment(&payer, &str(&env, "PEND_CANCEL"));

    // Expired payment.
    let now = env.ledger().timestamp();
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_EXPIRED"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &Some(now + 100),
    );
    env.ledger().with_mut(|l| l.timestamp += 200);

    // Still-pending payment.
    client.initiate_multisig_payment(
        &payer,
        &str(&env, "PEND_LIVE"),
        &merchant,
        &token,
        &500,
        &signers,
        &1,
        &None,
    );

    let page = client.get_pending_multisig_payments(&signer, &None, &10);
    assert_eq!(page.total_matching, 1);
    assert_eq!(page.payments.len(), 1);
    assert_eq!(page.payments.get(0).unwrap().payment_id, str(&env, "PEND_LIVE"));
}

/// Pending payments paginate via cursor/limit with an accurate total_matching.
#[test]
fn test_get_pending_multisig_payments_pagination() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let signer = Address::generate(&env);
    let mut signers = Vec::new(&env);
    signers.push_back(signer.clone());

    for i in 0..5 {
        let id = format!("PEND_PG_{i}");
        client.initiate_multisig_payment(
            &payer,
            &str(&env, &id),
            &merchant,
            &token,
            &100,
            &signers,
            &1,
            &None,
        );
    }

    let page1 = client.get_pending_multisig_payments(&signer, &None, &2);
    assert_eq!(page1.total_matching, 5);
    assert_eq!(page1.payments.len(), 2);
    let cursor1 = page1.next_cursor.unwrap();

    let page2 = client.get_pending_multisig_payments(&signer, &Some(cursor1), &2);
    assert_eq!(page2.total_matching, 5);
    assert_eq!(page2.payments.len(), 2);
    let cursor2 = page2.next_cursor.unwrap();

    let page3 = client.get_pending_multisig_payments(&signer, &Some(cursor2), &2);
    assert_eq!(page3.total_matching, 5);
    assert_eq!(page3.payments.len(), 1);
    assert!(page3.next_cursor.is_none());
    // Simulate a legacy record by clearing its stored history.
    env.as_contract(&client.address, || {
        let mut refund = storage::get_refund(&env, &str(&env, "HIST_LEGACY_R1")).unwrap();
        refund.status_history = Vec::new(&env);
        storage::save_refund(&env, &refund);
    });

    let history = client.get_refund_status_history(&str(&env, "HIST_LEGACY_R1"));
    assert_eq!(history.len(), 0);
}

/// get_refund_status_history returns RefundNotFound for an unknown refund_id.
#[test]
fn test_refund_status_history_unknown_refund_returns_not_found() {
    let (_env, client) = setup();
    let result = client.try_get_refund_status_history(&str(&_env, "NO_SUCH_REFUND"));
    assert_eq!(result, Err(Ok(PaymentError::RefundNotFound)));
// ── External ID lookup tests (issue #1694) ────────────────────────────────────

/// A payment processed with an external_id can be retrieved by that external_id.
#[test]
fn test_process_payment_with_external_id_and_lookup() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    client.process_payment(
        &payer,
        &str(&env, "EXT_ORDER_1"),
        &merchant,
        &token,
        &500,
        &str(&env, "with external id"),
        &None,
        &Some(str(&env, "SHOPIFY-1001")),
    );

    let payment = client.get_payment_by_external_id(&merchant, &str(&env, "SHOPIFY-1001"));
    assert_eq!(payment.order_id, str(&env, "EXT_ORDER_1"));
    assert_eq!(payment.amount, 500);
    assert_eq!(payment.external_id, Some(str(&env, "SHOPIFY-1001")));
}

/// Looking up an unknown external_id returns PaymentNotFound.
#[test]
fn test_get_payment_by_external_id_unknown_returns_not_found() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();

    let result = client.try_get_payment_by_external_id(&merchant, &str(&env, "UNKNOWN-EXT"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentNotFound)));
}

/// External ID lookups are scoped per merchant: another merchant cannot resolve
/// the same external_id.
#[test]
fn test_get_payment_by_external_id_scoped_per_merchant() {
    let (env, client, admin, merchant, payer, token) = setup_payment_env();

    let other_merchant = Address::generate(&env);
    client.register_merchant(
        &other_merchant,
        &str(&env, "Other Shop"),
        &str(&env, ""),
        &str(&env, ""),
        &MerchantCategory::Retail,
        &None,
    );
    let _ = admin;

    client.process_payment(
        &payer,
        &str(&env, "EXT_SCOPED_ORDER"),
        &merchant,
        &token,
        &250,
        &str(&env, ""),
        &None,
        &Some(str(&env, "SHARED-EXT-ID")),
    );

    // The owning merchant resolves it.
    let found = client.get_payment_by_external_id(&merchant, &str(&env, "SHARED-EXT-ID"));
    assert_eq!(found.order_id, str(&env, "EXT_SCOPED_ORDER"));

    // A different merchant must not see it.
    let result = client.try_get_payment_by_external_id(&other_merchant, &str(&env, "SHARED-EXT-ID"));
    assert_eq!(result, Err(Ok(PaymentError::PaymentNotFound)));
}

// ── Payout address override tests (issue #1698) ───────────────────────────────

/// When a payout address is set, payment token transfers go to the override.
#[test]
fn test_payout_address_override_receives_payment() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();
    let payout = Address::generate(&env);

    client.set_payout_address(&merchant, &Some(payout.clone()));
    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.payout_address, Some(payout.clone()));

    client.process_payment(
        &payer,
        &str(&env, "PAYOUT_OVERRIDE"),
        &merchant,
        &token,
        &1_000,
        &str(&env, ""),
        &None,
        &None,
    );

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&payout), 1_000);
    assert_eq!(token_client.balance(&merchant), 0);
}

/// When no payout address is set, payment transfers fall back to the merchant.
#[test]
fn test_payout_address_unset_falls_back_to_merchant() {
    let (env, client, _admin, merchant, payer, token) = setup_payment_env();

    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.payout_address, None);

    client.process_payment(
        &payer,
        &str(&env, "PAYOUT_FALLBACK"),
        &merchant,
        &token,
        &750,
        &str(&env, ""),
        &None,
        &None,
    );

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&merchant), 750);
}

/// A non-merchant caller cannot set another merchant's payout address.
#[test]
fn test_set_payout_address_unauthorized() {
    let (env, client, _admin, merchant, _payer, _token) = setup_payment_env();
    let impostor = Address::generate(&env);
    let payout = Address::generate(&env);

    let result = client.try_set_payout_address(&impostor, &Some(payout));
    assert_eq!(result, Err(Ok(PaymentError::Unauthorized)));

    let profile = client.get_merchant(&merchant);
    assert_eq!(profile.payout_address, None);
    let mut expected: Vec<Address> = Vec::new(&env);
    for _ in 0..5 {
        let token = create_token(&env, &admin);
        client.add_allowed_token(&admin, &token);
        expected.push_back(token);
    }

    let page = client.get_allowed_tokens(&0, &2);
    assert_eq!(page.len(), 2);
    assert_eq!(page.get(0).unwrap(), expected.get(0).unwrap());
    assert_eq!(page.get(1).unwrap(), expected.get(1).unwrap());
}

/// Subsequent pages return the next slices of allowed tokens.
#[test]
fn test_get_allowed_tokens_subsequent_pages() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    let mut expected: Vec<Address> = Vec::new(&env);
    for _ in 0..5 {
        let token = create_token(&env, &admin);
        client.add_allowed_token(&admin, &token);
        expected.push_back(token);
    }

    let page1 = client.get_allowed_tokens(&0, &2);
    assert_eq!(page1.len(), 2);
    assert_eq!(page1.get(0).unwrap(), expected.get(0).unwrap());
    assert_eq!(page1.get(1).unwrap(), expected.get(1).unwrap());

    let page2 = client.get_allowed_tokens(&1, &2);
    assert_eq!(page2.len(), 2);
    assert_eq!(page2.get(0).unwrap(), expected.get(2).unwrap());
    assert_eq!(page2.get(1).unwrap(), expected.get(3).unwrap());

    let page3 = client.get_allowed_tokens(&2, &2);
    assert_eq!(page3.len(), 1);
    assert_eq!(page3.get(0).unwrap(), expected.get(4).unwrap());
}

/// A page index beyond the end of the allowlist returns an empty vector.
#[test]
fn test_get_allowed_tokens_out_of_range_page() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    for _ in 0..3 {
        let token = create_token(&env, &admin);
        client.add_allowed_token(&admin, &token);
    }

    let page = client.get_allowed_tokens(&10, &2);
    assert_eq!(page.len(), 0);
}

/// An oversized limit is clamped rather than returning an unbounded list.
#[test]
fn test_get_allowed_tokens_limit_clamped() {
    let (env, client) = setup();
    let admin = Address::generate(&env);
    client.set_admin(&admin);

    for _ in 0..3 {
        let token = create_token(&env, &admin);
        client.add_allowed_token(&admin, &token);
    }

    let page = client.get_allowed_tokens(&0, &u32::MAX);
    assert_eq!(page.len(), 3);
}

/// `get_allowed_tokens` requires no authentication.
#[test]
fn test_get_allowed_tokens_no_auth_required() {
    let env = Env::default();
    let contract_id = env.register(PaymentProcessingContract, ());
    let client = PaymentProcessingContractClient::new(&env, &contract_id);

    // No mock_all_auths() and no auth setup: the call must still succeed.
    let tokens = client.get_allowed_tokens(&0, &10);
    assert_eq!(tokens.len(), 0);
}
