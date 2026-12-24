# LumenFlow Architecture

This document describes the internal structure of the LumenFlow Soroban smart contract: module responsibilities, storage layout, auth model, and lifecycle diagrams.

---

## Module Responsibilities

```
contracts/lumenflow/src/
├── lib.rs        — All contract entry points (public API)
├── types.rs      — Shared data structures and enums
├── storage.rs    — Typed wrappers around Soroban persistent/instance storage
├── error.rs      — PaymentError enum (all typed error codes)
└── helper.rs     — Auth checks and input validation utilities
```

### `lib.rs`
The single contract struct `PaymentProcessingContract`. Every `#[contractimpl]` function is defined here. Functions delegate to `storage.rs` for reads/writes and `helper.rs` for auth/validation. No business logic lives outside this file.

### `types.rs`
Defines all `#[contracttype]` structs and enums used in storage and function signatures:
- `MerchantProfile`, `MerchantCategory`
- `PaymentRecord`, `PaymentStatus`, `PaymentFilter`, `SortField`, `SortOrder`, `StatusFilter`
- `RefundRecord`, `RefundStatus`
- `MultisigPayment`, `MultisigStatus`
- `GlobalStats`, `PaymentPage`, `BatchPaymentItem`

### `storage.rs`
Typed get/set helpers for every storage key. Centralises all `env.storage()` calls so `lib.rs` never touches raw storage keys directly. Key categories:

| Helper prefix | Storage type | Purpose |
|---|---|---|
| `get/set_admin` | Instance | Admin address |
| `get/set_merchant` | Persistent | Merchant profiles |
| `get/set_payment` | Persistent | Payment records |
| `get/set_refund` | Persistent | Refund records |
| `get/set_multisig` | Persistent | Multisig payment state |
| `get/set_global_stats` | Instance | Aggregate counters |
| `get/set_merchant_index` | Persistent | Per-merchant order ID list |
| `get/set_payer_index` | Persistent | Per-payer order ID list |
| `get/set_payer_nonce` | Persistent | Replay-protection counter |

Every `get_*` helper for a persistent key extends that entry's TTL after a successful read (see [TTL / Archival Policy](#ttl--archival-policy)).

### `error.rs`
`PaymentError` — a `#[contracterror]` enum. Every function returns `Result<T, PaymentError>`. No panics in contract code.

### `helper.rs`
- `require_admin` — reads admin from storage, calls `env.require_auth`
- `validate_string_len` — enforces max-length constraints on memo/reason fields
- `validate_amount` — rejects zero or negative amounts

---

## Storage Layout

LumenFlow uses two Soroban storage tiers:

**Instance storage** (shared contract lifetime, cheaper):
- `Admin` → `Address`
- `GlobalStats` → `GlobalStats`
- `MaxRefundsPerOrder` → `u32`
- `LargePaymentThreshold` → `i128`
- `PaymentCleanupPeriod` → `u64`

**Persistent storage** (per-key TTL, survives ledger archival):
- `Merchant(Address)` → `MerchantProfile`
- `Payment(String)` → `PaymentRecord`  *(keyed by order_id)*
- `Refund(String)` → `RefundRecord`  *(keyed by refund_id)*
- `Multisig(String)` → `MultisigPayment`  *(keyed by payment_id)*
- `MerchantIndex(Address)` → `Vec<String>`  *(order IDs for history)*
- `PayerIndex(Address)` → `Vec<String>`  *(order IDs for history)*
- `PayerNonce(Address)` → `u64`
- `AllowedToken(Address)` → `bool`

All persistent entries have their TTL extended on every read and write (see below).

---

## TTL / Archival Policy

Soroban persistent storage entries are archived once their TTL expires, so LumenFlow extends TTLs explicitly:

- **Single constant.** `LEDGERS_TO_LIVE` is defined once in `storage.rs` and referenced by every TTL extension. Do not hardcode ledger counts elsewhere.
- **Reads extend TTL.** Every `get_*` helper in `storage.rs` that reads a persistent key calls `extend_ttl` after a successful read. This includes read-only query paths such as `get_payment`, so active payment records are not archived merely because they are only being queried.
- **Writes extend TTL.** Every `set_*` helper for a persistent key also extends the TTL when writing, so newly created and updated entries start with a full TTL window.
- **Missing keys are not extended.** If a key is absent, the read returns `None` and no TTL extension is attempted (extending a non-existent entry would fail).
- **Temporary storage is not extended.** Payment request entries live in temporary storage and are intentionally left to expire; they are never TTL-extended.
- **Instance storage is not extended per key.** Instance storage shares the contract instance's lifetime and is not subject to per-key TTL extension.

