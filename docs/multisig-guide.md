# Multisig Payment Flow Guide

LumenFlow supports multi-signature (multisig) payments, allowing for secure transactions that require approval from multiple parties before execution. This is ideal for corporate treasuries, escrow-like arrangements, or high-value transfers requiring dual control.

## Use Cases

- **Corporate Governance:** Require both a CFO and a Treasury Manager to sign off on large vendor payments.
- **Escrow Services:** A buyer, seller, and a neutral third-party arbitrator. A payment is executed only if two out of three parties sign.
- **Joint Accounts:** Spouses or business partners requiring both to approve a shared expense.
- **Enhanced Security:** Distributing signatures across different devices or wallets to prevent a single point of failure.

## The Multisig Lifecycle

The multisig flow in LumenFlow consists of three main phases: **Initiation**, **Collection**, and **Execution**.

### 1. Initiation
One party (the initiator) creates the multisig payment record. They define the merchant, token, amount, the list of authorized signers, and the threshold (required signatures).

### 2. Collection
Authorized signers add their signatures to the payment record. Each signature is verified against the signer's public key (ed25519).

### 3. Execution
Once the number of collected signatures reaches the `required_signatures` threshold, the payment can be executed. This triggers the actual token transfer from the payer to the merchant.

## Sequence Diagram

```mermaid
sequenceDiagram
    participant I as Initiator
    participant S as Signers
    participant P as Payer
    participant C as LumenFlow Contract
    participant T as Token Contract
    participant M as Merchant

    I->>C: initiate_multisig_payment(id, merchant, amount, signers, threshold)
    C-->>I: Event: multisig_initiated
    
    loop Collection Phase
        S->>C: sign_multisig_payment(signer, id, signature)
        Note over C: Verify signer is in authorized list
        Note over C: Verify ed25519 signature
    end
    
    P->>C: execute_multisig_payment(payer, id)
    Note over C: Verify threshold met
    C->>T: transfer(payer, merchant, amount)
    C-->>P: Event: multisig_executed
    C-->>M: Payment Received
```

## Choosing `required_signatures`

The `required_signatures` parameter (threshold) should be chosen based on your trust model:

| Configuration | Trust Model | Security Level |
|---------------|-------------|----------------|
| **1 of N**    | Any one authorized person can pay. | Low (Any key compromise is critical) |
| **M of N**    | Majority or subset must agree. | Medium/High (Robust against some key loss/compromise) |
| **N of N**    | Unanimous consent required. | Very High (Safest, but vulnerable to any single key loss) |

**Recommendation:** For most business use cases, a **2-of-3** or **3-of-5** setup provides a good balance between security and availability.

## Security Considerations

1. **Signer List Immutability:** Once a multisig payment is initiated, the list of authorized signers and the threshold cannot be changed.
2. **Signature Replay Protection:** Signatures are specific to the `payment_id`. Ensure `payment_id` is unique across all transactions.
3. **Expiration:** Multisig payments expire after a platform-configurable duration (default: 7 days) set via `set_multisig_expiry_duration`. The expiry deadline is stored on-chain in the payment record. `execute_multisig_payment` will reject execution after the deadline. Expired records are retained for auditing until an admin archives them. For the rationale behind this design and alternatives that were considered, see [ADR-006: Multisig Payment Expiry Design](adr/ADR-006-multisig-expiry.md).
4. **Auth Requirements:**
   - `initiate_multisig_payment`: Requires `initiator` auth.
   - `sign_multisig_payment`: Requires `signer` auth.
   - `execute_multisig_payment`: Requires `payer` auth.

## Maximum Signers Limit

To prevent unbounded storage consumption and denial-of-service through excessive iteration, `initiate_multisig_payment` enforces a configurable cap on the number of signers per payment.

| Scenario | Result |
|---|---|
| `signers.len() ≤ limit` | Accepted |
| `signers.len() > limit` | `ContractError::TooManySigners` |
| `signers.len() == 0` | `ContractError::InvalidInput` |

### Default Limit

