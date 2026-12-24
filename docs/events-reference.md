# LumenFlow Events Reference

This document provides a detailed reference for all events emitted by the LumenFlow smart contract. These events are essential for off-chain indexers and user interfaces to track the state of payments, refunds, and merchant registrations.

## Event Structure

All events in LumenFlow follow the Soroban event standard.
- **Contract ID**: The address of the deployed LumenFlow contract.
- **Topics**: The first topic is always the symbol `lumenflow`. The second topic is the event name (e.g., `payment_processed`). Payment and refund events also include the **merchant address as a third topic** so Horizon can filter by merchant without client-side scanning.
- **Data**: A single XDR-encoded value (can be a tuple, struct, or primitive).

---

## Filtering by Merchant Address

Payment and refund events expose the merchant address as **`topic[2]`** (zero-indexed). This allows you to subscribe to events for a specific merchant directly on the Horizon SSE stream or via Soroban RPC without downloading all platform events.

### Soroban RPC — filter by merchant

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "getEvents",
  "params": {
    "startLedger": 123456,
    "filters": [
      {
        "type": "contract",
        "contractIds": ["C...CONTRACT_ID"],
        "topics": [
          ["<base64-xdr-of-symbol-lumenflow>"],
          ["<base64-xdr-of-symbol-payment_processed>"],
          ["<base64-xdr-of-merchant-address>"]
        ]
      }
    ],
    "pagination": { "limit": 20 }
  }
}
```

To compute the XDR of a merchant address in JavaScript:

```javascript
import { xdr, Address } from '@stellar/stellar-sdk';

const merchantXdr = Address.fromString('G...MERCHANT_ADDR')
  .toScVal()
  .toXDR('base64');
```

### Horizon SSE — filter by merchant

```
GET https://horizon-testnet.stellar.org/contracts/{CONTRACT_ID}/events
    ?cursor=now
    &topic1=lumenflow
    &topic2=payment_processed
    &topic3=<merchant-address-xdr>
