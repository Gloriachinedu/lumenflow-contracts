# LumenFlow Contract API Reference

This document is the authoritative reference for every public function exposed by the `PaymentProcessingContract` on Soroban.

Each entry includes the function signature, a description, a parameter table, return type, and error codes. Error codes link to the full error catalogue in [docs/errors.md](errors.md).

> **Note:** This reference is derived from the inline Rustdoc comments in `contracts/lumenflow/src/lib.rs`. To regenerate HTML docs locally run:
> ```bash
> cargo doc --package lumenflow --open
> ```

> **Upcoming: Python SDK** — A Python SDK is on the roadmap. The proposed API surface (`LumenFlowClient`, `process_payment`, `get_payment`, `list_payments`) is documented in the [Python SDK reference stub](python-sdk.md). The SDK is not yet implemented; we welcome feedback on the desired API shape in the linked GitHub Discussion.

---

## Table of Contents

1. [Error Responses](#error-responses)
2. [Versioning](#versioning)
3. [Admin](#admin)
4. [Merchant API Keys](#merchant-api-keys)
5. [Merchant Management](#merchant-management)
6. [Payment Processing](#payment-processing)
7. [Payment History Queries](#payment-history-queries)
8. [Refunds](#refunds)
9. [Multi-Signature Payments](#multi-signature-payments)
10. [Subscriptions](#subscriptions)
11. [Payment Requests](#payment-requests)
12. [Data Types](#data-types)

---

## Error Responses

All API error responses use the [RFC 7807 Problem Details](https://www.rfc-editor.org/rfc/rfc7807) format with the media type `application/problem+json`. Every error response has the same JSON shape, regardless of which endpoint or error code produced it.

### Problem Details fields

| Field      | Type     | Required | Description |
|------------|----------|----------|-------------|
| `type`     | `String` | Yes      | A URI pointing to documentation for this error. See the [problem type URIs](#problem-type-uris) table below. |
| `title`    | `String` | Yes      | A short, human-readable summary of the problem type. Stable for a given `type`. |
| `status`   | `u32`    | Yes      | The HTTP status code generated for this occurrence of the problem. |
| `detail`   | `String` | Yes      | A human-readable explanation specific to this occurrence of the problem. |
| `instance` | `String` | Yes      | The correlation ID for the request (also returned in the `X-Correlation-ID` response header). Use this value when contacting support or searching logs. |

### Example error payload

```http
HTTP/1.1 404 Not Found
Content-Type: application/problem+json
X-Correlation-ID: 01HZX9F2C4A7B8E1D3F5061728394A5B

{
  "type": "https://docs.lumenflow.io/errors/payment-not-found",
  "title": "Payment Not Found",
  "status": 404,
  "detail": "No payment exists with order_id \"ORDER-001\".",
  "instance": "01HZX9F2C4A7B8E1D3F5061728394A5B"
}
```

### Problem type URIs

Each error code maps to a stable documentation URI. Clients should branch on `type` (not on `title` or `detail`, which are human-readable and may change).

| Problem type URI | Error code | Name | HTTP status |
|------------------|------------|------|-------------|
| `https://docs.lumenflow.io/errors/unauthorized` | 1 | `Unauthorized` | 401 |
| `https://docs.lumenflow.io/errors/admin-already-set` | 2 | `AdminAlreadySet` | 409 |
| `https://docs.lumenflow.io/errors/invalid-admin-address` | 3 | `InvalidAdminAddress` | 400 |
| `https://docs.lumenflow.io/errors/invalid-nonce` | 4 | `InvalidNonce` | 400 |
| `https://docs.lumenflow.io/errors/merchant-not-found` | 10 | `MerchantNotFound` | 404 |
| `https://docs.lumenflow.io/errors/merchant-already-registered` | 11 | `MerchantAlreadyRegistered` | 409 |
| `https://docs.lumenflow.io/errors/merchant-inactive` | 12 | `MerchantInactive` | 403 |
| `https://docs.lumenflow.io/errors/payment-not-found` | 20 | `PaymentNotFound` | 404 |
| `https://docs.lumenflow.io/errors/payment-already-exists` | 21 | `PaymentAlreadyExists` | 409 |
| `https://docs.lumenflow.io/errors/invalid-amount` | 22 | `InvalidAmount` | 400 |
| `https://docs.lumenflow.io/errors/invalid-signature` | 23 | `InvalidSignature` | 400 |
| `https://docs.lumenflow.io/errors/payment-expired` | 24 | `PaymentExpired` | 410 |
| `https://docs.lumenflow.io/errors/insufficient-balance` | 25 | `InsufficientBalance` | 402 |
| `https://docs.lumenflow.io/errors/token-not-allowed` | 26 | `TokenNotAllowed` | 400 |
| `https://docs.lumenflow.io/errors/refund-not-found` | 30 | `RefundNotFound` | 404 |
| `https://docs.lumenflow.io/errors/refund-already-exists` | 31 | `RefundAlreadyExists` | 409 |
| `https://docs.lumenflow.io/errors/refund-window-expired` | 32 | `RefundWindowExpired` | 410 |
| `https://docs.lumenflow.io/errors/refund-exceeds-original` | 33 | `RefundExceedsOriginal` | 400 |
| `https://docs.lumenflow.io/errors/refund-not-approved` | 34 | `RefundNotApproved` | 409 |
| `https://docs.lumenflow.io/errors/refund-already-completed` | 35 | `RefundAlreadyCompleted` | 409 |
| `https://docs.lumenflow.io/errors/too-many-refunds` | 36 | `TooManyRefunds` | 429 |
| `https://docs.lumenflow.io/errors/multisig-not-found` | 40 | `MultisigNotFound` | 404 |
| `https://docs.lumenflow.io/errors/multisig-already-signed` | 41 | `MultisigAlreadySigned` | 409 |
| `https://docs.lumenflow.io/errors/multisig-already-executed` | 42 | `MultisigAlreadyExecuted` | 409 |
| `https://docs.lumenflow.io/errors/insufficient-signatures` | 43 | `InsufficientSignatures` | 400 |
| `https://docs.lumenflow.io/errors/multisig-already-cancelled` | 44 | `MultisigAlreadyCancelled` | 409 |
| `https://docs.lumenflow.io/errors/invalid-input` | 50 | `InvalidInput` | 400 |
| `https://docs.lumenflow.io/errors/arbiter-already-assigned` | 51 | `ArbiterAlreadyAssigned` | 409 |
| `https://docs.lumenflow.io/errors/arbiter-not-assigned` | 52 | `ArbiterNotAssigned` | 409 |
| `https://docs.lumenflow.io/errors/dispute-already-resolved` | 53 | `DisputeAlreadyResolved` | 409 |
| `https://docs.lumenflow.io/errors/batch-size-exceeded` | 54 | `BatchSizeExceeded` | 400 |
| `https://docs.lumenflow.io/errors/subscription-plan-already-exists` | 60 | `SubscriptionPlanAlreadyExists` | 409 |
| `https://docs.lumenflow.io/errors/subscription-already-exists` | 61 | `SubscriptionAlreadyExists` | 409 |
| `https://docs.lumenflow.io/errors/subscription-plan-not-found` | 62 | `SubscriptionPlanNotFound` | 404 |
| `https://docs.lumenflow.io/errors/subscription-not-found` | 63 | `SubscriptionNotFound` | 404 |
| `https://docs.lumenflow.io/errors/subscription-not-active` | 64 | `SubscriptionNotActive` | 409 |
| `https://docs.lumenflow.io/errors/subscription-max-cycles-reached` | 65 | `SubscriptionMaxCyclesReached` | 409 |
| `https://docs.lumenflow.io/errors/subscription-interval-not-elapsed` | 66 | `SubscriptionIntervalNotElapsed` | 409 |
| `https://docs.lumenflow.io/errors/contract-paused` | 70 | `ContractPaused` | 503 |

For the full error catalogue, including conditions and remediation guidance, see [docs/errors.md](errors.md).

### SDK error mapping

The SDK error mapper consumes the `type` field to produce typed exceptions. Applications should not parse `title` or `detail`; instead, match on `type` (or the SDK exception class derived from it) and log `instance` for correlation.

---

## Versioning

### `get_contract_version`

```rust
pub fn get_contract_version(env: Env) -> String
```

Returns the deployed contract version string (matches `CARGO_PKG_VERSION`).

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| *(none)*  | —    | —        | —           |

**Returns:** `String` — semver version, e.g. `"1.0.0"`.

**Errors:** None.

---

## Admin

### `set_admin`

```rust
pub fn set_admin(env: Env, admin: Address) -> Result<(), PaymentError>
```

One-time admin initialisation. Can only be called once; subsequent calls fail with [`AdminAlreadySet`](errors.md#auth-errors).

| Parameter | Type      | Required | Constraints                   | Example |
|-----------|-----------|----------|-------------------------------|---------|
| `admin`   | `Address` | Yes      | Must not be a contract address | `GABC…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 2 | [`AdminAlreadySet`](errors.md#auth-errors) | An admin has already been configured. |
| 3 | [`InvalidAdminAddress`](errors.md#auth-errors) | `admin` is a contract address. |

---

### `transfer_admin`

```rust
pub fn transfer_admin(env: Env, current_admin: Address, new_admin: Address) -> Result<(), PaymentError>
```

Transfer admin rights to a new address. The current admin must sign the call.

| Parameter       | Type      | Required | Example |
|-----------------|-----------|----------|---------|
| `current_admin` | `Address` | Yes      | `GABC…` |
| `new_admin`     | `Address` | Yes      | `GXYZ…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `current_admin` is not the configured administrator. |

---

### `set_payment_cleanup_period`

```rust
pub fn set_payment_cleanup_period(env: Env, admin: Address, period: u64) -> Result<(), PaymentError>
```

Set the minimum age in seconds a payment must reach before it is eligible for removal by [`cleanup_expired_payments`](#cleanup_expired_payments).

| Parameter | Type      | Required | Constraints | Example |
|-----------|-----------|----------|-------------|---------|
| `admin`   | `Address` | Yes      | Must be the administrator | `GABC…` |
| `period`  | `u64`     | Yes      | Seconds; e.g. `7776000` = 90 days | `7776000` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `set_platform_fee`

```rust
pub fn set_platform_fee(env: Env, admin: Address, fee_bps: u32, fee_recipient: Address) -> Result<(), PaymentError>
```

Set the platform fee in basis points and the fee recipient address. The fee is deducted from each payment processed via [`process_payment_with_signature`](#process_payment_with_signature).

| Parameter       | Type      | Required | Constraints | Example |
|-----------------|-----------|----------|-------------|---------|
| `admin`         | `Address` | Yes      | Must be the administrator | `GABC…` |
| `fee_bps`       | `u32`     | Yes      | Basis points; `100` = 1% | `50` |
| `fee_recipient` | `Address` | Yes      | Valid Stellar address | `GFEE…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `set_large_payment_threshold`

```rust
pub fn set_large_payment_threshold(env: Env, admin: Address, threshold: i128) -> Result<(), PaymentError>
```

Set the threshold for unusually large payments. Payments at or above this amount emit a `lumenflow/suspicious_activity` event.

| Parameter   | Type      | Required | Constraints | Example |
|-------------|-----------|----------|-------------|---------|
| `admin`     | `Address` | Yes      | Must be the administrator | `GABC…` |
| `threshold` | `i128`    | Yes      | Must be positive | `1000000000` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `threshold` is not positive. |

---

### `add_allowed_token`

```rust
pub fn add_allowed_token(env: Env, admin: Address, token: Address) -> Result<(), PaymentError>
```

Add a token contract address to the payment allow-list. Admin only.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes      | `GABC…` |
| `token`   | `Address` | Yes      | `CTOKEN…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `remove_allowed_token`

```rust
pub fn remove_allowed_token(env: Env, admin: Address, token: Address) -> Result<(), PaymentError>
```

Remove a token contract address from the payment allow-list. Admin only.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes      | `GABC…` |
| `token`   | `Address` | Yes      | `CTOKEN…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `set_multisig_expiry_duration`

```rust
pub fn set_multisig_expiry_duration(env: Env, admin: Address, duration: u64) -> Result<(), PaymentError>
```

Set the default expiry duration (seconds) for new multisig payments. Admin only.

| Parameter  | Type      | Required | Constraints | Example |
|------------|-----------|----------|-------------|---------|
| `admin`    | `Address` | Yes      | Must be the administrator | `GABC…` |
| `duration` | `u64`     | Yes      | Must be > 0 | `86400` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `duration` is 0. |

---

### `set_refund_window`

```rust
pub fn set_refund_window(env: Env, admin: Address, window_secs: u64) -> Result<(), PaymentError>
```

Override the refund window (default: 30 days = `2592000` seconds). Admin only.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `admin`      | `Address` | Yes      | `GABC…` |
| `window_secs`| `u64`     | Yes      | `2592000` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `set_min_refund_amount`

```rust
pub fn set_min_refund_amount(env: Env, admin: Address, amount: i128) -> Result<(), PaymentError>
```

Override the minimum refund amount (default: 100 stroops). Admin only.

| Parameter | Type      | Required | Constraints | Example |
|-----------|-----------|----------|-------------|---------|
| `admin`   | `Address` | Yes      | Must be the administrator | `GABC…` |
| `amount`  | `i128`    | Yes      | Must be positive | `100` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |

---

### `pause_contract`

```rust
pub fn pause_contract(env: Env, admin: Address) -> Result<(), PaymentError>
```

Pause the contract. All state-mutating functions return [`ContractPaused`](errors.md#general-errors) while paused. Admin only.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes      | `GABC…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `unpause_contract`

```rust
pub fn unpause_contract(env: Env, admin: Address) -> Result<(), PaymentError>
```

Unpause the contract. Admin only.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes      | `GABC…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

### `assign_arbiter`

> **Issue #1575** — Decentralized dispute resolution v1.

```rust
pub fn assign_arbiter(
    env: Env,
    admin: Address,
    dispute_id: String,
    arbiter: Address,
) -> Result<(), PaymentError>
```

Designate a third-party arbiter for an open dispute. The assigned arbiter is the only address permitted to call [`arbiter_vote`](#arbiter_vote) for that dispute. Admin only. Emits `lumenflow/arbiter_assigned` and appends an `AssignArbiter` entry to the admin audit log.

| Parameter    | Type      | Required | Constraints | Example |
|--------------|-----------|----------|-------------|---------|
| `admin`      | `Address` | Yes      | Must be the configured administrator; must sign | `GABC…` |
| `dispute_id` | `String`  | Yes      | Non-empty; must reference an open dispute | `"DISPUTE-001"` |
| `arbiter`    | `Address` | Yes      | Must not be a contract address; must not be the payer or merchant of the disputed payment | `GARBITER…` |

**Returns:** `()` on success.

**Events:** `lumenflow/arbiter_assigned` — topics `(symbol_short!("arbiter"), symbol_short!("assigned"))`, data `(dispute_id, arbiter, admin)`.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 3 | [`InvalidAdminAddress`](errors.md#auth-errors) | `arbiter` is a contract address. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `dispute_id` is empty or does not reference an open dispute. |
| 51 | [`ArbiterAlreadyAssigned`](errors.md#dispute-errors) | An arbiter is already assigned to `dispute_id`. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `arbiter_vote`

> **Issue #1575** — Decentralized dispute resolution v1.

```rust
pub fn arbiter_vote(
    env: Env,
    arbiter: Address,
    dispute_id: String,
    release_to_merchant: bool,
) -> Result<(), PaymentError>
```

Cast the assigned arbiter's binding vote on a dispute. The vote is final and immediately settles the dispute: `release_to_merchant = true` releases the escrowed funds to the merchant, `false` refunds the payer. Only the arbiter assigned via [`assign_arbiter`](#assign_arbiter) may call this, and only once per dispute. Emits `lumenflow/arbiter_voted` followed by `lumenflow/dispute_resolved`.

| Parameter             | Type      | Required | Constraints | Example |
|-----------------------|-----------|----------|-------------|---------|
| `arbiter`             | `Address` | Yes      | Must be the arbiter assigned to `dispute_id`; must sign | `GARBITER…` |
| `dispute_id`          | `String`  | Yes      | Non-empty; must reference an open dispute with an assigned arbiter | `"DISPUTE-001"` |
| `release_to_merchant` | `bool`    | Yes      | `true` = release to merchant, `false` = refund payer | `true` |

**Returns:** `()` on success.

**Events:**

- `lumenflow/arbiter_voted` — topics `(symbol_short!("arbiter"), symbol_short!("voted"))`, data `(dispute_id, arbiter, release_to_merchant)`.
- `lumenflow/dispute_resolved` — topics `(symbol_short!("dispute"), symbol_short!("resolved"))`, data `(dispute_id, release_to_merchant, amount)`.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `arbiter` is not the arbiter assigned to `dispute_id`. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `dispute_id` is empty or does not reference an open dispute. |
| 52 | [`ArbiterNotAssigned`](errors.md#dispute-errors) | No arbiter has been assigned to `dispute_id`. |
| 53 | [`DisputeAlreadyResolved`](errors.md#dispute-errors) | The dispute has already been resolved. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | The disputed payment no longer exists. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `get_admin_audit_log`

> **Issue #1115** — Structured audit log for all admin actions.

```rust
pub fn get_admin_audit_log(
    env: Env,
    admin: Address,
    from_ledger: u32,
    to_ledger: u32,
    limit: u32,
) -> Result<Vec<AdminAuditEntry>, PaymentError>
```

Query the append-only admin audit log. Returns up to `limit` entries (newest first) whose `ledger_sequence` falls within the inclusive range `[from_ledger, to_ledger]`.

The audit log captures every privileged admin action with a tamper-evident on-chain record. Entries are **write-once** — they cannot be modified or deleted. When the log grows beyond the configured maximum (`AdminAuditMaxEntries`, default 10 000), the oldest entries are evicted automatically in FIFO order to bound storage growth.

#### Parameters

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `admin` | `Address` | Yes | Must be the configured contract administrator. Must sign the call. |
| `from_ledger` | `u32` | Yes | Start of the ledger sequence range (inclusive). |
| `to_ledger` | `u32` | Yes | End of the ledger sequence range (inclusive). Pass `4294967295` (`u32::MAX`) for open-ended queries. |
| `limit` | `u32` | Yes | Maximum entries to return. Capped at 100. |

#### Returns

`Vec<AdminAuditEntry>` — entries in newest-first order (highest `ledger_sequence` first).

#### Errors

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 4 | [`InvalidInput`](errors.md#validation-errors) | `from_ledger > to_ledger` or `limit` is 0. |

#### `AdminAuditEntry` fields

| Field | Type | Description |
|-------|------|-------------|
| `index` | `u32` | Sequential log index (0-based, monotonically increasing). |
| `action` | `AdminActionType` | Enum identifying which admin function was called (see below). |
| `caller` | `Address` | Admin address that performed the action. |
| `params` | `String` | Human-readable summary of key parameters for the action. |
| `timestamp` | `u64` | Unix ledger timestamp at the time of the action. |
| `ledger_sequence` | `u32` | Ledger sequence number at the time of the action. |

#### `AdminActionType` values

| Variant | Triggered by |
|---------|-------------|
| `SetAdmin` | `set_admin` |
| `TransferAdmin` | `transfer_admin` |
| `PauseContract` | `pause_contract` |
| `UnpauseContract` | `unpause_contract` |
| `AddAllowedToken` | `add_allowed_token` |
| `RemoveAllowedToken` | `remove_allowed_token` |
| `SetPlatformFee` | `set_platform_fee` |
| `SetLargePaymentThreshold` | `set_large_payment_threshold` |
| `SetPaymentCleanupPeriod` | `set_payment_cleanup_period` |
| `SetMultisigExpiryDuration` | `set_multisig_expiry_duration` |
| `SetRefundWindow` | `set_refund_window` |
| `SetMinRefundAmount` | `set_min_refund_amount` |
| `DeactivateMerchant` | `deactivate_merchant` |
| `ReactivateMerchant` | `reactivate_merchant` |
| `VerifyMerchant` | `verify_merchant` |
| `UnverifyMerchant` | `unverify_merchant` |
| `ArchivePaymentRecord` | `archive_payment_record` |
| `CleanupExpiredPayments` | `cleanup_expired_payments` |
| `SetPauseGuardians` | `set_pause_guardians` |
| `UpgradeContract` | `upgrade` |
| `ConfirmMerchantDataDeletion` | `confirm_merchant_data_deletion` |
| `AssignArbiter` | `assign_arbiter` |
| `RemoveArbiter` | `remove_arbiter` |
| `Other` | Any admin action not listed above. |

#### Access control

Only the configured admin may call this function. Attempts by any other address will fail with `Unauthorized`.

#### CLI example

```bash
# Fetch the 20 most recent audit log entries from any ledger
stellar contract invoke \
  --id $CONTRACT_ID \
  --source-account $ADMIN_KEY \
  --network $NETWORK \
  -- get_admin_audit_log \
  --admin $ADMIN_ADDR \
  --from_ledger 0 \
  --to_ledger 4294967295 \
  --limit 20
```

---

## Merchant API Keys

> **Issue #1627** — Per-merchant API key authentication for the dashboard API.

The merchant dashboard API is protected by per-merchant API keys. Every dashboard request must present a key scoped to the merchant whose data is being accessed; a key issued for one merchant cannot read another merchant's data.

### Authentication

Pass the key in the `Authorization` header using the `Bearer` scheme:

```http
GET /dashboard/payments HTTP/1.1
Authorization: Bearer lf_live_9f2c4a7b8e1d3f5061728394a5b6c7d8
```

Requests with a missing, malformed, unknown, or revoked key are rejected with `401 Unauthorized`. Requests whose key is valid but scoped to a different merchant are rejected with `403 Forbidden`.

### Rate limiting

Each API key is independently rate limited to **100 requests per minute**. The limit is applied per key, not per merchant address, so rotating keys does not share a budget. When the limit is exceeded the API responds with `429 Too Many Requests` and a `Retry-After` header indicating how many seconds to wait before retrying.

```http
HTTP/1.1 429 Too Many Requests
Retry-After: 12
```

| Status | Condition |
|--------|-----------|
| `401 Unauthorized` | Key missing, malformed, unknown, or revoked. |
| `403 Forbidden` | Key is valid but not scoped to the requested merchant. |
| `429 Too Many Requests` | More than 100 requests in the current one-minute window for this key. |

### `POST /admin/merchant-keys`

Generate a new API key scoped to a single merchant address. Admin only.

**Request body:**

| Field      | Type      | Required | Description |
|------------|-----------|----------|-------------|
| `merchant` | `Address` | Yes      | Merchant address the key is scoped to. |

```json
{
  "merchant": "GMERCHANT…"
}
```

**Response:** `201 Created`

| Field      | Type      | Description |
|------------|-----------|-------------|
| `id`       | `String`  | Key identifier, used for revocation. |
| `key`      | `String`  | The plaintext API key. **Returned only once** — store it securely. |
| `merchant` | `Address` | Merchant address the key is scoped to. |
| `created_at` | `u64`   | Unix timestamp of creation. |

```json
{
  "id": "key_01HZX…",
  "key": "lf_live_9f2c4a7b8e1d3f5061728394a5b6c7d8",
  "merchant": "GMERCHANT…",
  "created_at": 1710000000
}
```

**Errors:**

| Status | Condition |
|--------|-----------|
| `400 Bad Request` | `merchant` is missing or not a valid address. |
| `401 Unauthorized` | Caller is not authenticated as admin. |
| `404 Not Found` | No merchant profile exists for `merchant`. |

### `DELETE /admin/merchant-keys/:id`

Revoke an API key. Revocation is immediate: subsequent requests using the key fail with `401 Unauthorized`. Admin only.

| Parameter | Type     | Required | Description |
|-----------|----------|----------|-------------|
| `id`      | `String` | Yes      | Key identifier returned by `POST /admin/merchant-keys`. |

**Response:** `204 No Content`

**Errors:**

| Status | Condition |
|--------|-----------|
| `401 Unauthorized` | Caller is not authenticated as admin. |
| `404 Not Found` | No key exists with `id` (including already-revoked keys). |

---

## Merchant Management

### `register_merchant`

```rust
pub fn register_merchant(
    env: Env,
    merchant_address: Address,
    name: String,
    description: String,
    contact_info: String,
    category: MerchantCategory,
) -> Result<(), PaymentError>
```

Register a new merchant profile. The `merchant_address` must sign the call.

| Parameter          | Type               | Required | Constraints | Example |
|--------------------|--------------------|----------|-------------|---------|
| `merchant_address` | `Address`          | Yes      | Must not already be registered; must sign | `GMERCHANT…` |
| `name`             | `String`           | Yes      | Non-empty | `"My Shop"` |
| `description`      | `String`           | No       | Free text | `"Best shop in town"` |
| `contact_info`     | `String`           | No       | Email, URL, etc. | `"shop@example.com"` |
| `category`         | `MerchantCategory` | Yes      | One of `Retail`, `Food`, `Services`, `Digital`, `Other`, or `Custom(String)` (max 32 chars) | `Retail` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 11 | [`MerchantAlreadyRegistered`](errors.md#merchant-errors) | Address is already registered. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `name` is empty or `category` string exceeds 32 chars. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `update_merchant`

```rust
pub fn update_merchant(
    env: Env,
    merchant_address: Address,
    name: String,
    description: String,
    contact_info: String,
    category: MerchantCategory,
) -> Result<(), PaymentError>
```

Update an existing merchant profile. The `merchant_address` must sign the call.

| Parameter          | Type               | Required | Constraints | Example |
|--------------------|--------------------|----------|-------------|---------|
| `merchant_address` | `Address`          | Yes      | Must be registered and active; must sign | `GMERCHANT…` |
| `name`             | `String`           | Yes      | Non-empty | `"My Updated Shop"` |
| `description`      | `String`           | No       | Free text | `"New description"` |
| `contact_info`     | `String`           | No       | Email, URL, etc. | `"new@example.com"` |
| `category`         | `MerchantCategory` | Yes      | See `register_merchant` | `Digital` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for the address. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Merchant is deactivated. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `name` is empty. |

---

### `deactivate_merchant`

```rust
pub fn deactivate_merchant(env: Env, admin: Address, merchant_address: Address) -> Result<(), PaymentError>
```

Deactivate a merchant. Deactivated merchants cannot receive new payments. Admin only.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `admin`            | `Address` | Yes      | `GABC…` |
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for `merchant_address`. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `reactivate_merchant`

```rust
pub fn reactivate_merchant(env: Env, admin: Address, merchant_address: Address) -> Result<(), PaymentError>
```

Reactivate a previously deactivated merchant. Admin only.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `admin`            | `Address` | Yes      | `GABC…` |
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for `merchant_address`. |
| 50 | [`InvalidInput`](errors.md#general-errors) | Merchant is already active. |

---

### `verify_merchant`

```rust
pub fn verify_merchant(env: Env, admin: Address, merchant_address: Address) -> Result<(), PaymentError>
```

Set the `verified` flag on a merchant profile. Admin only.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `admin`            | `Address` | Yes      | `GABC…` |
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for `merchant_address`. |

---

### `unverify_merchant`

```rust
pub fn unverify_merchant(env: Env, admin: Address, merchant_address: Address) -> Result<(), PaymentError>
```

Clear the `verified` flag on a merchant profile. Admin only.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `admin`            | `Address` | Yes      | `GABC…` |
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for `merchant_address`. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `get_merchant`

```rust
pub fn get_merchant(env: Env, merchant_address: Address) -> Result<Merchant, PaymentError>
```

Retrieve a merchant profile. No auth required.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** [`Merchant`](#merchant) struct on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No profile exists for `merchant_address`. |

---

### `is_registered`

```rust
pub fn is_registered(env: Env, merchant_address: Address) -> bool
```

Check whether an address has a registered merchant profile. No auth required.

| Parameter          | Type      | Required | Example |
|--------------------|-----------|----------|---------|
| `merchant_address` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `true` if registered, `false` otherwise.

**Errors:** None.


---

## Payment Processing

### `process_payment_with_signature`

```rust
pub fn process_payment_with_signature(
    env: Env,
    payer: Address,
    order_id: String,
    merchant_address: Address,
    token_address: Address,
    amount: i128,
    memo: String,
    tags: Option<Vec<String>>,
    signature: Bytes,
    merchant_public_key: Bytes,
) -> Result<(), PaymentError>
```

Transfer tokens from `payer` to `merchant_address` after verifying the merchant's ed25519 signature over the canonical payload. See [docs/signature-format.md](signature-format.md) for the exact payload construction.

| Parameter             | Type                  | Required | Constraints | Example |
|-----------------------|-----------------------|----------|-------------|---------|
| `payer`               | `Address`             | Yes      | Must sign the call | `GPAYER…` |
| `order_id`            | `String`              | Yes      | Non-empty; must be globally unique | `"ORDER-001"` |
| `merchant_address`    | `Address`             | Yes      | Must be registered and active | `GMERCHANT…` |
| `token_address`       | `Address`             | Yes      | Must be on the allow-list | `CTOKEN…` |
| `amount`              | `i128`                | Yes      | Positive (smallest token unit, e.g. stroops) | `1000000000` |
| `memo`                | `String`              | No       | Max 256 characters | `"Invoice #001"` |
| `tags`                | `Option<Vec<String>>` | No       | Max 10 tags; each tag max 32 chars | `["coffee"]` |
| `signature`           | `Bytes`               | Yes      | 64-byte ed25519 signature from merchant's key | `<bytes>` |
| `merchant_public_key` | `Bytes`               | Yes      | 32-byte ed25519 public key matching `signature` | `<bytes>` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `order_id` empty, `memo` > 256 chars, or invalid tags. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | `token_address` not on the allow-list. |
| 21 | [`PaymentAlreadyExists`](errors.md#payment-errors) | A payment with `order_id` already exists. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No merchant at `merchant_address`. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Merchant is deactivated. |
| 23 | [`InvalidSignature`](errors.md#payment-errors) | Signature verification failed. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `process_payment_with_nonce`

```rust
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
) -> Result<(), PaymentError>
```

Transfer tokens with replay prevention via a nonce instead of a merchant signature. Suitable for trusted integrations where off-chain signing is not required.

| Parameter          | Type                  | Required | Constraints | Example |
|--------------------|-----------------------|----------|-------------|---------|
| `payer`            | `Address`             | Yes      | Must sign the call | `GPAYER…` |
| `order_id`         | `String`              | Yes      | Non-empty; must be globally unique | `"ORDER-002"` |
| `merchant_address` | `Address`             | Yes      | Must be registered and active | `GMERCHANT…` |
| `token_address`    | `Address`             | Yes      | Must be on the allow-list | `CTOKEN…` |
| `amount`           | `i128`                | Yes      | Positive | `500000000` |
| `memo`             | `String`              | No       | Max 256 characters | `"Subscription"` |
| `tags`             | `Option<Vec<String>>` | No       | Max 10 tags; each max 32 chars | `null` |
| `nonce`            | `u64`                 | Yes      | Must equal current nonce; increments on success | `0` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 4 | [`InvalidNonce`](errors.md#auth-errors) | `nonce` does not match the expected value. |
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `order_id` empty or invalid tags. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | `token_address` not on the allow-list. |
| 21 | [`PaymentAlreadyExists`](errors.md#payment-errors) | A payment with `order_id` already exists. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No merchant at `merchant_address`. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Merchant is deactivated. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `batch_payment`

```rust
pub fn batch_payment(env: Env, payer: Address, payments: Vec<BatchPaymentItem>) -> Result<(), PaymentError>
```

Pay up to 10 merchants in a single atomic transaction. All items are validated and transferred together — if any item fails the entire batch is rolled back.

| Parameter  | Type                    | Required | Constraints | Example |
|------------|-------------------------|----------|-------------|---------|
| `payer`    | `Address`               | Yes      | Must sign the call | `GPAYER…` |
| `payments` | `Vec<BatchPaymentItem>` | Yes      | 1–10 items; see [`BatchPaymentItem`](#batchpaymentitem) | `[…]` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 52 | [`BatchSizeExceeded`](errors.md#general-errors) | More than 10 items provided. |
| 22 | [`InvalidAmount`](errors.md#payment-errors) | Any item has a non-positive amount. |
| 50 | [`InvalidInput`](errors.md#general-errors) | Any item has an empty `order_id`. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | Any item's token is not on the allow-list. |
| 21 | [`PaymentAlreadyExists`](errors.md#payment-errors) | Any item's `order_id` already exists. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | Any item's merchant is not registered. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Any item's merchant is deactivated. |
| 23 | [`InvalidSignature`](errors.md#payment-errors) | Any item's signature verification fails. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `get_payment_by_id`

```rust
pub fn get_payment_by_id(env: Env, caller: Address, order_id: String) -> Result<PaymentOrder, PaymentError>
```

Retrieve full payment details. Caller must be the payer, merchant, or admin.

| Parameter  | Type      | Required | Constraints | Example |
|------------|-----------|----------|-------------|---------|
| `caller`   | `Address` | Yes      | Must be payer, merchant, or admin; must sign | `GCALLER…` |
| `order_id` | `String`  | Yes      | Non-empty | `"ORDER-001"` |

**Returns:** [`PaymentOrder`](#paymentorder) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not payer, merchant, or admin. |

---

### `get_payment_summary`

```rust
pub fn get_payment_summary(env: Env, order_id: String) -> Result<PaymentSummary, PaymentError>
```

Retrieve a public summary of a payment. No auth required.

| Parameter  | Type     | Required | Example |
|------------|----------|----------|---------|
| `order_id` | `String` | Yes      | `"ORDER-001"` |

**Returns:** [`PaymentSummary`](#paymentsummary) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |

---

### `update_payment_status`

```rust
pub fn update_payment_status(env: Env, caller: Address, order_id: String, refunded_amount: i128) -> Result<(), PaymentError>
```

Update a payment's refunded amount and status after a partial or full refund. Caller must be the admin or the payment's merchant.

| Parameter         | Type      | Required | Constraints | Example |
|-------------------|-----------|----------|-------------|---------|
| `caller`          | `Address` | Yes      | Must be admin or merchant; must sign | `GMERCHANT…` |
| `order_id`        | `String`  | Yes      | Non-empty | `"ORDER-001"` |
| `refunded_amount` | `i128`    | Yes      | Cumulative refunded amount so far | `500000000` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not admin or merchant. |

---

### `archive_payment_record`

```rust
pub fn archive_payment_record(env: Env, admin: Address, order_id: String) -> Result<(), PaymentError>
```

Remove a payment record from storage. Admin only. Emits `lumenflow/payment_archived`.

| Parameter  | Type      | Required | Example |
|------------|-----------|----------|---------|
| `admin`    | `Address` | Yes      | `GABC…` |
| `order_id` | `String`  | Yes      | `"ORDER-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `cleanup_expired_payments`

```rust
pub fn cleanup_expired_payments(env: Env, admin: Address) -> Result<u32, PaymentError>
```

Remove all payment records older than the configured cleanup period. Admin only.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes      | `GABC…` |

**Returns:** `u32` — number of records removed.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |


---

## Payment History Queries

### `get_merchant_payment_history`

```rust
pub fn get_merchant_payment_history(
    env: Env,
    merchant: Address,
    cursor: Option<String>,
    limit: u32,
    filter: Option<PaymentFilter>,
    sort_field: SortField,
    sort_order: SortOrder,
) -> Result<PaymentPage, PaymentError>
```

Paginated payment history for a merchant. The merchant must sign the call.

| Parameter    | Type                   | Required | Constraints | Example |
|--------------|------------------------|----------|-------------|---------|
| `merchant`   | `Address`              | Yes      | Must sign the call | `GMERCHANT…` |
| `cursor`     | `Option<String>`       | No       | `order_id` to start after (exclusive); `null` = first page | `null` |
| `limit`      | `u32`                  | Yes      | 1–100 inclusive | `10` |
| `filter`     | `Option<PaymentFilter>`| No       | See [`PaymentFilter`](#paymentfilter) | `null` |
| `sort_field` | `SortField`            | Yes      | `Date` or `Amount` | `Date` |
| `sort_order` | `SortOrder`            | Yes      | `Ascending` or `Descending` | `Descending` |

**Returns:** [`PaymentPage`](#paymentpage) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 50 | [`InvalidInput`](errors.md#general-errors) | `limit` is 0 or exceeds 100. |

---

### `get_payer_payment_history`

```rust
pub fn get_payer_payment_history(
    env: Env,
    payer: Address,
    cursor: Option<String>,
    limit: u32,
    filter: Option<PaymentFilter>,
    sort_field: SortField,
    sort_order: SortOrder,
) -> Result<PaymentPage, PaymentError>
```

Paginated payment history for a payer. The payer must sign the call. Parameters are identical to [`get_merchant_payment_history`](#get_merchant_payment_history).

| Parameter    | Type                   | Required | Constraints | Example |
|--------------|------------------------|----------|-------------|---------|
| `payer`      | `Address`              | Yes      | Must sign the call | `GPAYER…` |
| `cursor`     | `Option<String>`       | No       | `order_id` to start after; `null` = first page | `null` |
| `limit`      | `u32`                  | Yes      | 1–100 | `20` |
| `filter`     | `Option<PaymentFilter>`| No       | See [`PaymentFilter`](#paymentfilter) | `null` |
| `sort_field` | `SortField`            | Yes      | `Date` or `Amount` | `Amount` |
| `sort_order` | `SortOrder`            | Yes      | `Ascending` or `Descending` | `Ascending` |

**Returns:** [`PaymentPage`](#paymentpage) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 50 | [`InvalidInput`](errors.md#general-errors) | `limit` is 0 or exceeds 100. |

---

### `get_global_payment_stats`

```rust
pub fn get_global_payment_stats(
    env: Env,
    admin: Address,
    date_start: Option<u64>,
    date_end: Option<u64>,
) -> Result<GlobalStats, PaymentError>
```

Global payment statistics. Admin only. When neither `date_start` nor `date_end` is provided the cached all-time aggregate is returned instantly. When a date range is provided the contract iterates all payments to compute filtered stats.

| Parameter    | Type          | Required | Constraints | Example |
|--------------|---------------|----------|-------------|---------|
| `admin`      | `Address`     | Yes      | Must be the administrator | `GABC…` |
| `date_start` | `Option<u64>` | No       | Unix timestamp (seconds); must be ≤ `date_end` if both provided | `1700000000` |
| `date_end`   | `Option<u64>` | No       | Unix timestamp (seconds) | `1710000000` |

**Returns:** [`GlobalStats`](#globalstats) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `date_start` > `date_end`. |

---

### `get_merchant_stats`

```rust
pub fn get_merchant_stats(env: Env, merchant: Address) -> Result<MerchantStats, PaymentError>
```

Per-merchant payment statistics. The merchant must sign the call.

| Parameter  | Type      | Required | Example |
|------------|-----------|----------|---------|
| `merchant` | `Address` | Yes      | `GMERCHANT…` |

**Returns:** `MerchantStats` (`total_payments`, `total_volume`, `total_refunds`, `total_refund_volume`).

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the merchant. |

---

## Refunds

Refund rules:
- **Window:** 30 days from `paid_at` (configurable via [`set_refund_window`](#set_refund_window)).
- **Minimum amount:** 100 stroops by default (configurable via [`set_min_refund_amount`](#set_min_refund_amount)).
- **Partial refunds:** allowed; cumulative total cannot exceed original payment amount.
- **Initiator:** payer or merchant.
- **Approver / Rejector:** merchant or admin.
- **Executor:** merchant (signs the token transfer).

### `initiate_refund`

```rust
pub fn initiate_refund(
    env: Env,
    caller: Address,
    refund_id: String,
    order_id: String,
    amount: i128,
    reason: String,
) -> Result<(), PaymentError>
```

Open a refund request in `Pending` state.

| Parameter   | Type      | Required | Constraints | Example |
|-------------|-----------|----------|-------------|---------|
| `caller`    | `Address` | Yes      | Must be the payer or merchant; must sign | `GPAYER…` |
| `refund_id` | `String`  | Yes      | Non-empty; globally unique | `"REFUND-001"` |
| `order_id`  | `String`  | Yes      | Must reference an existing payment | `"ORDER-001"` |
| `amount`    | `i128`    | Yes      | Positive; ≥ min refund amount; cumulative total ≤ original amount | `500000000` |
| `reason`    | `String`  | Yes      | Max 256 characters | `"Customer request"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `refund_id` empty or `reason` > 256 chars. |
| 31 | [`RefundAlreadyExists`](errors.md#refund-errors) | A refund with `refund_id` already exists. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the payer or merchant. |
| 32 | [`RefundWindowExpired`](errors.md#refund-errors) | More than the refund window has elapsed since payment. |
| 33 | [`RefundExceedsOriginal`](errors.md#refund-errors) | Cumulative refund would exceed original amount. |
| 36 | [`TooManyRefunds`](errors.md#refund-errors) | Per-order refund limit reached. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `approve_refund`

```rust
pub fn approve_refund(env: Env, caller: Address, refund_id: String) -> Result<(), PaymentError>
```

Approve a pending refund. Transitions status from `Pending` → `Approved`. Merchant or admin only.

| Parameter   | Type      | Required | Example |
|-------------|-----------|----------|---------|
| `caller`    | `Address` | Yes      | `GMERCHANT…` |
| `refund_id` | `String`  | Yes      | `"REFUND-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 30 | [`RefundNotFound`](errors.md#refund-errors) | No refund with `refund_id`. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | Associated payment no longer exists. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the merchant or admin. |
| 35 | [`RefundAlreadyCompleted`](errors.md#refund-errors) | Refund is not in `Pending` state. |

---

### `reject_refund`

```rust
pub fn reject_refund(env: Env, caller: Address, refund_id: String) -> Result<(), PaymentError>
```

Reject a pending refund. Transitions status from `Pending` → `Rejected`. Merchant or admin only.

| Parameter   | Type      | Required | Example |
|-------------|-----------|----------|---------|
| `caller`    | `Address` | Yes      | `GMERCHANT…` |
| `refund_id` | `String`  | Yes      | `"REFUND-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 30 | [`RefundNotFound`](errors.md#refund-errors) | No refund with `refund_id`. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | Associated payment no longer exists. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the merchant or admin. |
| 35 | [`RefundAlreadyCompleted`](errors.md#refund-errors) | Refund is not in `Pending` state. |

---

### `execute_refund`

```rust
pub fn execute_refund(env: Env, refund_id: String) -> Result<(), PaymentError>
```

Execute an approved refund. Transfers tokens from the merchant to the payer. The merchant must authorise the token transfer. Follows checks-effects-interactions pattern.

| Parameter   | Type     | Required | Example |
|-------------|----------|----------|---------|
| `refund_id` | `String` | Yes      | `"REFUND-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 30 | [`RefundNotFound`](errors.md#refund-errors) | No refund with `refund_id`. |
| 34 | [`RefundNotApproved`](errors.md#refund-errors) | Refund is not in `Approved` state. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | Associated payment no longer exists. |

---

### `get_refund`

```rust
pub fn get_refund(env: Env, refund_id: String) -> Result<RefundRecord, PaymentError>
```

Retrieve a refund record. No auth required.

| Parameter   | Type     | Required | Example |
|-------------|----------|----------|---------|
| `refund_id` | `String` | Yes      | `"REFUND-001"` |

**Returns:** [`RefundRecord`](#refundrecord) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 30 | [`RefundNotFound`](errors.md#refund-errors) | No refund with `refund_id`. |

---

### `get_refunds_for_order`

```rust
pub fn get_refunds_for_order(env: Env, caller: Address, order_id: String) -> Result<Vec<RefundRecord>, PaymentError>
```

List all refunds associated with an order. Caller must be payer, merchant, or admin.

| Parameter  | Type      | Required | Example |
|------------|-----------|----------|---------|
| `caller`   | `Address` | Yes      | Must be payer, merchant, or admin; must sign | `GCALLER…` |
| `order_id` | `String`  | Yes      | `"ORDER-001"` |

**Returns:** `Vec<RefundRecord>` (may be empty).

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment with `order_id`. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not payer, merchant, or admin. |


---

## Multi-Signature Payments

### `initiate_multisig_payment`

```rust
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
) -> Result<(), PaymentError>
```

Create a multisig payment requiring `required_signatures` approvals before funds are transferred.

| Parameter             | Type              | Required | Constraints | Example |
|-----------------------|-------------------|----------|-------------|---------|
| `initiator`           | `Address`         | Yes      | Must sign the call | `GINITIATOR…` |
| `payment_id`          | `String`          | Yes      | Non-empty; globally unique | `"MS-001"` |
| `merchant_address`    | `Address`         | Yes      | Must be registered and active | `GMERCHANT…` |
| `token_address`       | `Address`         | Yes      | Must be on the allow-list | `CTOKEN…` |
| `amount`              | `i128`            | Yes      | Positive | `5000000000` |
| `signers`             | `Vec<Address>`    | Yes      | Non-empty; no duplicates; length ≥ `required_signatures` | `["GSIG1…","GSIG2…"]` |
| `required_signatures` | `u32`             | Yes      | > 0; ≤ `signers.len()` | `2` |
| `expires_at`          | `Option<u64>`     | No       | Unix timestamp; defaults to `now + multisig_expiry_duration` | `null` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 50 | [`InvalidInput`](errors.md#general-errors) | `payment_id` empty, `signers` empty, `required_signatures` 0, or `required_signatures` > `signers.len()`. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | `token_address` not on allow-list. |
| 21 | [`PaymentAlreadyExists`](errors.md#payment-errors) | A multisig payment with `payment_id` already exists. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | No merchant at `merchant_address`. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Merchant is deactivated. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `sign_multisig_payment`

```rust
pub fn sign_multisig_payment(env: Env, signer: Address, payment_id: String, signature: Bytes) -> Result<(), PaymentError>
```

Add a signature to a multisig payment. Each listed signer may call this once.

| Parameter    | Type      | Required | Constraints | Example |
|--------------|-----------|----------|-------------|---------|
| `signer`     | `Address` | Yes      | Must be in the payment's `signers` list; must sign the call | `GSIG1…` |
| `payment_id` | `String`  | Yes      | Must reference a non-executed multisig payment | `"MS-001"` |
| `signature`  | `Bytes`   | Yes      | Signer's signature bytes | `<bytes>` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 40 | [`MultisigNotFound`](errors.md#multisig-errors) | No multisig payment with `payment_id`. |
| 42 | [`MultisigAlreadyExecuted`](errors.md#multisig-errors) | Payment has already been executed. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | `signer` is not in the allowed signers list. |
| 41 | [`MultisigAlreadySigned`](errors.md#multisig-errors) | `signer` has already signed. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `execute_multisig_payment`

```rust
pub fn execute_multisig_payment(env: Env, payer: Address, payment_id: String) -> Result<(), PaymentError>
```

Execute a multisig payment once enough signatures are collected. Transfers `amount` tokens from `payer` to the merchant.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `payer`      | `Address` | Yes      | Must sign the call; funds the transfer | `GPAYER…` |
| `payment_id` | `String`  | Yes      | `"MS-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 40 | [`MultisigNotFound`](errors.md#multisig-errors) | No multisig payment with `payment_id`. |
| 42 | [`MultisigAlreadyExecuted`](errors.md#multisig-errors) | Payment has already been executed. |
| 44 | [`MultisigAlreadyCancelled`](errors.md#multisig-errors) | Payment has been cancelled. |
| 24 | [`PaymentExpired`](errors.md#payment-errors) | Payment has passed its `expires_at` timestamp. |
| 43 | [`InsufficientSignatures`](errors.md#multisig-errors) | Fewer signatures than required. |
| 70 | [`ContractPaused`](errors.md#general-errors) | Contract is paused. |

---

### `cancel_multisig_payment`

```rust
pub fn cancel_multisig_payment(env: Env, caller: Address, payment_id: String) -> Result<(), PaymentError>
```

Cancel a multisig payment that has not yet been executed. Initiator or admin only.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `caller`     | `Address` | Yes      | Must be the initiator or admin; must sign | `GINITIATOR…` |
| `payment_id` | `String`  | Yes      | `"MS-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 40 | [`MultisigNotFound`](errors.md#multisig-errors) | No multisig payment with `payment_id`. |
| 42 | [`MultisigAlreadyExecuted`](errors.md#multisig-errors) | Payment has already been executed. |
| 44 | [`MultisigAlreadyCancelled`](errors.md#multisig-errors) | Payment is already cancelled. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the initiator or admin. |

---

### `get_multisig_payment`

```rust
pub fn get_multisig_payment(env: Env, caller: Address, payment_id: String) -> Result<MultisigPayment, PaymentError>
```

Retrieve a multisig payment record. Caller must be the initiator, a listed signer, the merchant, or the admin.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `caller`     | `Address` | Yes      | Must sign the call | `GCALLER…` |
| `payment_id` | `String`  | Yes      | `"MS-001"` |

**Returns:** [`MultisigPayment`](#multisigpayment) on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 40 | [`MultisigNotFound`](errors.md#multisig-errors) | No multisig payment with `payment_id`. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not initiator, signer, merchant, or admin. |

---

## Subscriptions

### `create_subscription_plan`

```rust
pub fn create_subscription_plan(
    env: Env,
    merchant: Address,
    plan_id: String,
    token: Address,
    amount: i128,
    interval_secs: u64,
    max_cycles: u32,
) -> Result<(), PaymentError>
```

Create a recurring billing plan. The merchant must sign the call.

| Parameter       | Type      | Required | Constraints | Example |
|-----------------|-----------|----------|-------------|---------|
| `merchant`      | `Address` | Yes      | Must be a registered, active merchant; must sign | `GMERCHANT…` |
| `plan_id`       | `String`  | Yes      | Non-empty; unique per merchant | `"PLAN-MONTHLY"` |
| `token`         | `Address` | Yes      | Must be on the allow-list | `CTOKEN…` |
| `amount`        | `i128`    | Yes      | Positive | `100000000` |
| `interval_secs` | `u64`     | Yes      | Seconds between charges; e.g. `2592000` = 30 days | `2592000` |
| `max_cycles`    | `u32`     | Yes      | Maximum charges; 0 = unlimited | `12` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 60 | [`SubscriptionPlanAlreadyExists`](errors.md#subscription-errors) | A plan with `plan_id` already exists. |
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | `token` not on allow-list. |

---

### `subscribe`

```rust
pub fn subscribe(env: Env, subscriber: Address, subscription_id: String, plan_id: String) -> Result<(), PaymentError>
```

Subscribe to an existing plan. The subscriber must sign the call.

| Parameter         | Type      | Required | Example |
|-------------------|-----------|----------|---------|
| `subscriber`      | `Address` | Yes      | Must sign | `GSUB…` |
| `subscription_id` | `String`  | Yes      | Non-empty; unique | `"SUB-001"` |
| `plan_id`         | `String`  | Yes      | Must reference an existing plan | `"PLAN-MONTHLY"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 61 | [`SubscriptionAlreadyExists`](errors.md#subscription-errors) | A subscription with `subscription_id` already exists. |
| 62 | [`SubscriptionPlanNotFound`](errors.md#subscription-errors) | No plan with `plan_id`. |

---

### `charge_subscription`

```rust
pub fn charge_subscription(env: Env, subscription_id: String) -> Result<(), PaymentError>
```

Charge a subscriber for the next billing cycle. Anyone may call this; the subscriber authorises the token transfer.

| Parameter         | Type     | Required | Example |
|-------------------|----------|----------|---------|
| `subscription_id` | `String` | Yes      | `"SUB-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 63 | [`SubscriptionNotFound`](errors.md#subscription-errors) | No subscription with `subscription_id`. |
| 64 | [`SubscriptionNotActive`](errors.md#subscription-errors) | Subscription is cancelled or completed. |
| 65 | [`SubscriptionMaxCyclesReached`](errors.md#subscription-errors) | Maximum billing cycles reached. |
| 66 | [`SubscriptionIntervalNotElapsed`](errors.md#subscription-errors) | Billing interval has not yet elapsed. |

---

### `suspend_subscription`

```rust
pub fn suspend_subscription(env: Env, merchant: Address, subscription_id: String) -> Result<(), PaymentError>
```

Pauses billing for a subscription whose charge failed, e.g. while the merchant
and the payer sort out an insufficient balance. Only the subscription's
merchant may call it, and only an `Active` or `PastDue` subscription can be
suspended. While suspended, `charge_subscription` does not charge any cycle.
Emits a `subscription_suspended` event.

### `resume_subscription`

```rust
pub fn resume_subscription(env: Env, merchant: Address, subscription_id: String) -> Result<(), PaymentError>
```

Returns a `Suspended` subscription to `Active`, so the next billing cycle is
charged once its due date has passed. Only the subscription's merchant may call
it. Emits a `subscription_resumed` event.

### `cancel_subscription`

```rust
pub fn cancel_subscription(env: Env, subscriber: Address, subscription_id: String) -> Result<(), PaymentError>
```

Cancel an active subscription. The subscriber must sign the call.

| Parameter         | Type      | Required | Example |
|-------------------|-----------|----------|---------|
| `subscriber`      | `Address` | Yes      | Must sign | `GSUB…` |
| `subscription_id` | `String`  | Yes      | `"SUB-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 63 | [`SubscriptionNotFound`](errors.md#subscription-errors) | No subscription with `subscription_id`. |
| 64 | [`SubscriptionNotActive`](errors.md#subscription-errors) | Subscription is already cancelled or completed. |
| 1 | [`Unauthorized`](errors.md#auth-errors) | Caller is not the subscriber. |

---

## Payment Requests

> **See also:** [`docs/payment-link-guide.md`](payment-link-guide.md) for the merchant-facing guide on generating and sharing payment links.

### Payment Request Flow — Sequence Diagram

The diagram below covers the full payment request lifecycle: happy path, merchant cancellation, payer-side expiry, and admin bulk cleanup.

```mermaid
sequenceDiagram
    actor M as Merchant
    actor P as Payer
    actor A as Admin
    participant C as LumenFlow Contract

    %% Happy path
    rect rgb(220, 252, 231)
        Note over M,C: Happy Path — request created and paid
        M->>+C: create_payment_request(merchant, request_id, token, amount, memo, ttl)
        C-->>-M: Ok(()) + lumenflow/payment_request_created event
        P->>+C: pay_payment_request(payer, request_id)
        C->>C: validate payer balance and token
        C->>C: transfer tokens merchant ← payer
        C->>C: write PaymentRecord (order_id = request_id)
        C->>C: mark request Paid / remove Temporary entry
        C-->>-P: Ok(()) + lumenflow/payment_request_paid event
    end

    %% Merchant cancellation
    rect rgb(254, 249, 195)
        Note over M,C: Merchant cancels an unexpired request
        M->>+C: cancel_payment_request(caller=merchant, request_id)
        C->>C: verify caller == merchant, request not yet paid
        C-->>-M: Ok(()) + lumenflow/payment_request_cancelled event
    end

    %% Payer opens an expired link
    rect rgb(254, 226, 226)
        Note over P,C: Payer attempts to pay an expired request
        P->>+C: pay_payment_request(payer, request_id)
        C->>C: check TTL — entry expired (Temporary storage auto-evicted)
        C-->>-P: Err(PaymentExpired / PaymentNotFound)
    end

    %% Admin bulk cleanup
    rect rgb(219, 234, 254)
        Note over A,C: Admin removes all expired requests in bulk
        A->>+C: cancel_expired_payment_requests(admin)
        C->>C: iterate Temporary entries, remove each expired request
        C->>C: emit lumenflow/payment_request_cancelled per removed entry
        C-->>-A: Ok(count_removed)
    end
```

#### State transitions

| State | Trigger | Next state |
|---|---|---|
| *(none)* | `create_payment_request` | **Active** (Temporary storage, TTL countdown) |
| Active | `pay_payment_request` (before expiry) | **Paid** (Temporary entry removed; PaymentRecord written) |
| Active | `cancel_payment_request` (merchant) | **Cancelled** (Temporary entry removed) |
| Active | TTL elapsed / `cancel_expired_payment_requests` | **Expired / Cancelled** |

#### Error codes

| Code | Name | Condition |
|---|---|---|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | `request_id` not found (never created or already expired/paid) |
| 21 | [`PaymentAlreadyExists`](errors.md#payment-errors) | `request_id` already used |
| 24 | [`PaymentExpired`](errors.md#payment-errors) | TTL elapsed before `pay_payment_request` was called |
| 25 | [`InsufficientBalance`](errors.md#payment-errors) | Payer has insufficient token balance |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | Requested token is not on the allowlist |
| 1  | [`Unauthorized`](errors.md#auth-errors) | Caller is not the merchant (for `cancel_payment_request`) or not admin (for bulk cancel) |

---

### `create_payment_request`

```rust
pub fn create_payment_request(
    env: Env,
    merchant: Address,
    request_id: String,
    token: Address,
    amount: i128,
    memo: String,
    ttl: u64,
) -> Result<(), PaymentError>
```

Create a shareable payment request (e.g. a payment link). The merchant must sign the call.

| Parameter    | Type      | Required | Constraints | Example |
|--------------|-----------|----------|-------------|---------|
| `merchant`   | `Address` | Yes      | Must be registered and active; must sign | `GMERCHANT…` |
| `request_id` | `String`  | Yes      | Non-empty; unique | `"REQ-001"` |
| `token`      | `Address` | Yes      | Must be on the allow-list | `CTOKEN…` |
| `amount`     | `i128`    | Yes      | Positive | `200000000` |
| `memo`       | `String`  | No       | Max 256 characters | `"Consulting invoice"` |
| `ttl`        | `u64`     | Yes      | Seconds until expiry from `now` | `3600` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 22 | [`InvalidAmount`](errors.md#payment-errors) | `amount` is not positive. |
| 26 | [`TokenNotAllowed`](errors.md#payment-errors) | `token` not on allow-list. |
| 10 | [`MerchantNotFound`](errors.md#merchant-errors) | Merchant not registered. |
| 12 | [`MerchantInactive`](errors.md#merchant-errors) | Merchant is deactivated. |

---

### `pay_payment_request`

```rust
pub fn pay_payment_request(env: Env, payer: Address, request_id: String) -> Result<(), PaymentError>
```

Pay a payment request. The payer must sign the call. Emits `lumenflow/payment_request_paid`.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `payer`      | `Address` | Yes      | Must sign | `GPAYER…` |
| `request_id` | `String`  | Yes      | `"REQ-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment request with `request_id`. |
| 24 | [`PaymentExpired`](errors.md#payment-errors) | Payment request has passed its TTL. |
| 25 | [`InsufficientBalance`](errors.md#payment-errors) | Payer does not have sufficient token balance. |

### `cancel_payment_request`

```rust
pub fn cancel_payment_request(env: Env, caller: Address, request_id: String) -> Result<(), PaymentError>
```

Cancel a not-yet-expired payment request early. Only the merchant that created
the request may cancel it. Emits `lumenflow/payment_request_cancelled`.

| Parameter    | Type      | Required | Example |
|--------------|-----------|----------|---------|
| `caller`     | `Address` | Yes (must sign) | `GMERCHANT…` |
| `request_id` | `String`  | Yes      | `"REQ-001"` |

**Returns:** `()` on success.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `caller` is not the request's merchant. |
| 20 | [`PaymentNotFound`](errors.md#payment-errors) | No payment request with `request_id`. |

### `cancel_expired_payment_requests`

```rust
pub fn cancel_expired_payment_requests(env: Env, admin: Address) -> Result<u32, PaymentError>
```

Admin-only maintenance call that removes every payment request whose `expires_at`
has elapsed, reclaiming ledger storage. Emits one
`lumenflow/payment_request_cancelled` event per removed request and returns the
number of requests removed.

| Parameter | Type      | Required | Example |
|-----------|-----------|----------|---------|
| `admin`   | `Address` | Yes (must sign) | `GADMIN…` |

**Returns:** `u32` — number of expired requests removed.

**Errors:**

| Code | Name | Condition |
|------|------|-----------|
| 1 | [`Unauthorized`](errors.md#auth-errors) | `admin` is not the configured administrator. |

---

## Data Types

### `Merchant`

| Field           | Type               | Description |
|-----------------|--------------------|-------------|
| `address`       | `Address`          | Stellar address of the merchant. |
| `name`          | `String`           | Display name. |
| `description`   | `String`           | Business description. |
| `contact_info`  | `String`           | Contact details. |
| `category`      | `MerchantCategory` | Business category. |
| `active`        | `bool`             | `false` if deactivated by admin. |
| `verified`      | `bool`             | `true` if verified by admin. |
| `registered_at` | `u64`              | Unix timestamp of registration. |
| `total_received`| `i128`             | Cumulative payment volume received. |

---

### `PaymentOrder`

| Field              | Type                  | Description |
|--------------------|-----------------------|-------------|
| `order_id`         | `String`              | Unique order identifier. |
| `merchant_address` | `Address`             | Receiving merchant. |
| `payer`            | `Address`             | Funding address. |
| `token`            | `Address`             | Token contract used. |
| `amount`           | `i128`                | Total payment amount (smallest unit). |
| `status`           | `PaymentStatus`       | `Completed`, `PartiallyRefunded`, or `FullyRefunded`. |
| `paid_at`          | `u64`                 | Unix timestamp of payment. |
| `refunded_amount`  | `i128`                | Cumulative refunded amount so far. |
| `memo`             | `String`              | Optional free-text note. |
| `tags`             | `Option<Vec<String>>` | Optional string tags. |
| `platform_fee`     | `i128`                | Fee deducted by the platform (0 if no fee configured). |

---

### `PaymentSummary`

| Field              | Type            | Description |
|--------------------|-----------------|-------------|
| `order_id`         | `String`        | Unique order identifier. |
| `merchant_address` | `Address`       | Receiving merchant. |
| `amount`           | `i128`          | Payment amount. |
| `token`            | `Address`       | Token contract used. |
| `status`           | `PaymentStatus` | Current payment status. |
| `paid_at`          | `u64`           | Unix timestamp of payment. |

---

### `RefundRecord`

| Field        | Type           | Description |
|--------------|----------------|-------------|
| `refund_id`  | `String`       | Unique refund identifier. |
| `order_id`   | `String`       | Associated payment order. |
| `initiator`  | `Address`      | Address that initiated the refund. |
| `amount`     | `i128`         | Refund amount. |
| `reason`     | `String`       | Reason text. |
| `status`     | `RefundStatus` | `Pending`, `Approved`, `Rejected`, or `Completed`. |
| `created_at` | `u64`          | Unix timestamp of creation. |

---

### `MultisigPayment`

| Field                 | Type              | Description |
|-----------------------|-------------------|-------------|
| `payment_id`          | `String`          | Unique multisig payment identifier. |
| `merchant_address`    | `Address`         | Receiving merchant. |
| `token`               | `Address`         | Token contract used. |
| `amount`              | `i128`            | Payment amount. |
| `required_signatures` | `u32`             | Number of signatures needed to execute. |
| `signers`             | `Vec<Address>`    | Authorised signers. |
| `signatures`          | `Vec<Bytes>`      | Collected signature bytes. |
| `signed_by`           | `Vec<Address>`    | Addresses that have already signed. |
| `executed`            | `bool`            | `true` if payment has been executed. |
| `cancelled`           | `bool`            | `true` if payment has been cancelled. |
| `initiator`           | `Address`         | Address that created the payment. |
| `created_at`          | `u64`             | Unix timestamp of creation. |
| `expires_at`          | `Option<u64>`     | Unix timestamp of expiry. |

---

### `Dispute`

| Field              | Type            | Description |
|--------------------|-----------------|-------------|
| `dispute_id`       | `String`        | Unique dispute identifier. |
| `order_id`         | `String`        | Associated payment order. |
| `payer`            | `Address`       | Payer of the disputed payment. |
| `merchant_address` | `Address`       | Merchant of the disputed payment. |
| `amount`           | `i128`          | Disputed amount held in escrow. |
| `token`            | `Address`       | Token contract used. |
| `status`           | `DisputeStatus` | Current dispute state. |
| `arbiter`          | `Option<Address>` | Arbiter assigned via `assign_arbiter`; `null` until assigned. |
| `created_at`       | `u64`           | Unix timestamp of dispute creation. |
| `resolved_at`      | `Option<u64>`   | Unix timestamp of resolution; `null` while open. |

---

### `DisputeStatus`

| Variant      | Description |
|--------------|-------------|
| `Open`       | Dispute raised; awaiting arbiter assignment or vote. |
| `Resolved`   | Arbiter has voted; funds released to merchant or refunded to payer. |

---

### `ArbiterVote`

| Field                 | Type      | Description |
|-----------------------|-----------|-------------|
| `dispute_id`          | `String`  | Dispute the vote applies to. |
| `arbiter`             | `Address` | Arbiter that cast the vote. |
| `release_to_merchant` | `bool`    | `true` = released to merchant, `false` = refunded payer. |
| `voted_at`            | `u64`     | Unix timestamp of the vote. |

---

### `PaymentFilter`

| Field        | Type              | Description |
|--------------|-------------------|-------------|
| `date_start` | `Option<u64>`     | Filter payments on or after this Unix timestamp. |
| `date_end`   | `Option<u64>`     | Filter payments on or before this Unix timestamp. |
| `amount_min` | `Option<i128>`    | Minimum payment amount (inclusive). |
| `amount_max` | `Option<i128>`    | Maximum payment amount (inclusive). |
| `token`      | `Option<Address>` | Filter by token contract address. |
| `status`     | `StatusFilter`    | `Any`, `Completed`, `PartiallyRefunded`, or `FullyRefunded`. |
| `tag`        | `Option<String>`  | Filter by a specific tag value. |

---

### `PaymentPage`

| Field           | Type                | Description |
|-----------------|---------------------|-------------|
| `payments`      | `Vec<PaymentOrder>` | Records for the current page. |
| `next_cursor`   | `Option<String>`    | `order_id` to pass as `cursor` for the next page; `null` if no more pages. |
| `total_matching`| `u32`               | Total count of records matching the query before the page limit is applied. |

---

### `GlobalStats`

| Field                | Type   | Description |
|----------------------|--------|-------------|
| `total_payments`     | `u32`  | All-time count of completed payments. |
| `total_volume`       | `i128` | All-time aggregate payment volume (saturating). |
| `total_refunds`      | `u32`  | All-time count of executed refunds. |
| `total_refund_volume`| `i128` | All-time aggregate refund volume (saturating). |
| `active_merchants`   | `u32`  | Current count of active merchant profiles. |

---

### `BatchPaymentItem`

| Field                 | Type      | Description |
|-----------------------|-----------|-------------|
| `order_id`            | `String`  | Unique order identifier for this item. |
| `merchant_address`    | `Address` | Receiving merchant. |
| `token_address`       | `Address` | Token contract address. |
| `amount`              | `i128`    | Payment amount (positive). |
| `memo`                | `String`  | Optional note. |
| `signature`           | `Bytes`   | 64-byte ed25519 signature from merchant's key. |
| `merchant_public_key` | `Bytes`   | 32-byte ed25519 public key. |