---

## Storage TTL Extension Strategy

Soroban persistent entries are archived once their TTL (time-to-live, measured in ledgers) expires. Archived entries must be restored before they can be read, which is expensive and disruptive. LumenFlow therefore extends the TTL of every persistent key it writes, and re-extends it on hot read/write paths.

TTL values are expressed in **ledgers** (≈5 seconds per ledger on Stellar mainnet). The canonical constants live in `docs/storage-schema.md` (TTL constants table) and are mirrored in `contracts/lumenflow/src/storage.rs`. `extend_ttl(threshold, extend_to)` semantics:

- **Initial TTL** — the `extend_to` value applied immediately after a key is first written (via `env.storage().persistent().extend_ttl(key, threshold, extend_to)` or the `set_*` helper).
- **Extension threshold** — the first argument to `extend_ttl`. When the remaining TTL drops below this value, the entry is eligible for extension.
- **Extension amount** — the second argument to `extend_ttl` (`extend_to`). The new TTL is set to this many ledgers from the current ledger.

### Persistent key categories

| Key category | Storage key | Initial TTL | Extension threshold | Extension amount (`extend_to`) | Extension trigger(s) in `lib.rs` |
|---|---|---|---|---|---|
| Merchant profiles | `Merchant(Address)` | `MERCHANT_TTL` | `MERCHANT_THRESHOLD` | `MERCHANT_TTL` | `register_merchant`, `update_merchant`, `process_payment_with_signature`, `process_payment_with_nonce` |
| Payment records | `Payment(String)` | `PAYMENT_TTL` | `PAYMENT_THRESHOLD` | `PAYMENT_TTL` | `process_payment_with_signature`, `process_payment_with_nonce`, `initiate_refund`, `execute_refund`, `archive_payment_record` |
| Refund records | `Refund(String)` | `REFUND_TTL` | `REFUND_THRESHOLD` | `REFUND_TTL` | `initiate_refund`, `approve_refund`, `reject_refund`, `execute_refund` |
| Multisig payments | `Multisig(String)` | `MULTISIG_TTL` | `MULTISIG_THRESHOLD` | `MULTISIG_TTL` | `initiate_multisig_payment`, `sign_multisig_payment`, `execute_multisig_payment` |
| Escrows | `Escrow(String)` | `ESCROW_TTL` | `ESCROW_THRESHOLD` | `ESCROW_TTL` | `create_escrow`, `release_escrow`, `refund_escrow` |
| Subscriptions | `Subscription(String)` | `SUBSCRIPTION_TTL` | `SUBSCRIPTION_THRESHOLD` | `SUBSCRIPTION_TTL` | `create_subscription`, `charge_subscription`, `cancel_subscription` |
| Subscription reserves | `SubscriptionReserve(String)` | `SUBSCRIPTION_TTL` | `SUBSCRIPTION_THRESHOLD` | `SUBSCRIPTION_TTL` | `charge_subscription`, `cancel_subscription` |
| Payment requests | `PaymentRequest(String)` | `PAYMENT_REQUEST_TTL` | `PAYMENT_REQUEST_THRESHOLD` | `PAYMENT_REQUEST_TTL` | `create_payment_request`, `fulfill_payment_request`, `cancel_payment_request` |
| Payer nonces | `PayerNonce(Address)` | `NONCE_TTL` | `NONCE_THRESHOLD` | `NONCE_TTL` | `process_payment_with_nonce` |
| Merchant index | `MerchantIndex(Address)` | `INDEX_TTL` | `INDEX_THRESHOLD` | `INDEX_TTL` | `process_payment_with_signature`, `process_payment_with_nonce`, `archive_payment_record` |
| Payer index | `PayerIndex(Address)` | `INDEX_TTL` | `INDEX_THRESHOLD` | `INDEX_TTL` | `process_payment_with_signature`, `process_payment_with_nonce`, `archive_payment_record` |
| Audit entries | `AuditEntry(u64)` | `AUDIT_TTL` | `AUDIT_THRESHOLD` | `AUDIT_TTL` | `record_audit_entry` (append-only; extended on write) |
| Disputes | `Dispute(String)` | `DISPUTE_TTL` | `DISPUTE_THRESHOLD` | `DISPUTE_TTL` | `open_dispute`, `resolve_dispute` |
| Commitments | `Commitment(String)` | `COMMITMENT_TTL` | `COMMITMENT_THRESHOLD` | `COMMITMENT_TTL` | `create_commitment`, `settle_commitment` |
| Allowed tokens | `AllowedToken(Address)` | `TOKEN_TTL` | `TOKEN_THRESHOLD` | `TOKEN_TTL` | `add_allowed_token`, `remove_allowed_token` |