The default maximum is **10 signers**. This accommodates the vast majority of multi-party approval workflows (e.g. 5-of-7, 3-of-5, 2-of-3) while bounding on-chain iteration to a fixed cost.

### Admin Configuration

An administrator can raise or lower the limit at any time using `set_max_signers`:

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN --network testnet \
  -- set_max_signers \
  --admin $ADMIN_ADDR \
  --max_signers 20
```

The change takes effect immediately for all subsequent calls to `initiate_multisig_payment`. Existing multisig payments already in storage are unaffected.

### Choosing a Limit

| Use Case | Recommended Limit |
|---|---|
| Standard corporate treasury (2-of-3 / 3-of-5) | 10 (default) |
| Large governance boards | 15–20 |
| High-security council voting | 20+ (raise via admin) |

> **Note:** Raising the limit significantly increases the per-call compute and storage cost. Benchmark your use case on testnet before deploying to mainnet.

## Merchant Commitment

Every multisig payment record stores a `MerchantCommitment` alongside the payment details. The commitment binds the payment to a specific merchant address so that a signature collected for one payment cannot be replayed against a different merchant, even if the `payment_id` is reused.

### Construction

The commitment is derived from the merchant address and the payment identifier. The fields are encoded in a fixed order before hashing so that all parties compute the same value:

1. The `merchant` address, serialized as its raw 32-byte ed25519 public key.
2. The `payment_id` string, serialized as its UTF-8 bytes prefixed with a 4-byte big-endian length.
3. The resulting byte buffer is hashed with SHA-256 to produce the 32-byte commitment.

Because the encoding is deterministic, the initiator, signers, and the contract all arrive at the same commitment without exchanging it out of band. The exact byte layout and a worked example are documented in [Signature Format](signature-format.md).

### Storage

`initiate_multisig_payment` computes the commitment from the supplied `merchant_address` and `payment_id` and stores it inside the multisig payment record in contract storage. It is never accepted as a caller-supplied argument, which prevents a malicious initiator from registering a commitment that does not match the merchant they declared. The stored commitment is immutable for the lifetime of the payment record.

### Verification

The commitment is checked at two points in the lifecycle:

- **During signature collection (`sign_multisig_payment`):** the contract recomputes the commitment from the stored payment record and compares it against the commitment embedded in the signed payload. A mismatch is rejected, ensuring the signer approved the same merchant the record points to.
- **During execution (`execute_multisig_payment`):** the contract re-derives the commitment from the record and confirms it still matches the stored value before releasing funds. This guards against storage corruption or partial writes and guarantees the transfer goes to the committed merchant.

### Example

```rust
// Compute the commitment for a payment to MERCHANT_ADDR with id "MS_X"
let commitment = MerchantCommitment::new(&merchant_address, &payment_id);
// commitment is a 32-byte SHA-256 digest stored on the payment record
```

See [Signature Format](signature-format.md) for the full payload layout, including where the commitment appears in the signed message.

## CLI Example

```bash
# 1. Initiate (2-of-2)
stellar contract invoke --id $CONTRACT_ID --source-account $INITIATOR --network testnet \
  -- initiate_multisig_payment \
  --initiator $INITIATOR_ADDR \
  --payment_id "MS_X" \
  --merchant_address $MERCHANT_ADDR \
  --token_address $TOKEN_ADDR \
  --amount 5000 \
  --signers '["'$SIGNER1_ADDR'", "'$SIGNER2_ADDR'"]' \
  --required_signatures 2

# 2. Sign (Signer 1)
stellar contract invoke --id $CONTRACT_ID --source-account $SIGNER1 --network testnet \
  -- sign_multisig_payment \
  --signer $SIGNER1_ADDR \
  --payment_id "MS_X" \
  --signature <sig1-bytes>

# 3. Sign (Signer 2)
stellar contract invoke --id $CONTRACT_ID --source-account $SIGNER2 --network testnet \
  -- sign_multisig_payment \
  --signer $SIGNER2_ADDR \
  --payment_id "MS_X" \
  --signature <sig2-bytes>

# 4. Execute
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER --network testnet \
  -- execute_multisig_payment --payer $PAYER_ADDR --payment_id "MS_X"
```
