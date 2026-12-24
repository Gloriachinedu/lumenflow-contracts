# Time-Locked Payment Escrow Guide

LumenFlow supports trustless conditional payments via two escrow mechanisms:

1. **Time-locked escrow** (`create_escrow` / `release_escrow` / `cancel_escrow_before_lock`) — funds held until a timestamp expires.
2. **Conditional escrow hold** (`escrow_hold` / `escrow_release` / `escrow_cancel`) — funds locked until an arbiter releases them, with a timeout fallback. *(Issue #1111)*
3. **Net-term escrow** (`create_net_term_escrow`) — time-locked escrow pre-configured for B2B payment terms such as Net-30. *(Issue #1687)*

---

## Overview

### Time-Locked Escrow

```
Payer                   Contract                  Merchant
  │                        │                         │
  │── create_escrow ───────►│  (funds locked)         │
  │                        │                         │
  │      [ time passes… unlock_at reached ]          │
  │                        │                         │
  │                        │◄──── release_escrow ────│
  │                        │──── transfer funds ─────►│
  │                        │                         │
  ─── OR (before unlock_at) ───────────────────────────
  │── cancel_escrow_before_lock ──►│                  │
  │◄── refund ─────────────│                         │
```

### Conditional Escrow Hold (Issue #1111)

```
Payer                   Contract              Arbiter / Merchant
  │                        │                         │
  │── escrow_hold ─────────►│  (funds locked,          │
  │   + condition_hash      │   condition recorded)   │
  │                        │                         │
  │                        │◄──── escrow_release ────│
  │                        │   (arbiter any time, or │
  │                        │    anyone after timeout) │
  │                        │──── transfer funds ─────►│
  │                        │                         │
  ─── OR (before timeout_at) ──────────────────────────
  │── escrow_cancel ───────►│                         │
  │◄── refund ─────────────│                         │
```

---

## Conditional Escrow Hold Functions (Issue #1111)

### `escrow_hold`

Locks funds and records a SHA-256 `condition_hash` commitment on-chain. An `arbiter` address is designated to authorise the release.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- escrow_hold \
  --payer $PAYER_ADDR \
  --escrow_id "HOLD_001" \
  --merchant $MERCHANT_ADDR \
  --token $TOKEN_ADDR \
  --amount 5000 \
  --condition_hash "<32-byte-sha256-hash-hex>" \
  --arbiter $ARBITER_ADDR \
  --timeout_at 1785000000
```

**Parameters:**

| Parameter | Description |
|-----------|-------------|
| `payer` | Address funding the escrow. Must sign the call. |
| `escrow_id` | Unique, non-empty identifier. Max 64 characters. |
| `merchant` | Registered, active merchant that receives funds on release. |
| `token` | Allowed token contract address. |
| `amount` | Positive amount in stroops. |
| `condition_hash` | SHA-256 hash (exactly 32 bytes) of the off-chain condition document. |
| `arbiter` | Address authorised to call `escrow_release` before `timeout_at`. |
| `timeout_at` | Unix timestamp. After this the merchant (or anyone) can trigger release. |

**Returns:** The created `EscrowHold` record.

**Errors:**

| Error | Cause |
|-------|-------|
| `InvalidAmount` | `amount` ≤ 0 |
| `InvalidInput` | `escrow_id` empty, `timeout_at` ≤ now, or `condition_hash` ≠ 32 bytes |
| `TokenNotAllowed` | `token` not on the allow-list |
| `EscrowAlreadyExists` | An escrow with `escrow_id` already exists |
| `MerchantNotFound` | No merchant registered at `merchant` |
| `MerchantInactive` | Merchant has been deactivated |

---

### `escrow_release`

Releases funds to the merchant. Can be called by the **arbiter** at any time, or by **anyone** after `timeout_at`.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $ARBITER_KEY --network $NETWORK \
  -- escrow_release \
  --caller $ARBITER_ADDR \
  --escrow_id "HOLD_001"
```

**Errors:**

| Error | Cause |
|-------|-------|
| `EscrowNotFound` | No hold with `escrow_id` |
| `EscrowAlreadyFinalised` | Hold already released or cancelled |
| `EscrowNotUnlocked` | Caller is not arbiter and `timeout_at` has not passed |

---

### `escrow_cancel`

Returns locked funds to the payer. Only the **original payer** may cancel, and only **before** `timeout_at`.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- escrow_cancel \
  --caller $PAYER_ADDR \
  --escrow_id "HOLD_001"
```

**Errors:**

| Error | Cause |
|-------|-------|
| `EscrowNotFound` | No hold with `escrow_id` |
| `EscrowAlreadyFinalised` | Hold already released or cancelled |
| `EscrowUnauthorised` | Caller is not the payer |
| `EscrowLockExpired` | `timeout_at` passed; call `escrow_release` instead |

---

### `get_escrow_hold`

Read the current state of a conditional escrow hold.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_escrow_hold \
  --escrow_id "HOLD_001"
```

Returns an `EscrowHold` record:

```json
{
  "escrow_id": "HOLD_001",
  "payer": "G...",
  "merchant": "G...",
  "token": "C...",
  "amount": 5000,
  "condition_hash": "<32 bytes hex>",
  "arbiter": "G...",
  "timeout_at": 1785000000,
  "status": "Held",
  "created_at": 1784996400
}
```

**Status values:** `Held` | `Released` | `Cancelled`

---

## State Machine — Conditional Escrow Hold

```
         escrow_hold
              │
              ▼
            Held
           /    \
escrow_cancel    escrow_release
(payer only,    (arbiter any time,
 before         or anyone after
 timeout_at)    timeout_at)
      │               │
      ▼               ▼
  Cancelled        Released
```

---

## Events — Conditional Escrow Hold

| Event | Trigger | Payload |
|-------|---------|---------|
| `lumenflow/escrow_held` | `escrow_hold` succeeds | `(escrow_id, payer, merchant, amount, condition_hash)` |
| `lumenflow/escrow_released` | `escrow_release` succeeds | `(escrow_id, merchant, amount)` |
| `lumenflow/escrow_cancelled` | `escrow_cancel` succeeds | `(escrow_id, payer, amount)` |

---

## Integration Tests

The test suite in `contracts/lumenflow/src/test.rs` covers:

- **Hold → Release (arbiter):** Arbiter calls `escrow_release` before timeout.
- **Hold → Release (timeout):** Anyone calls `escrow_release` after `timeout_at`.
- **Hold → Cancel:** Payer calls `escrow_cancel` before timeout.
- **Cancel after timeout:** Must fail with `EscrowLockExpired`.
- **Double release:** Must fail with `EscrowAlreadyFinalised`.
- **Non-payer cancel:** Must fail with `EscrowUnauthorised`.
- **Non-arbiter early release:** Must fail with `EscrowNotUnlocked`.

---

## Time-Locked Escrow Functions (Original API)

### `create_escrow`

Locks `amount` tokens from the payer into the contract address.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- create_escrow \
  --payer $PAYER_ADDR \
  --merchant $MERCHANT_ADDR \
  --amount 5000 \
  --token $TOKEN_ADDR \
  --unlock_at 1785000000 \
  --order_id "ESCROW_001"
```

**Parameters:**

| Parameter | Description |
|-----------|-------------|
| `payer` | Address funding the escrow. Must sign the call. |
| `merchant` | Registered, active merchant that receives funds on release. |
| `amount` | Positive token amount (in stroops). |
| `token` | Allowed token contract address. |
| `unlock_at` | Unix timestamp after which `release_escrow` is valid. Must be in the future. |
| `order_id` | Unique, non-empty identifier. Max 64 characters. |

**Errors:**

| Error | Cause |
|-------|-------|
| `InvalidAmount` | `amount` ≤ 0 |
| `InvalidInput` | `order_id` empty or `unlock_at` ≤ current timestamp |
| `LockPeriodTooShort` | `unlock_at - created_at < MIN_LOCK_SECS` (see below) |
| `TokenNotAllowed` | `token` not on the allow-list |
| `EscrowAlreadyExists` | An escrow with `order_id` already exists |
| `MerchantNotFound` | No merchant registered at `merchant` |
| `MerchantInactive` | Merchant has been deactivated |

#### Minimum lock period

To prevent a payer and merchant from colluding to create and immediately
release an escrow in the same ledger (bypassing the intended time lock), the
contract enforces a minimum lock period between creation and `unlock_at`.

- `MIN_LOCK_SECS` is a contract constant, defaulting to **3600** (1 hour).
- `create_escrow` returns `PaymentError::LockPeriodTooShort` when
  `unlock_at - created_at < MIN_LOCK_SECS`.
- An `unlock_at` exactly `MIN_LOCK_SECS` after creation is accepted; one second
  less is rejected.
- Admins can override the minimum per merchant via `set_escrow_min_lock`:

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_escrow_min_lock \
  --merchant $MERCHANT_ADDR \
  --min_lock_secs 7200
```

When no per-merchant override is set, `MIN_LOCK_SECS` applies.

---

### `release_escrow`

Transfers locked funds to the merchant.  Can be called by **anyone** once
`unlock_at` has passed.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- release_escrow \
  --order_id "ESCROW_001"
```

**Errors:**

| Error | Cause |
|-------|-------|
| `EscrowNotFound` | No escrow with `order_id` |
| `EscrowAlreadyFinalised` | Escrow already released or cancelled |
| `EscrowNotUnlocked` | Current timestamp < `unlock_at` |

---

### `cancel_escrow_before_lock`

Returns locked funds to the payer.  Only the **original payer** may cancel,
and only **before** `unlock_at`.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- cancel_escrow_before_lock \
  --payer $PAYER_ADDR \
  --order_id "ESCROW_001"
```

**Errors:**

| Error | Cause |
|-------|-------|
| `EscrowNotFound` | No escrow with `order_id` |
| `EscrowAlreadyFinalised` | Escrow already released or cancelled |
| `EscrowUnauthorised` | Caller is not the escrow payer |
| `EscrowLockExpired` | Current timestamp ≥ `unlock_at` (use `release_escrow` instead) |

---

### `get_escrow`

Read the current state of a time-locked escrow.

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_escrow \
  --order_id "ESCROW_001"
```

Returns an `EscrowRecord`:

```json
{
  "order_id": "ESCROW_001",
  "payer": "G...",
  "merchant": "G...",
  "token": "C...",
  "amount": 5000,
  "unlock_at": 1785000000,
  "status": "Locked",
  "created_at": 1784996400
}
```

**Status values:** `Locked` | `Released` | `Cancelled`

---

## State Machine — Time-Locked Escrow

```
         create_escrow
              │
              ▼
           Locked
          /       \
cancel_before_lock  release_escrow
(before unlock_at)  (after unlock_at)
         │                 │
         ▼                 ▼
     Cancelled          Released
```

---

## Events — Time-Locked Escrow

| Event | Trigger | Payload |
|-------|---------|---------|
| `lumenflow/escrow_created` | `create_escrow` succeeds | `(order_id, amount)` |
| `lumenflow/escrow_released` | `release_escrow` succeeds | `(order_id, amount)` |
| `lumenflow/escrow_cancelled` | `cancel_escrow_before_lock` succeeds | `(order_id, amount)` |
| `lumenflow/escrow_expiry_warning` | Any escrow query where `unlock_at - current_time <= WARNING_LEAD_TIME` | `(order_id, merchant, unlock_at)` |

### Expiry warning

Escrows auto-cancel at `unlock_at` without further notice, so merchants can
miss the window to release funds proactively. The contract emits
`EscrowExpiryWarningEvent` (`lumenflow/escrow_expiry_warning`) whenever an
escrow is queried and its remaining lock time is at or below the configured
lead time:

```
unlock_at - current_time <= WARNING_LEAD_TIME
```

- `WARNING_LEAD_TIME` defaults to **86400** seconds (24 hours).
- Admins can change it via `set_escrow_warning_lead_time`:

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_escrow_warning_lead_time \
  --lead_time_secs 43200
```

- The SDK exposes the event in `eventCatalog.ts` as
  `escrow_expiry_warning`, and the off-chain event poller surfaces it as a
  webhook event so merchants can act before auto-cancellation.

---

## Use cases

### Delivery confirmation (conditional escrow)

A buyer locks funds in a conditional escrow. The `condition_hash` commits to a delivery-confirmation document. On delivery the arbiter (e.g. a logistics oracle) calls `escrow_release`. If delivery fails before the timeout the buyer calls `escrow_cancel`.

### Service milestone (conditional escrow)

A client locks funds for a freelancer with an arbiter (e.g. a project manager or DAO). On milestone completion the arbiter releases. If the project is cancelled before timeout the client cancels.

### Simple delivery confirmation (time-locked)

A buyer pays into time-locked escrow when placing an order. `unlock_at` is set to the expected delivery date plus a buffer. Once the timer expires the merchant calls `release_escrow`. If the buyer wants to cancel before delivery they call `cancel_escrow_before_lock`.

### Shopify B2B / Net-30 payment terms (net-term escrow)

B2B merchants selling through Shopify can offer **Net-30** (or any Net-N) payment
terms without taking on credit risk. The buyer's funds are committed at order
time — so the merchant knows the money exists — but they are not released to the
merchant until the net term elapses or the buyer confirms delivery.

```
Buyer (Shopify checkout)      Contract                 Merchant
  │                             │                        │
  │── create_net_term_escrow ──►│  (funds committed,     │
  │   net_days = 30             │   unlock_at =          │
  │                             │   created_at + 30d)    │
  │                             │                        │
  │      [ 30 days pass… unlock_at reached ]             │
  │                             │                        │
  │                             │◄──── release_escrow ───│
  │                             │──── transfer funds ───►│
  │                             │                        │
  ─── OR (before unlock_at) ─────────────────────────────
  │── cancel_escrow_before_lock ──►│                     │
  │◄── refund ──────────────────│                        │
```

**Flow:**

1. At order time the Shopify integration calls `create_net_term_escrow`, which
   creates a standard time-locked escrow with
   `unlock_at = created_at + (net_days * 86400)`.
2. Funds are held by the contract for the full net term. The merchant can see
   the committed funds immediately but cannot spend them.
3. After `unlock_at` the merchant (or anyone) calls `release_escrow` to settle.
4. If the buyer cancels the order before `unlock_at`, they call
   `cancel_escrow_before_lock` and are refunded in full.

Because net-term escrows are ordinary time-locked escrows under the hood, all
existing guarantees apply: the minimum lock period, the expiry warning event,
and the `EscrowNotUnlocked` / `EscrowLockExpired` error semantics.

#### SDK helper: `create_net_term_escrow`

The SDK wraps `create_escrow` so integrations do not have to compute the unlock
timestamp themselves:

```ts
import { create_net_term_escrow } from "@lumenflow/sdk";

const escrow = await create_net_term_escrow({
  merchant: MERCHANT_ADDR,
  amount: 500_000_000n, // 50 USDC in stroops
  net_days: 30,
  orderId: "SHOPIFY-ORDER-1042",
  token: TOKEN_ADDR,
  payer: BUYER_ADDR,
});
// escrow.unlock_at === escrow.created_at + 30 * 86400
```

| Argument | Description |
|----------|-------------|
| `merchant` | Registered, active merchant that receives funds on release. |
| `amount` | Positive amount in stroops. |
| `net_days` | Number of days until funds unlock. Must be ≥ 1. |
| `order_id` | Unique, non-empty identifier (max 64 characters). |
| `token` | Allowed token contract address. |
| `payer` | Address funding the escrow. Must sign the call. |

The helper computes `unlock_at = created_at + (net_days * 86400)` and delegates
to `create_escrow`, so it returns the same `EscrowRecord` and surfaces the same
errors (including `LockPeriodTooShort` if the resulting lock is shorter than
the merchant's minimum lock period).

#### Dashboard

Net-term escrows are surfaced **separately** from standard escrows in the
merchant dashboard:

- A dedicated **Net Terms** tab lists escrows created via
  `create_net_term_escrow`, showing the net term (e.g. `Net-30`), the unlock
  date, and the days remaining.
- Standard escrows continue to appear in the **Escrows** tab; net-term escrows
  are excluded from that list to avoid double counting committed funds.
- The dashboard summary distinguishes **Committed (Net Terms)** from
  **Locked (Standard Escrows)** so merchants can see how much revenue is
  pending settlement versus how much is held in ordinary escrows.
- Net-term escrows still emit the standard `lumenflow/escrow_created`,
  `lumenflow/escrow_released`, `lumenflow/escrow_cancelled` and
  `lumenflow/escrow_expiry_warning` events, so existing webhooks keep working.

---

## ADR: Net-30 Escrow Flow Design (Issue #1687)

**Status:** Accepted
**Context:** Shopify B2B merchants need to offer Net-30 payment terms.

### Problem

B2B buyers expect to pay on terms (typically Net-30), but merchants do not want
to ship goods on unsecured credit. Traditional solutions (invoices, factoring,
credit insurance) add cost and counterparty risk.

### Decision

Model Net-30 terms as a **time-locked escrow** whose `unlock_at` is derived from
the net term:

```
unlock_at = created_at + (net_days * 86400)
```

- Funds are committed at order time, giving the merchant certainty of payment.
- Funds are released to the merchant only after the net term elapses (via the
  existing permissionless `release_escrow`), or earlier if the buyer confirms
  delivery and the merchant releases.
- The buyer retains the right to `cancel_escrow_before_lock` until `unlock_at`,
  which covers order cancellations and failed fulfilment.

### Alternatives considered

1. **New contract entry point `create_net_term_escrow`.** Rejected: it would
   duplicate `create_escrow` validation and state. The SDK helper computes
   `unlock_at` client-side and reuses the audited contract path.
2. **Conditional escrow hold with an arbiter.** Rejected: Net-30 has no
   disputed condition to arbitrate; the term itself is the release condition,
   and adding an arbiter introduces an unnecessary trusted party.
3. **Off-chain invoicing with on-chain settlement later.** Rejected: it gives
   the merchant no guarantee that funds exist at order time.

### Consequences

- **Positive:** No new contract surface or migration; net-term escrows inherit
  all existing escrow guarantees (minimum lock period, expiry warnings, error
  semantics, events).
- **Positive:** Merchants get committed funds at order time with no credit risk.
- **Negative:** Funds are locked for up to 30 days, so buyers bear the
  opportunity cost; this is inherent to net terms.
- **Negative:** The dashboard must distinguish net-term escrows from standard
  escrows to avoid double counting committed funds.
- **Follow-up:** If partial settlement or early-payment discounts are needed,
  they can be layered on top via additional escrows rather than changing this
  design.

---

## Security notes

- Funds are held by the **contract address** itself, not by admin storage.
- `escrow_release` is **permissionless** after `timeout_at` — any address (including the merchant or a keeper bot) can trigger it.
- `escrow_cancel` requires the **payer's signature**. The arbiter cannot unilaterally return funds.
- The `condition_hash` is stored for auditability but is **not evaluated** inside the contract — off-chain verification is the arbiter's responsibility.
- The contract must be unpaused for all escrow operations.

---

## Error reference

Full error codes and remediation steps: [`docs/errors.md`](errors.md).

| Code | Name | Remediation |
|------|------|-------------|
| 100 | `EscrowNotFound` | Verify the `order_id` or `escrow_id` |
| 101 | `EscrowAlreadyExists` | Use a unique `order_id` or `escrow_id` |
| 102 | `EscrowNotUnlocked` | Wait until `unlock_at` / `timeout_at` before releasing |
| 103 | `EscrowAlreadyFinalised` | Escrow is complete; no further action needed |
| 104 | `EscrowUnauthorised` | Only the payer can cancel |
| 105 | `EscrowLockExpired` | Timeout passed; call `escrow_release` instead |
| 106 | `LockPeriodTooShort` | Set `unlock_at` at least `MIN_LOCK_SECS` (or the merchant override) after creation |

---

## Related documentation

- Net-30 / Shopify B2B payment terms: see the **Shopify B2B / Net-30 payment
  terms** use case and the **ADR: Net-30 Escrow Flow Design** above.
- SDK helper reference: `create_net_term_escrow` in `@lumenflow/sdk`.