```

---

## Events List

### `admin_set`
Emitted when the contract administrator is successfully initialized.

| Field | Description |
|---|---|
| **Trigger** | One-time initialization via `set_admin`. |
| **Topics** | `["lumenflow", "admin_set"]` |
| **Data** | `admin: Address` |

**Data Details:**
- `admin`: The `Address` of the newly set administrator.

---

### `admin_transferred`
Emitted when the current administrator transfers administration to another account.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `transfer_admin`. |
| **Topics** | `["lumenflow", "admin_transferred"]` |
| **Payload** | `(old_admin: Address, new_admin: Address, timestamp: u64)` |

**Payload Details:**
- `old_admin`: The address of the administrator who initiated the transfer.
- `new_admin`: The address receiving administrator privileges.
- `timestamp`: The ledger timestamp when the transfer was recorded.

---

### `merchant_registered`
Emitted when a new merchant profile is created.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `register_merchant`. |
| **Topics** | `["lumenflow", "merchant_registered"]` |
| **Data** | `merchant_address: Address` |

**Data Details:**
- `merchant_address`: The `Address` of the registered merchant.

---

### `merchant_verified`
Emitted when a merchant profile is marked as verified by an admin.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `verify_merchant`. |
| **Topics** | `["lumenflow", "merchant_verified"]` |
| **Data** | `merchant_address: Address` |

**Data Details:**
- `merchant_address`: The `Address` of the merchant that was verified.

---

### `merchant_unverified`
Emitted when a merchant's verified status is revoked by an admin.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `unverify_merchant`. |
| **Topics** | `["lumenflow", "merchant_unverified"]` |
| **Data** | `merchant_address: Address` |

**Data Details:**
- `merchant_address`: The `Address` of the merchant whose verification was revoked.

---

### `merchant_deactivated`
Emitted when a merchant profile is deactivated (e.g. by the merchant or an admin).

| Field | Description |
|---|---|
| **Trigger** | Successful call to `deactivate_merchant`. |
| **Topics** | `["lumenflow", "merchant_deactivated"]` |
| **Data** | `merchant_address: Address` |

**Data Details:**
- `merchant_address`: The `Address` of the deactivated merchant.

---

### `merchant_reactivated`
Emitted when a previously deactivated merchant profile is reactivated.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `reactivate_merchant`. |
| **Topics** | `["lumenflow", "merchant_reactivated"]` |
| **Data** | `merchant_address: Address` |

**Data Details:**
- `merchant_address`: The `Address` of the reactivated merchant.

---

### `payment_processed`
Emitted when a payment is successfully completed (via signature or batch).

The merchant address is emitted as **`topic[2]`** (filterable) so subscribers can efficiently receive only their own payment events.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `process_payment_with_signature` or `batch_payment`. |
| **Topics** | `["lumenflow", "payment_processed", merchant_address: Address]` |
| **Data** | `(order_id: String, payer: Address, amount: i128)` |

**Topic Details:**
- `topic[0]`: `"lumenflow"` — contract namespace.
- `topic[1]`: `"payment_processed"` — event name.
- `topic[2]`: `merchant_address` — the merchant who received payment. **Filterable.**

**Data Details:**
- `order_id`: The unique identifier for the order.
- `payer`: The `Address` of the account that made the payment.
- `amount`: The amount paid (in the token's smallest unit).

---

### `payment_processed_diagnostic`
Emitted alongside `payment_processed` on the performance-critical payment path to provide off-chain monitoring telemetry. Unlike `payment_processed`, this event is intended for observability tooling (e.g., `lumenflow_exporter.py`) rather than end-user indexers.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `process_payment_with_signature` (emitted immediately after `payment_processed`). |
| **Topics** | `["lumenflow", "payment_processed_diagnostic"]` |
| **Data** | `(order_id: String, ledger_sequence_delta: u32)` |

**Data Details:**
- `order_id`: The unique identifier for the order, matching the corresponding `payment_processed` event.
- `ledger_sequence_delta`: The number of ledgers elapsed between the start of the operation and event emission (duration-equivalent). Used to derive per-operation latency metrics.

---

### `refund_issued_diagnostic`
Emitted alongside `refund_executed` when an approved refund transfer completes, providing off-chain monitoring telemetry.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `execute_refund` (emitted immediately after `refund_executed`). |
| **Topics** | `["lumenflow", "refund_issued_diagnostic"]` |
| **Data** | `(refund_id: String, ledger_sequence_delta: u32)` |

**Data Details:**
- `refund_id`: The unique refund identifier, matching the corresponding `refund_executed` event.
- `ledger_sequence_delta`: The number of ledgers elapsed between the start of the operation and event emission (duration-equivalent). Used to derive per-operation latency metrics.

---

### `batch_payment_completed_diagnostic`
Emitted once per `batch_payment` call after all payments in the batch have been processed, providing off-chain monitoring telemetry.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `batch_payment` (emitted after all per-payment `payment_processed` events). |
| **Topics** | `["lumenflow", "batch_payment_completed_diagnostic"]` |
| **Data** | `(batch_size: u32, ledger_sequence_delta: u32)` |

**Data Details:**
- `batch_size`: The number of payments processed in the batch.
- `ledger_sequence_delta`: The number of ledgers elapsed between the start of the batch operation and event emission (duration-equivalent). Used to derive per-batch latency metrics and average payments per ledger.

---

### `suspicious_activity`
Emitted when a transaction exceeds defined safety thresholds (e.g., large payment).

| Field | Description |
|---|---|
| **Trigger** | Payment amount exceeds `LargePaymentThreshold`. |
| **Topics** | `["lumenflow", "suspicious_activity"]` |
| **Data** | `(reason: SuspiciousActivityReason, actor: Address, value: i128)` |

**Data Details:**
- `reason`: An enum indicating why the activity was flagged.
    - `LargePayment` (1)
    - `RapidRefunds` (2)
    - `ManyAuthFailures` (3)
- `actor`: The `Address` associated with the activity (usually the payer).
- `value`: The numerical value related to the trigger (e.g., the large amount).

---

### `payment_archived`
Emitted when a payment record is manually removed from contract storage by an admin.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `archive_payment_record`. |
| **Topics** | `["lumenflow", "payment_archived"]` |
| **Data** | `order_id: String` |

---

### `payment_history_near_limit`
Emitted once when an account's payment-ID index (as a merchant or a payer) crosses 90% of `MAX_PAYMENT_IDS_PER_ACCOUNT` (9,000 of 10,000). Further payments continue to succeed until the hard cap (10,000) is reached, at which point they fail with `PaymentError::PaymentHistoryLimitExceeded` (code 71). This event fires only on the single payment that crosses the threshold — it does not repeat on subsequent payments. See [`docs/storage-schema.md`](./storage-schema.md#per-account-payment-id-cap-mppp) for the recommended mitigation.

The affected account's address is emitted as **`topic[2]`** so integrators can subscribe only to warnings relevant to their own merchant or payer address.

| Field | Description |
|---|---|
| **Trigger** | A call to `process_payment_with_signature`, `process_payment_with_nonce`, `batch_pay`, `execute_multisig_payment`, or `pay_payment_request` that pushes an account's `MP` or `PP` index count to 9,000 or above for the first time. |
| **Topics** | `["lumenflow", "payment_history_near_limit", account: Address]` |
| **Data** | `(current_count: u32, max_allowed: u32)` |

**Data Details:**
- `current_count`: The account's payment-ID count immediately after the triggering payment.
- `max_allowed`: `MAX_PAYMENT_IDS_PER_ACCOUNT` (10,000), included so subscribers don't need to hardcode the cap.

---

### `merchant_limit_approaching`
Emitted when a merchant's usage of a configured limit reaches **80%** of that limit, giving the merchant time to adjust their integration or request a limit increase before the hard limit is hit. The event is emitted for both `max_payment_amount` and rate-limit quota usage.

The warning fires the first time usage reaches or exceeds 80% of the configured limit. It is **deduplicated per merchant and limit type**: once emitted for a given merchant/limit pair, it does not repeat on subsequent payments until the merchant's usage resets (e.g. the rate-limit window rolls over) or the configured limit changes. The off-chain event poller converts this event into a webhook delivery to the merchant.

The merchant address is emitted as **`topic[2]`** so merchants can subscribe only to limit warnings relevant to their own account.

| Field | Description |
|---|---|
| **Trigger** | A payment that pushes a merchant's usage to 80% or more of a configured limit (`max_payment_amount` or rate-limit quota) for the first time in the current window. |
| **Topics** | `["lumenflow", "merchant_limit_approaching", merchant_address: Address]` |
| **Data** | `(limit_type: String, current_usage: i128, limit_value: i128, threshold_percent: u32)` |

**Topic Details:**
- `topic[0]`: `"lumenflow"` — contract namespace.
- `topic[1]`: `"merchant_limit_approaching"` — event name.
- `topic[2]`: `merchant_address` — the merchant whose usage is approaching a limit. **Filterable.**

**Data Details:**
- `limit_type`: The limit being approached. One of: `"max_payment_amount"`, `"rate_limit"`.
- `current_usage`: The merchant's usage immediately after the triggering payment (in the token's smallest unit for amount limits, or the request count for rate limits).
- `limit_value`: The configured limit value the usage is compared against.
- `threshold_percent`: The threshold percentage that triggered the warning (currently `80`), included so subscribers don't need to hardcode it.

**Example Decoded Payload:**
```json
["max_payment_amount", 8000000, 10000000, 80]
```

---

### `refund_initiated`
Emitted when a new refund request is opened.

The merchant address is emitted as **`topic[2]`** so merchants can subscribe only to refund events relevant to them.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `initiate_refund`. |
| **Topics** | `["lumenflow", "refund_initiated", merchant_address: Address]` |
| **Data** | `(refund_id: String, order_id: String)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