### Instance storage

Instance storage shares the contract instance's TTL and is extended whenever the contract instance is bumped. Keys: `Admin`, `GlobalStats`, `MaxRefundsPerOrder`, `LargePaymentThreshold`, `PaymentCleanupPeriod`. These are extended implicitly by any state-changing entrypoint that writes instance storage; no per-key extension is required.

### Known gaps

The following persistent keys are written by `storage.rs` but currently have **no explicit `extend_ttl` call** in `lib.rs`. They must be fixed in the `storage.rs` step by adding extension inside the corresponding `set_*` helper:

- `AuditEntry(u64)` — written by `record_audit_entry`; no extension on write.
- `Commitment(String)` — written by `create_commitment`; extension only on `settle_commitment`.
- `SubscriptionReserve(String)` — written by `charge_subscription`; no extension on write.

Unit tests in `contracts/lumenflow/src/test.rs` assert that each category's TTL is extended after the triggering entrypoint runs (see `test_ttl_*` cases).

---

## Auth Model

See also [`docs/auth-model.md`](auth-model.md) for full details.

| Operation | Required auth |
|---|---|
| `set_admin` | None (one-time, first caller) |
| `register_merchant` | `merchant_address` |
| `deactivate_merchant` | admin |
| `process_payment_with_signature` | `payer` |
| `initiate_refund` | `payer` or `merchant` |
| `approve_refund` / `reject_refund` | `merchant` or admin |
| `execute_refund` | merchant of the original payment |
| `initiate_multisig_payment` | `initiator` |
| `sign_multisig_payment` | `signer` (must be in signers list) |
| `execute_multisig_payment` | `payer` (initiator) |
| `get_global_payment_stats` | admin |
| `archive_payment_record` | admin |
| `cleanup_expired_payments` | admin |

Auth is enforced via `env.require_auth(&address)` inside `helper::require_admin` or inline in `lib.rs`. `mock_all_auths()` is used in tests to bypass Soroban's auth engine.

---

## Refund State Machine

```mermaid
stateDiagram-v2
    [*] --> Pending : initiate_refund
    Pending --> Approved : approve_refund (merchant/admin)
    Pending --> Rejected : reject_refund (merchant/admin)
    Approved --> Completed : execute_refund (merchant)
    Rejected --> [*]
    Completed --> [*]
```

Rules:
- Window: 30 days from `paid_at` timestamp
- Partial refunds allowed; cumulative total ≤ original amount
- Max concurrent refunds per order enforced by `MaxRefundsPerOrder` (default 5)
- Payment status transitions: `Completed` → `PartiallyRefunded` → `FullyRefunded`

---

## Multisig Payment Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Pending : initiate_multisig_payment
    Pending --> Pending : sign_multisig_payment (threshold not yet met)
    Pending --> Executed : execute_multisig_payment (threshold met)
    Executed --> [*]
