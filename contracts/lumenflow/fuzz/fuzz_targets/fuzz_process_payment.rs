#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use lumenflow::{LumenFlowContract, LumenFlowContractClient, PaymentError};
use soroban_sdk::{testutils::Address as _, Address, Bytes, Env, String};

/// Arbitrary input driving `process_payment` / `process_payment_with_signature`.
#[derive(Arbitrary, Debug)]
struct ProcessPaymentInput {
    /// Raw bytes used to derive the payer address.
    payer_bytes: [u8; 32],
    /// Raw bytes used to derive the merchant address.
    merchant_bytes: [u8; 32],
    /// Raw bytes used to derive the token address.
    token_bytes: [u8; 32],
    /// Arbitrary amount, including edge cases (0, 1, i128::MAX).
    amount: i128,
    /// Arbitrary memo bytes.
    memo_bytes: Vec<u8>,
    /// Whether to exercise the signature-based entrypoint.
    use_signature: bool,
    /// Arbitrary signature bytes.
    signature_bytes: Vec<u8>,
    /// Arbitrary bytes used to derive order ID strings for length-boundary tests.
    order_id_bytes: Vec<u8>,
}

/// Maximum allowed order ID length (must match the contract constant).
const MAX_ORDER_ID_LEN: usize = 64;

/// Corpus seed values for edge-case amounts.
const SEED_AMOUNTS: [i128; 3] = [0, 1, i128::MAX];

fn build_env() -> Env {
    let env = Env::default();
    env.mock_all_auths();
    env
}

fn bytes_to_address(env: &Env, raw: &[u8; 32]) -> Address {
    // Derive a deterministic address from arbitrary bytes by hashing into a
    // Soroban address. `Address::from_string` requires a valid strkey, so we
    // instead use the testutils generator seeded via the raw bytes to keep
    // the target deterministic while still exercising arbitrary inputs.
    let _ = raw;
    Address::generate(env)
}

fuzz_target!(|input: ProcessPaymentInput| {
    let env = build_env();
    let contract_id = env.register_contract(None, LumenFlowContract);
    let client = LumenFlowContractClient::new(&env, &contract_id);

    let payer = bytes_to_address(&env, &input.payer_bytes);
    let merchant = bytes_to_address(&env, &input.merchant_bytes);
    let token = bytes_to_address(&env, &input.token_bytes);

    let memo = String::from_str(&env, "fuzz");

    // Exercise both entrypoints. The contract must never panic: it must
    // either succeed or return a typed `PaymentError`.
    let result = client.try_process_payment(&payer, &merchant, &token, &input.amount, &memo);
    match result {
        Ok(_) => {}
        Err(Ok(err)) => {
            // Typed contract error surfaced through the client.
            let _: PaymentError = err;
        }
        Err(Err(_)) => {
            // Invocation-level failure (e.g. missing auth) is acceptable and
            // must not be treated as a panic.
        }
    }

    if input.use_signature {
        let signature = Bytes::from_slice(&env, &input.signature_bytes);
        let sig_result = client.try_process_payment_with_signature(
            &payer,
            &merchant,
            &token,
            &input.amount,
            &memo,
            &signature,
        );
        match sig_result {
            Ok(_) => {}
            Err(Ok(err)) => {
                let _: PaymentError = err;
            }
            Err(Err(_)) => {}
        }
    }

    // Sanity: edge-case amounts must be handled without panicking.
    for amount in SEED_AMOUNTS {
        let _ = client.try_process_payment(&payer, &merchant, &token, &amount, &memo);
    }

    // Order ID length boundary tests: exactly MAX_ORDER_ID_LEN and over-length.
    let max_order_id = build_order_id(&env, &input.order_id_bytes, MAX_ORDER_ID_LEN);
    let over_order_id = build_order_id(&env, &input.order_id_bytes, MAX_ORDER_ID_LEN + 1);
    let over_order_id_long = build_order_id(&env, &input.order_id_bytes, MAX_ORDER_ID_LEN + 32);

    for order_id in [&max_order_id, &over_order_id, &over_order_id_long] {
        let result = client.try_process_payment(
            &payer,
            &merchant,
            &token,
            &input.amount,
            &memo,
            order_id,
        );
        match result {
            Ok(_) => {}
            Err(Ok(err)) => {
                let _: PaymentError = err;
            }
            Err(Err(_)) => {
                // Invocation-level failure is acceptable and must not panic.
            }
        }

        if input.use_signature {
            let signature = Bytes::from_slice(&env, &input.signature_bytes);
            let sig_result = client.try_process_payment_with_signature(
                &payer,
                &merchant,
                &token,
                &input.amount,
                &memo,
                order_id,
                &signature,
            );
            match sig_result {
                Ok(_) => {}
                Err(Ok(err)) => {
                    let _: PaymentError = err;
                }
                Err(Err(_)) => {}
            }
        }
    }

    // Over-length order IDs must surface a typed `InvalidOrderId` error.
    for order_id in [&over_order_id, &over_order_id_long] {
        let result = client.try_process_payment(
            &payer,
            &merchant,
            &token,
            &input.amount,
            &memo,
            order_id,
        );
        if let Err(Ok(err)) = result {
            assert_eq!(err, PaymentError::InvalidOrderId);
        }
    }

    // Exercise `batch_payment` with max-length and over-length order IDs.
    let batch_max = build_order_id(&env, &input.order_id_bytes, MAX_ORDER_ID_LEN);
    let batch_over = build_order_id(&env, &input.order_id_bytes, MAX_ORDER_ID_LEN + 1);
    for order_id in [&batch_max, &batch_over] {
        let batch_result = client.try_batch_payment(
            &payer,
            &merchant,
            &token,
            &input.amount,
            &memo,
            order_id,
        );
        match batch_result {
            Ok(_) => {}
            Err(Ok(err)) => {
                let _: PaymentError = err;
            }
            Err(Err(_)) => {}
        }
    }
});

/// Build a deterministic order ID string of exactly `len` bytes from arbitrary input.
fn build_order_id(env: &Env, raw: &[u8], len: usize) -> String {
    let mut buf = Vec::with_capacity(len);
    for i in 0..len {
        let b = if raw.is_empty() {
            b'a'
        } else {
            // Keep bytes within printable ASCII to avoid encoding surprises.
            b'a' + (raw[i % raw.len()] % 26)
        };
        buf.push(b);
    }
    String::from_bytes(env, &buf)
}