**Data Details:**
- `refund_id`: The unique refund identifier.
- `order_id`: The associated payment order identifier.

---

### `refund_approved`
Emitted when a refund request is approved by a merchant or admin.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `approve_refund`. |
| **Topics** | `["lumenflow", "refund_approved", merchant_address: Address]` |
| **Data** | `(refund_id: String, order_id: String)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

---

### `refund_rejected`
Emitted when a refund request is rejected.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `reject_refund`. |
| **Topics** | `["lumenflow", "refund_rejected", merchant_address: Address]` |
| **Data** | `(refund_id: String, order_id: String)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

---

### `refund_executed`
Emitted when an approved refund transfer is completed.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `execute_refund`. |
| **Topics** | `["lumenflow", "refund_executed", merchant_address: Address]` |
| **Data** | `(refund_id: String, order_id: String)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

---

### `contract_paused`
Emitted when the contract is paused.

When paused via `pause_with_reason`, the data includes the reason and timelock expiry timestamp.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `pause_contract` or `pause_with_reason`. |
| **Topics** | `["lumenflow", "contract_paused"]` |
| **Data** | `()` (from `pause_contract`) or `(reason: String, lock_until: u64)` (from `pause_with_reason`) |

---

### `contract_unpaused`
Emitted when the contract is unpaused.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `unpause_contract` or threshold reached in `approve_early_unpause`. |
| **Topics** | `["lumenflow", "contract_unpaused"]` |
| **Data** | `()` (admin unpause) or `("multisig_override",)` (guardian threshold reached) |

---

### `multisig_initiated`
Emitted when a multi-signature payment is created.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `initiate_multisig_payment`. |
| **Topics** | `["lumenflow", "multisig_initiated"]` |
| **Data** | `payment_id: String` |

---

### `multisig_executed`
Emitted when a multi-signature payment is successfully executed.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `execute_multisig_payment`. |
| **Topics** | `["lumenflow", "multisig_executed"]` |
| **Data** | `payment_id: String` |

---

### `payment_request_paid`
Emitted when a pre-generated payment request is paid by a user.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `pay_payment_request`. |
| **Topics** | `["lumenflow", "payment_request_paid"]` |
| **Data** | `request_id: String` |

---

### `payment_request_cancelled`
Emitted when a payment request is cancelled early by its merchant or removed by
the admin bulk-cleanup call.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `cancel_payment_request`, or each request removed by `cancel_expired_payment_requests`. |
| **Topics** | `["lumenflow", "payment_request_cancelled"]` |
| **Data** | `request_id: String` |

---

### `payment_cancelled_by_payer`
Emitted when a payer cancels their own pending payment request before the
merchant processes it.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `cancel_pending_payment`. |
| **Topics** | `["lumenflow", "payment_cancelled_by_payer"]` |
| **Data** | `(order_id: String, payer: Address)` |

**Data Details:**
- `order_id`: The unique identifier for the cancelled order.
- `payer`: The `Address` of the payer who cancelled the pending payment.

---

### `escrow_expiry_warning`
Emitted when an escrow record is approaching its `unlock_at` timestamp and will
soon be auto-cancelled. This gives merchants a chance to release funds
proactively before the escrow expires.

The warning fires when `unlock_at - current_time <= WARNING_LEAD_TIME`, where
`WARNING_LEAD_TIME` is an admin-configurable lead time (default: 24 hours,
i.e. `86_400` seconds). It is emitted at most once per escrow record, on the
first escrow query that observes the record within the lead-time window.

The merchant address is emitted as **`topic[2]`** so merchants can subscribe
only to expiry warnings relevant to their own escrows.

| Field | Description |
|---|---|
| **Trigger** | Any escrow query (e.g. `get_escrow`, `get_escrows_by_merchant`) that observes an escrow whose `unlock_at - current_time <= WARNING_LEAD_TIME`. |
| **Topics** | `["lumenflow", "escrow_expiry_warning", merchant_address: Address]` |
| **Data** | `(escrow_id: String, unlock_at: u64, seconds_remaining: u64)` |

**Topic Details:**
- `topic[0]`: `"lumenflow"` — contract namespace.
- `topic[1]`: `"escrow_expiry_warning"` — event name.
- `topic[2]`: `merchant_address` — the merchant who owns the escrow. **Filterable.**

**Data Details:**
- `escrow_id`: The unique identifier of the escrow record.
- `unlock_at`: The ledger timestamp at which the escrow auto-cancels.
- `seconds_remaining`: `unlock_at - current_time` at the moment the warning was emitted.

**Configuration:**
- `WARNING_LEAD_TIME` is set via the admin entrypoint `set_escrow_warning_lead_time`
  and defaults to `86_400` seconds (24 hours). Changes are reported through the
  `config_updated` event with `param = "escrow_warning_lead_time"`.

**Example Decoded Payload:**
```json
["ESCROW_123", 1750000000, 82800]
```

---

### `config_updated`
Emitted when an admin changes a configurable contract parameter via `set_platform_fee`, `set_refund_window`, `set_min_refund_amount`, `set_multisig_expiry_duration`, or `set_escrow_warning_lead_time`.

| Field | Description |
|---|---|
| **Trigger** | Successful call to any admin `set_*` configuration function. |
| **Topics** | `["lumenflow", "config_updated"]` |
| **Payload** | `(param: String, old_value: i128, new_value: i128, admin: Address, timestamp: u64)` |

**Payload Details:**
- `param`: Name of the parameter changed. One of: `"platform_fee"`, `"refund_window"`, `"min_refund_amount"`, `"multisig_expiry_duration"`, `"escrow_warning_lead_time"`.
- `old_value`: The previous value of the parameter before the update.
- `new_value`: The new value of the parameter after the update.
- `admin`: The `Address` of the administrator who made the change.
- `timestamp`: The ledger timestamp at the time of the change.

**Example Decoded Payload:**
```json
["platform_fee", 0, 250, "G...ADMIN", 1750000000]
```

---

### `admin_action`
Emitted for administrative actions that are not covered by a more specific
event (e.g. audit-trail entries for privileged operations). The acting admin is
emitted as **`topic[2]`** so audit consumers can filter by administrator.

| Field | Description |
|---|---|
| **Trigger** | Successful execution of an audited admin operation. |
| **Topics** | `["lumenflow", "admin_action", admin: Address]` |
| **Data** | `(action: String, target: Address, timestamp: u64)` |

**Topic Details:**
- `topic[2]`: `admin` — the administrator who performed the action. **Filterable.**

**Data Details:**
- `action`: A short string identifying the action performed.
- `target`: The `Address` the action was applied to.
- `timestamp`: The ledger timestamp when the action was recorded.

---

### `fee_collected`
Emitted when the platform fee is collected from a payment.

| Field | Description |
|---|---|
| **Trigger** | A payment that incurs a non-zero platform fee. |
| **Topics** | `["lumenflow", "fee_collected", merchant_address: Address]` |
| **Data** | `(order_id: String, fee: i128)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