```

Rules:
- `signers` list and `required_signatures` threshold set at initiation
- Each signer calls `sign_multisig_payment` once; duplicate signing is rejected
- `execute_multisig_payment` fails with `InsufficientSignatures` if threshold not met
- On execution, a `PaymentRecord` is written and indexed in merchant/payer history

---

## Payment History Indexing

History queries are O(n) scans over in-contract index vectors:

1. `MerchantIndex(merchant)` and `PayerIndex(payer)` store ordered lists of `order_id` strings.
2. `get_merchant_payment_history` / `get_payer_payment_history` load the index, apply filters, sort, and paginate using cursor-based pagination (cursor = last seen `order_id`).
3. Max page size: 100 results.

---

## Replay Protection

`process_payment_with_nonce` uses a per-payer `PayerNonce` counter stored in persistent storage. The caller must supply the current nonce; the contract increments it on success. Mismatched nonces return `InvalidNonce`.

`process_payment_with_signature` uses `order_id` uniqueness (duplicate order IDs return `PaymentAlreadyExists`) combined with ed25519 signature verification over the payment payload.

---

## Event Emission

Every state-changing operation emits a Soroban event with topic `["lumenflow", "<event_name>"]`. See [`docs/events-reference.md`](events-reference.md) for full payload schemas.

---

## Security: Checks-Effects-Interactions

LumenFlow follows the checks-effects-interactions pattern adapted for Soroban (issue #1507). **All state writes and status flags must be committed before any external token transfer.** Token calls (SAC `transfer`/`transfer_from`) are treated as untrusted external interactions: they may re-enter, fail, or be observed by other contracts, so the contract must never leave state in a non-final form across a token call.

Rule:
1. **Checks** — validate auth, amounts, limits, and status transitions.
2. **Effects** — write the payment/refund record, update status flags, indexes, and counters.
3. **Interactions** — perform the token transfer last.

If a token transfer fails after effects are written, the whole transaction reverts, so the committed state is never left inconsistent.

Audited entrypoints (state-then-transfer ordering verified, violations corrected with code comments referencing #1507):
- `process_payment` / `process_payment_with_nonce` / `process_payment_with_signature`
- `create_escrow`
- `execute_refund`
- `execute_multisig_payment`
- `batch_process_payments`

Regression tests cover each corrected path, asserting that the payment/refund record and status are final before the token transfer is invoked and that a failing transfer reverts all state.

### Per-merchant payment limit (issue #1592)

`MerchantProfile.max_payment_amount` is an optional `i128` (`None` = no limit). It is set via the admin entrypoint `set_merchant_payment_limit(merchant, limit)`. During `process_payment`, after auth and amount validation and before any state write or token transfer, the contract returns `PaymentError::ExceedsMerchantLimit` if the payment amount exceeds the merchant's configured limit.

### Supported non-native token: USDC (issue #1576)

USDC on Stellar is the first supported non-native token. It is added to the allowlist via `add_allowed_token(USDC_ADDRESS)` in the deploy script. SAC addresses:

| Network | USDC SAC address |
|---|---|
| Mainnet | `CCW67TSZV3SSS2HXMBQ5JFGCKJNXKZM7UQUWUZPUTHXSTZLEO7SJMI75` |
| Testnet | `CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA` |

Refunds to a clawback-frozen address are handled by the refund flow and surface the corresponding token error; this is covered by tests. The dashboard and UI display the USDC symbol with 7 decimal places.

---

## Data Flow Diagram

The diagram shows payment initiation and signature verification, followed by event monitoring and merchant webhook delivery.

```mermaid
flowchart TD
    FE[Frontend]
    SDK[LumenFlow SDK / Stellar SDK]
    WALLET[Wallet]
    RPC[Soroban RPC]
    CONTRACT[LumenFlow contract]
    STORAGE[(Soroban contract storage)]
    EVENTS[Soroban events]
    INDEXER[Horizon event stream]
    MONITOR[Monitoring and alerting]
    WEBHOOK[Merchant webhook service]
    MERCHANT[Merchant systems]

    FE -->|payment details and request| SDK
    SDK -->|canonical payment payload| WALLET
    WALLET -->|signature and signed transaction| SDK
    SDK -->|submit transaction| RPC
    RPC -->|invoke contract| CONTRACT
    CONTRACT -->|verify payer signature| CONTRACT
    CONTRACT -->|read and write payment record| STORAGE
    CONTRACT -->|payment result| RPC
    RPC -->|result or error| SDK
    SDK -->|receipt status| FE

    CONTRACT -->|emit payment and refund events| EVENTS
    EVENTS -->|ledger event data| INDEXER
    INDEXER -->|event stream| MONITOR
    INDEXER -->|matching merchant events| WEBHOOK
    WEBHOOK -->|HTTPS event notification| MERCHANT