**Data Details:**
- `order_id`: The order identifier the fee was collected for.
- `fee`: The fee amount (in the token's smallest unit).

---

### `payment_failed`
Emitted when a payment attempt fails after being recorded (e.g. authorization
failure or insufficient funds).

| Field | Description |
|---|---|
| **Trigger** | A payment attempt that fails and is recorded as failed. |
| **Topics** | `["lumenflow", "payment_failed", merchant_address: Address]` |
| **Data** | `(order_id: String, payer: Address, reason: String)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

**Data Details:**
- `order_id`: The order identifier for the failed payment.
- `payer`: The `Address` of the account that attempted the payment.
- `reason`: A short string describing the failure reason.

---

### `refund_completed`
Emitted when a refund transfer is fully settled (distinct from
`refund_executed`, which marks execution start).

| Field | Description |
|---|---|
| **Trigger** | Successful settlement of an executed refund. |
| **Topics** | `["lumenflow", "refund_completed", merchant_address: Address]` |
| **Data** | `(refund_id: String, order_id: String, amount: i128)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant associated with the payment. **Filterable.**

**Data Details:**
- `refund_id`: The unique refund identifier.
- `order_id`: The associated payment order identifier.
- `amount`: The refunded amount (in the token's smallest unit).

---

### `multisig_approved`
Emitted when a signer approves a pending multi-signature payment.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `approve_multisig_payment`. |
| **Topics** | `["lumenflow", "multisig_approved"]` |
| **Data** | `(payment_id: String, signer: Address)` |

**Data Details:**
- `payment_id`: The multi-signature payment identifier.
- `signer`: The `Address` of the signer who approved.

---

### `multisig_cancelled`
Emitted when a pending multi-signature payment is cancelled.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `cancel_multisig_payment`. |
| **Topics** | `["lumenflow", "multisig_cancelled"]` |
| **Data** | `payment_id: String` |

---

### `payment_request_created`
Emitted when a merchant creates a pre-generated payment request.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `create_payment_request`. |
| **Topics** | `["lumenflow", "payment_request_created", merchant_address: Address]` |
| **Data** | `(request_id: String, amount: i128, expires_at: u64)` |

**Topic Details:**
- `topic[2]`: `merchant_address` — merchant that created the request. **Filterable.**

**Data Details:**
- `request_id`: The unique payment request identifier.
- `amount`: The requested amount (in the token's smallest unit).
- `expires_at`: The ledger timestamp after which the request expires.

---

### `payment_request_expired`
Emitted when a payment request expires without being paid.

| Field | Description |
|---|---|
| **Trigger** | Expiry processing of an unpaid payment request. |
| **Topics** | `["lumenflow", "payment_request_expired"]` |
| **Data** | `request_id: String` |

---

### `guardian_added`
Emitted when a guardian is added to the early-unpause guardian set.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `add_guardian`. |
| **Topics** | `["lumenflow", "guardian_added"]` |
| **Data** | `guardian: Address` |

---

### `guardian_removed`
Emitted when a guardian is removed from the early-unpause guardian set.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `remove_guardian`. |
| **Topics** | `["lumenflow", "guardian_removed"]` |
| **Data** | `guardian: Address` |

---

### `early_unpause_approved`
Emitted when a guardian approves an early unpause.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `approve_early_unpause` (before the threshold is reached). |
| **Topics** | `["lumenflow", "early_unpause_approved"]` |
| **Data** | `(guardian: Address, approvals: u32)` |

**Data Details:**
- `guardian`: The `Address` of the approving guardian.
- `approvals`: The number of approvals recorded so far.

---

### `contract_upgraded`
Emitted when the contract WASM is upgraded by an admin.

| Field | Description |
|---|---|
| **Trigger** | Successful call to `upgrade`. |
| **Topics** | `["lumenflow", "contract_upgraded"]` |
| **Data** | `(new_wasm_hash: BytesN<32>, admin: Address)` |

**Data Details:**
- `new_wasm_hash`: The hash of the newly installed WASM.
- `admin`: The `Address` of the administrator who performed the upgrade.

---

## Subscribing to Events

You can subscribe to LumenFlow events using any Stellar SDK or by querying Horizon/RPC directly.

### Via Stellar RPC (Recommended)
Soroban-RPC provides the `getEvents` method to query events within a ledger range.

**Example Request (JSON-RPC) — all `payment_processed` events:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "getEvents",
  "params": {
    "startLedger": 123456,
    "filters": [
      {
        "type": "contract",
        "contractIds": ["C...CONTRACT_ID"],
        "topics": [["AAAABAAAABlsdW1lbmZsb3cAAAA="]]
      }
    ],
    "pagination": { "limit": 10 }
  }
}
```

*Note: `AAAABAAAABlsdW1lbmZsb3cAAAA=` is the base64 XDR for the symbol `lumenflow`.*

### Via Horizon
While Soroban-RPC is preferred for real-time Soroban events, Horizon also exposes them via the `/events` endpoint:

```
https://horizon-testnet.stellar.org/contracts/{CONTRACT_ID}/events?cursor=now&topic1=lumenflow
```

---

## Decoding XDR Payloads

Events data is returned as XDR. To decode it in JavaScript using `stellar-sdk`:

```javascript
import { xdr, scValToNative } from '@stellar/stellar-sdk';

// Example: Decoding payment_processed data
const rawData = "AAAAE... (base64 XDR)";
const scVal = xdr.ScVal.fromXDR(rawData, 'base64');
const nativeData = scValToNative(scVal);

// payment_processed data is now (order_id, payer, amount)
// The merchant address is in topic[2], not in the data
console.log(nativeData);
// Output: ["ORDER_123", "G...PAYER", 1000n]
```

For more information on Soroban events, visit the [Stellar Developers Documentation](https://developers.stellar.org/docs/build/smart-contracts/getting-started/events).

---

## SDK event catalog

The TypeScript SDK ships a machine-readable version of the table above as
`EVENT_CATALOG` (`@lumenflow/sdk`), together with `parseLumenFlowEvent(raw)`
which decodes a raw Horizon / RPC event into a named, keyed shape:

```ts
import { parseLumenFlowEvent } from '@lumenflow/sdk';

const parsed = parseLumenFlowEvent({
  topic: ['lumenflow', 'payment_processed', merchantXdr],
  value: ['ORDER_123', payerAddr, 1000n],
});
// { name: 'payment_processed', merchant: <merchantXdr>,
//   data: { order_id: 'ORDER_123', payer: <payerAddr>, amount: 1000n } }
```

Cross-asset payments decode the same way, with the conversion details in `data`:

```ts
const parsed = parseLumenFlowEvent({
  topic: ['lumenflow', 'cross_asset_payment', merchantXdr],
  value: ['ORDER_123', payerAddr, sendAssetAddr, 10500000n, destAssetAddr, 10000000n, 9523809n],
});
// { name: 'cross_asset_payment', merchant: <merchantXdr>,
//   data: { order_id: 'ORDER_123', payer: <payerAddr>,
//           send_asset: <sendAssetAddr>, send_amount: 10500000n,
//           dest_asset: <destAssetAddr>, dest_amount: 10000000n,
//           exchange_rate: 9523809n } }
```

`parseLumenFlowEvent` throws `EventCompatError` for events that aren't in the
catalog, have a malformed topic, or whose data tuple arity doesn't match — so an
unrecognised or changed contract event surfaces loudly instead of being
silently mis-decoded.

The catalog is kept in lock-step with the contract by
`sdk/src/tests/contractEventCompat.test.ts`, which diffs it against the actual
`env.events().publish(...)` calls in `contracts/lumenflow/src` on every run.
A companion script (`scripts/check-events-reference.sh`) performs the same diff
against this document and runs in CI, so the reference can never drift from the
contract. **If you add or change a contract event, update `EVENT_CATALOG`, this
table, and re-run the check script.**

Every event documented above must appear in `EVENT_CATALOG` with a matching
`topics` layout and `data` field schema. Events that carry a merchant address
expose it as `topic[2]`; the catalog records this via the `merchantTopic: true`
flag so `parseLumenFlowEvent` can extract it into the `merchant` field.