```

Payment signatures cover the canonical payload described in [`signature-format.md`](signature-format.md). The contract verifies the signature before recording the payment. State-changing calls emit Soroban events; off-chain monitoring and merchant webhook consumers receive those events through the event stream. See [`events-reference.md`](events-reference.md), [`monitoring.md`](monitoring.md), and [`webhook-integration.md`](webhook-integration.md) for event schemas and integration details.

---

## Optional Stellar Turret Integration (Off-Chain Pre-Flight Checks)

Large batch payments (`batch_process_payments`) can require expensive validation — per-item fee computation, merchant limit checks, allowlist lookups, and eligibility rules — that would be costly or exceed Soroban resource limits if performed on-chain for every item. LumenFlow therefore supports an **optional** Stellar Turret integration that performs a pre-flight validation of a batch payment payload off-chain before the transaction is submitted.

The Turret is strictly advisory: it never replaces on-chain enforcement. The contract remains the source of truth and re-validates every item during `batch_process_payments`.

### Configuration

The integration is disabled by default and is configured entirely on the client side (SDK):

| Setting | Description |
|---|---|
| `turretEndpoint` | Base URL of the deployed Turret function (e.g. `https://turret.example.com/batch-validate`). When unset, no Turret call is made. |
| `turretTimeoutMs` | Request timeout for the pre-flight call (default `3000`). |
| `turretRequired` | When `false` (default), any Turret failure falls back to local validation. When `true`, a Turret failure aborts the batch before submission. |

No contract storage or admin entrypoint is required; the Turret is an off-chain service and is not part of the contract's auth model.

### Request / Response Flow

```mermaid
sequenceDiagram
    participant App as Application
    participant SDK as LumenFlow SDK
    participant Turret as Stellar Turret
    participant RPC as Soroban RPC
    participant Contract as LumenFlow contract

    App->>SDK: validateBatchPayment(items)
    alt Turret configured
        SDK->>Turret: POST batch payload (items, merchant, payer)
        Turret-->>SDK: { valid, errors[], warnings[], estimatedFee }
        SDK->>SDK: merge Turret result with local validation
    else Turret not configured
        SDK->>SDK: local validation only
    end
    SDK-->>App: BatchValidationResult
    App->>SDK: batch_process_payments(items)
    SDK->>RPC: submit transaction
    RPC->>Contract: invoke batch_process_payments
    Contract->>Contract: re-validate every item on-chain
    Contract-->>RPC: result or PaymentError
```

1. `validateBatchPayment` serialises the batch payload into the canonical batch format (same fields the contract consumes: `order_id`, `payer`, `merchant`, `amount`, `token`, `memo`).
2. If `turretEndpoint` is configured, the SDK `POST`s the payload and awaits a JSON response within `turretTimeoutMs`.
3. The Turret function validates the payload (fee estimation, merchant limit checks, token allowlist, duplicate `order_id` detection, amount bounds) and returns a structured result.
4. The SDK merges the Turret result with its own local validation and returns a `BatchValidationResult` to the caller.
5. The caller submits the batch; the contract independently re-validates all items on-chain and rejects the batch with the appropriate `PaymentError` if anything is invalid.

### Fallback to Local / On-Chain Validation

- **Turret not configured** — `validateBatchPayment` performs local validation only (shape checks, positive amounts, duplicate `order_id` detection, string length limits) and returns the same `BatchValidationResult` shape.
- **Turret unreachable, slow, or returning an error** — when `turretRequired` is `false`, the SDK logs the failure, marks the result `turretUsed: false`, and returns the local validation result. The batch can still be submitted; the contract enforces all rules.
- **Turret reports invalid items** — the SDK surfaces the Turret's `errors[]` alongside local errors. Submission is left to the caller's discretion; the contract will reject invalid batches regardless.
- **On-chain validation is always authoritative** — a Turret "valid" response never bypasses contract checks. Any divergence between Turret and contract results is resolved in favour of the contract.

### Failure Modes

| Failure | Behaviour |
|---|---|
| Turret endpoint unset | Local validation only; no network call. |
| DNS / connection error | Treated as Turret unavailable; fallback to local validation unless `turretRequired` is `true`. |
| Timeout (`turretTimeoutMs` exceeded) | Request aborted; fallback to local validation unless `turretRequired` is `true`. |
| Non-2xx HTTP status | Treated as Turret unavailable; fallback as above. |
| Malformed / unparseable JSON response | Treated as Turret unavailable; fallback as above. |
| Turret returns `valid: false` | Errors surfaced to caller; no automatic abort. |
| Turret result disagrees with contract | Contract result wins; the transaction reverts with the contract's `PaymentError`. |

Because the Turret is advisory, its availability never affects the correctness or liveness of on-chain payment processing.
