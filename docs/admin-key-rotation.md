# Admin Key Rotation

Complete operational reference for rotating the LumenFlow contract admin key.
The admin address controls all privileged contract operations — pausing,
token management, fee configuration, merchant lifecycle, payment cleanup, and
contract upgrades. Rotation must be treated as a critical operational event.

**⚠️ Two-person integrity required. Every mainnet rotation must be witnessed
and co-signed by a second authorized operator before execution.**

**⚠️ Multisig quorum required. `rotate_admin` does not take effect until a
quorum of admin signers has approved the pending rotation (default 2-of-3).
Pending rotations expire automatically after 48 hours.**

---

## Table of Contents

1. [When to Rotate](#1-when-to-rotate)
2. [How `transfer_admin` Works](#2-how-transfer_admin-works)
3. [Multisig Quorum Rotation (`rotate_admin`)](#3-multisig-quorum-rotation-rotate_admin)
4. [Auth Lockout — Know Before You Rotate](#4-auth-lockout--know-before-you-rotate)
5. [Prerequisites and HSM Setup](#5-prerequisites-and-hsm-setup)
6. [Planned Rotation Runbook](#6-planned-rotation-runbook)
7. [Emergency Rotation Runbook (Compromised Key)](#7-emergency-rotation-runbook-compromised-key)
8. [Incident Fallback — Admin Key Already Seized](#8-incident-fallback--admin-key-already-seized)
9. [Guardian-Based Early Unpause](#9-guardian-based-early-unpause)
10. [Post-Rotation Verification](#10-post-rotation-verification)
11. [Boundary Cases and Error Reference](#11-boundary-cases-and-error-reference)
12. [Two-Person Integrity Checklist](#12-two-person-integrity-checklist)
13. [Admin API IP Allowlisting](#13-admin-api-ip-allowlisting)
14. [Record Keeping](#14-record-keeping)

---

## 1. When to Rotate

| Scenario | Priority |
|----------|----------|
| Planned key rotation (every 90 days for mainnet) | Scheduled |
| Departure of an authorized key holder | Within 24 hours |
| Suspected or confirmed key compromise | **Immediate — see Emergency Runbook** |
| HSM device failure or replacement | Within 4 hours |
| Security audit finding | Per audit remediation SLA |
| `lumenflow/suspicious_activity` event with `ManyAuthFailures` reason | Investigate immediately; rotate if compromise confirmed |

---

## 2. How `transfer_admin` Works

Understanding the contract mechanics before executing a rotation prevents
irreversible mistakes.

### Function signature

```
transfer_admin(env, current_admin, new_admin) -> Result<(), PaymentError>
```

| Parameter | Type | Constraint |
|-----------|------|-----------|
| `current_admin` | `Address` | Must be the currently configured admin. Must sign the transaction. |
| `new_admin` | `Address` | The address to receive admin rights. Must be different from `current_admin` and must not be the zero address. |

### What it does

1. Calls `require_admin(env, &current_admin)` — verifies the caller is the
   stored admin and calls `current_admin.require_auth()`.
2. Checks `new_admin != current_admin` (blocks self-transfer).
3. Checks `new_admin` is not the all-zeros address (blocks permanent lockout).
4. Writes `new_admin` to the `Admin` instance storage key — **immediately and
   atomically**. There is no confirmation step or timelock.
5. Emits `lumenflow/admin_transferred` event with `(current_admin, new_admin)`.

### Irreversibility

`transfer_admin` takes effect in the same ledger it is executed. Once confirmed:

- The old admin address **immediately** loses all admin privileges.
- There is no cooldown, grace period, or undo path within the contract.
- If the `new_admin` key is inaccessible after transfer, **admin access is
  permanently lost** for that contract instance.

### Blocked cases (errors)

| Scenario | Error | Code |
|----------|-------|------|
| `current_admin` is not the stored admin | `Unauthorized` | 1 |
| `new_admin == current_admin` (self-transfer) | `InvalidAdminAddress` | 3 |
| `new_admin` is the all-zeros XDR address | `InvalidAdminAddress` | 3 |
| `current_admin` is in auth lockout | `AuthLockedOut` | 5 |
| Contract is paused | *(not blocked — rotation works while paused)* | — |

> **Note:** `transfer_admin` uses the bare `require_admin` helper, not
> `require_admin_rate_limited`, so the auth failure counter does **not** apply
> to `transfer_admin` itself. However, the lockout check in
> `require_admin_rate_limited` _does_ apply to all other admin functions. See
> section 4.

> **⚠️ `transfer_admin` bypasses multisig.** It is a single-signature,
> immediate transfer retained for break-glass recovery only. All normal
> rotations **must** use `rotate_admin` (section 3), which requires a multisig
> quorum and is logged to the admin audit log.

---

## 3. Multisig Quorum Rotation (`rotate_admin`)

`rotate_admin` is the supported path for admin key rotation. It uses the
contract's multisig controls (`multisigControls.ts`) to require a quorum of
current admin signers to approve a new admin key before it is accepted.

### Function signatures

```
rotate_admin(env, proposer, new_admin) -> Result<(), PaymentError>
approve_admin_rotation(env, signer) -> Result<(), PaymentError>
cancel_admin_rotation(env, signer) -> Result<(), PaymentError>
```

| Parameter | Type | Constraint |
|-----------|------|-----------|
| `proposer` | `Address` | Must be a current admin signer. Must sign the transaction. |
| `new_admin` | `Address` | Must differ from the current admin and must not be the zero address. |
| `signer` | `Address` | Must be a current admin signer. Must sign the transaction. |

### Quorum configuration

| Setting | Default | Notes |
|---------|---------|-------|
| Admin signer set | 3 signers | Configured via the multisig controls; all signers must be current admin signers. |
| Quorum threshold | **2-of-3** | Configurable through the multisig controls (e.g. 3-of-5 for high-value deployments). |
| Pending rotation timeout | **48 hours** | A pending rotation that has not reached quorum within 48 hours expires automatically and must be re-proposed. |

### What it does

1. `rotate_admin` verifies the proposer is a current admin signer and calls
   `proposer.require_auth()`.
2. Validates `new_admin != current_admin` and that `new_admin` is not the
   all-zeros address.
3. Creates a **pending rotation** record (proposer, `new_admin`, creation
   timestamp, approval list). The admin key is **not** changed yet.
4. Each additional admin signer calls `approve_admin_rotation` from their own
   key. When the approval count reaches the configured quorum, the pending
   rotation is applied atomically: `new_admin` becomes the stored admin and the
   pending record is cleared.
5. Every state change (proposed, approved, applied, cancelled, expired) is
   written to the **admin audit log** and emitted as an on-chain event.

### Pending rotation timeout

A pending rotation is valid for **48 hours** from the time it was proposed. If
the quorum is not reached within that window:

- The pending rotation is treated as expired and can no longer be approved.
- The admin key remains unchanged.
- An `admin_rotation_expired` entry is written to the admin audit log.
- A new rotation must be proposed from scratch with `rotate_admin`.

### Cancelling a pending rotation

Any **current admin signer** — not just the proposer — can cancel a pending
rotation at any time before it is applied:

```bash
stellar contract invoke --id $CONTRACT_ID \
  --source-account "$SIGNER_KEY" \
  --network $NETWORK \
  -- cancel_admin_rotation \
  --signer "$SIGNER_ADDR"
```

Cancellation clears the pending rotation and writes an `admin_rotation_cancelled`
entry to the admin audit log. This is the correct response if a rotation was
proposed in error, if the new admin key is suspected to be compromised, or if
the rotation window has passed.

### Admin audit log

Every rotation lifecycle transition is recorded in the admin audit log:

| Audit entry | When written |
|-------------|--------------|
| `admin_rotation_proposed` | `rotate_admin` accepted; pending rotation created |
| `admin_rotation_approved` | An admin signer approves the pending rotation |
| `admin_rotation_applied` | Quorum reached; new admin key accepted |
| `admin_rotation_cancelled` | `cancel_admin_rotation` called by an admin signer |
| `admin_rotation_expired` | 48-hour window elapsed without quorum |

### Blocked cases (errors)

| Scenario | Error | Code |
|----------|-------|------|
| Caller is not a current admin signer | `Unauthorized` | 1 |
| `new_admin == current_admin` (self-transfer) | `InvalidAdminAddress` | 3 |
| `new_admin` is the all-zeros XDR address | `InvalidAdminAddress` | 3 |
| Signer has already approved this rotation | `AlreadyApproved` | — |
| Pending rotation has expired (48 h) | `RotationExpired` | — |
| No pending rotation to approve/cancel | `NoPendingRotation` | — |
| Contract is paused | *(not blocked — rotation works while paused)* | — |

---

## 4. Auth Lockout — Know Before You Rotate

The contract tracks failed admin authentication attempts to detect brute-force
probing.

### Lockout parameters (from `storage.rs`)

| Constant | Value | Approximate real time |
|----------|-------|----------------------|
| `AUTH_MAX_FAILURES` | 10 | — |
| `AUTH_FAILURE_WINDOW_LEDGERS` | 100 ledgers | ~8 minutes |
| `AUTH_LOCKOUT_LEDGERS` | 1 000 ledgers | ~83 minutes |

After 10 failed admin-auth attempts within a 100-ledger window, the offending
address is locked out for 1 000 ledgers (~83 minutes). Any admin function
guarded by `require_admin_rate_limited` returns `AuthLockedOut` (5) for that
address until the lockout expires.

The `lumenflow/suspicious_activity` event with reason `ManyAuthFailures` is
emitted on the 10th failure.

### Which functions are affected

All admin-callable functions except `transfer_admin` use
`require_admin_rate_limited` and are therefore blocked during a lockout:

```
pause_contract         pause_with_reason      unpause_contract
set_payment_cleanup_period  set_platform_fee  set_large_payment_threshold
add_allowed_token      remove_allowed_token   set_refund_window
set_min_refund_amount  deactivate_merchant    reactivate_merchant
verify_merchant        cleanup_expired_payments  archive_payment_record
reset_auth_lockout     upgrade                set_contract_version
rotate_admin           approve_admin_rotation cancel_admin_rotation
```

`transfer_admin` uses the non-rate-limited `require_admin` helper, so it is
**not blocked** during a lockout. You can still rotate the admin key even if
the current admin address is locked out.

> **Note:** `rotate_admin`, `approve_admin_rotation`, and
> `cancel_admin_rotation` are rate-limited. If a signer is locked out, wait for
> the lockout to expire (~83 minutes) or have another admin signer propose or
> approve the rotation.

### Clearing a lockout without waiting

If the legitimate admin is accidentally locked out, the admin can call
`reset_auth_lockout` to clear the counter for any address (including itself):

```bash
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY \
  --network $NETWORK \
  -- reset_auth_lockout \
  --admin $ADMIN_ADDR \
  --address $LOCKED_ADDR
```

`reset_auth_lockout` is itself guarded by `require_admin_rate_limited`, so if
the admin address is locked out it must wait ~83 minutes for the lockout to
expire before calling it — or execute `transfer_admin` to a fresh address first
and then use the new admin to clear the lockout on the old address.

---

## 5. Prerequisites and HSM Setup

### Required hardware

The admin key **must** be stored in a Hardware Security Module (HSM) for all
production (mainnet) deployments:

| HSM Option | Notes |
|------------|-------|
| YubiHSM 2 | Recommended for on-premises deployments |
| Thales Luna Network HSM | Enterprise deployments |
| AWS CloudHSM | AWS-hosted infrastructure |
| Ledger Hardware Wallet | Acceptable for smaller deployments |

Testnet and staging may use software keys but **must never share key material
with mainnet**.

### HSM initial setup (per device)

```bash
# Initialize the HSM domain and authentication key
yubihsm-shell -p password \
  -c "put authkey 0 admin-auth 1 all all <ADMIN_AUTH_PASSWORD>"

# Generate the admin signing key on-device (private key never leaves)
yubihsm-shell -p <ADMIN_AUTH_PASSWORD> \
  -c "generate asymmetric 0 admin-key 1 sign-eddsa ed25519"

# Export the public key for use as the admin address
yubihsm-shell -p <ADMIN_AUTH_PASSWORD> \
  -c "get public-key 0 admin-key"
```

Store the HSM authentication password in a secrets manager (HashiCorp Vault,
AWS Secrets Manager). For mainnet, split the password across at least two key
holders using Shamir's Secret Sharing.

### Pre-rotation checklist

- [ ] Both operators have authenticated to their HSM devices
- [ ] Both operators are on an encrypted call or are physically co-located
- [ ] Stellar CLI is installed and configured
- [ ] `CONTRACT_ID` is confirmed and verified on-chain
- [ ] New admin public address has been generated on the replacement HSM and verified
- [ ] New admin account is funded with XLM for transaction fees
- [ ] A funded Stellar account is available to serve as the transaction fee payer
- [ ] Quorum of admin signers is available and reachable within the 48-hour window
- [ ] Multisig quorum threshold confirmed (default 2-of-3)

---

## 6. Planned Rotation Runbook

Use this runbook for scheduled, routine key rotations with no active security
incident.

### Step 1 — Generate the new admin key (before the rotation window)

```bash
# On the replacement HSM
yubihsm-shell -p <NEW_HSM_AUTH_PASSWORD> \
  -c "generate asymmetric 0 new-admin-key 1 sign-eddsa ed25519"

# Record the new public address
NEW_ADMIN_ADDR=$(yubihsm-shell -p <NEW_HSM_AUTH_PASSWORD> \
  -c "get public-key 0 new-admin-key")

echo "New admin address: $NEW_ADMIN_ADDR"
```

Fund the new admin address with XLM:

```bash
# Testnet:
curl "https://friendbot.stellar.org?addr=$NEW_ADMIN_ADDR"

# Mainnet: transfer from an exchange or funded wallet
```

### Step 2 — Confirm the current admin is operational

Verify the current admin can authenticate by calling a read-only admin function:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$CURRENT_ADMIN_KEY" \
  --network mainnet \
  -- get_global_payment_stats \
  --admin "$CURRENT_ADMIN_ADDR" \
  --date_start null --date_end null
```

If this fails with `AuthLockedOut`, the admin address is under a lockout. Wait
~83 minutes for it to expire, or follow the lockout-clearing steps in section 3.

### Step 3 — Pause the contract (recommended for mainnet)

Prevents new payments from being processed during the handover window. Use
`pause_with_reason` for mainnet to record the reason on-chain:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$CURRENT_ADMIN_KEY" \
  --network mainnet \
  -- pause_with_reason \
  --admin "$CURRENT_ADMIN_ADDR" \
  --reason "Scheduled admin key rotation"
```

`pause_with_reason` sets a **7-day unpause timelock**. Plan the rotation window
so the contract can be unpaused within 7 days, or use `pause_contract` (no
timelock) for short planned windows. See section 8 for early guardian unpause.

### Step 4 — Propose the rotation with `rotate_admin`

The witness operator must observe the full command, parameters, and transaction
result before the executor submits. The proposer must be a current admin signer:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$PROPOSER_KEY" \
  --network mainnet \
  -- rotate_admin \
  --proposer "$PROPOSER_ADDR" \
  --new_admin "$NEW_ADMIN_ADDR"
```

This creates a **pending rotation** and writes an `admin_rotation_proposed`
entry to the admin audit log. The admin key has **not** changed yet. Record the
**transaction hash** immediately.

> The pending rotation expires **48 hours** after this transaction. Complete
> steps 5 and 6 within that window or the rotation must be re-proposed.

### Step 5 — Collect quorum approvals

Each additional admin signer approves the pending rotation from their own key
until the configured quorum is reached (default 2-of-3, i.e. one approval after
the proposal):

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$SIGNER_KEY" \
  --network mainnet \
  -- approve_admin_rotation \
  --signer "$SIGNER_ADDR"
```

When the quorum is reached, the rotation is applied atomically: `new_admin`
becomes the stored admin, the pending record is cleared, and an
`admin_rotation_applied` entry is written to the admin audit log.

If the rotation must be abandoned at any point, **any current admin signer**
can cancel it (see section 3):

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$SIGNER_KEY" \
  --network mainnet \
  -- cancel_admin_rotation \
  --signer "$SIGNER_ADDR"
```

### Step 6 — Verify the transfer on-chain

Use the **new** admin key to call an admin-only function:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$NEW_ADMIN_KEY" \
  --network mainnet \
  -- get_global_payment_stats \
  --admin "$NEW_ADMIN_ADDR" \
  --date_start null --date_end null
```

A successful response confirms the new admin is active. Confirm the old admin
is rejected:

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$OLD_ADMIN_KEY" \
  --network mainnet \
  -- pause_contract \
  --admin "$OLD_ADMIN_ADDR"
# Expected: error Unauthorized (1)
```

### Step 7 — Unpause the contract

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$NEW_ADMIN_KEY" \
  --network mainnet \
  -- unpause_contract \
  --admin "$NEW_ADMIN_ADDR"
```

If you used `pause_with_reason` and the 7-day timelock has not yet expired,
`unpause_contract` returns `TimelockActive` (72). Wait for the timelock to
expire, or use the guardian early-unpause path described in section 8.

### Step 8 — Retire the old HSM

- Revoke the old HSM authentication key.
- Physically destroy or securely wipe per your organization's decommissioning
  policy.
- Update all secret stores and CI secrets with the new admin address.

---

## 7. Emergency Rotation Runbook (Compromised Key)

Use this runbook if the admin key is known or suspected to be compromised.

> **Do not delay.** A compromised admin key can pause the contract, change fee
> recipients, deactivate merchants, archive payments, or transfer admin rights
> to an attacker-controlled address.

### Immediate response (0–30 minutes)

**1. Alert the security team**

Contact `security@lumenflow.dev` and your internal incident commander
immediately. Open an incident channel.

**2. Attempt to seize the admin role before the attacker does**

If a pre-generated emergency backup key exists on a secondary HSM, proceed
immediately. If not, generate one now (section 6, step 1).

Use the multisig path first: propose the rotation with `rotate_admin` and
collect quorum approvals from the remaining admin signers as fast as possible.
The 48-hour pending window is ample for an emergency, but do not wait on it —
collect approvals immediately.

```bash
# Propose the emergency rotation (proposer must be a current admin signer)
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$EMERGENCY_PROPOSER_KEY" \
  --network mainnet \
  -- rotate_admin \
  --proposer "$EMERGENCY_PROPOSER_ADDR" \
  --new_admin "$EMERGENCY_ADMIN_ADDR"

# Each remaining admin signer approves until quorum is reached
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$SIGNER_KEY" \
  --network mainnet \
  -- approve_admin_rotation \
  --signer "$SIGNER_ADDR"
```

> **Break-glass only:** if the compromised key is one of the admin signers and
> the remaining signers cannot reach quorum, `transfer_admin` from the
> compromised address is the only single-signature escape hatch. It bypasses
> multisig and is **not** logged as a multisig rotation. Use it only when the
> attacker is actively racing you, and record the justification in the incident
> report.

```bash
# Break-glass fallback — single signature, no quorum
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$COMPROMISED_ADMIN_KEY" \
  --network mainnet \
  -- transfer_admin \
  --current_admin "$COMPROMISED_ADMIN_ADDR" \
  --new_admin "$EMERGENCY_ADMIN_ADDR"
```

**3. Pause immediately after transfer**

```bash
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$EMERGENCY_ADMIN_KEY" \
  --network mainnet \
  -- pause_with_reason \
  --admin "$EMERGENCY_ADMIN_ADDR" \
  --reason "Security incident — admin key compromise suspected"
```

**4. Audit on-chain events since suspected compromise**

Query Horizon for all events emitted by the contract since the suspected
compromise timestamp. Pay particular attention to:

| Event | What it signals |
|-------|----------------|
| `lumenflow/admin_transferred` | Attacker may have transferred admin to themselves |
| `admin_rotation_proposed` / `admin_rotation_approved` / `admin_rotation_applied` | Attacker may have proposed or approved a rotation (admin audit log) |
| `admin_rotation_cancelled` / `admin_rotation_expired` | A pending rotation was cancelled or timed out |
| `lumenflow/contract_paused` | Attacker may have paused to deny service |
| `lumenflow/merchant_deactivated` | Attacker may have silenced merchants |
| `lumenflow/payment_archived` | Attacker may have deleted payment records |
| `lumenflow/token_allowed` / `token_removed` | Attacker may have manipulated token whitelist |
| `lumenflow/suspicious_activity` | Contract-level anomaly detection fired |

```bash
# Fetch all recent events (Horizon REST API)
curl "https://horizon.stellar.org/contracts/<CONTRACT_ID>/events?order=desc&limit=200"
```

### Containment (30 minutes – 4 hours)

- Rotate all secrets associated with the compromised key (deployment keys,
  CI secrets, webhook tokens, monitoring credentials).
- Notify affected merchants and users if any merchant deactivations or payment
  record manipulations occurred.
- File an internal incident report following your organization's IRP.

### Recovery (4–24 hours)

- Complete section 9 post-rotation verification.
- Unpause the contract once all malicious activity is contained (section 8 for
  early guardian unpause if the 7-day timelock applies).
- Publish a security advisory per [SECURITY.md](../SECURITY.md).
- Perform a full audit of contract state to verify integrity.

---

## 8. Incident Fallback — Admin Key Already Seized

This is the worst-case scenario: an attacker has already called `transfer_admin`
and the contract admin is now under the attacker's control.

### What you can and cannot do

| Action | Possible? | Notes |
|--------|-----------|-------|
| Re-take admin via `transfer_admin` | ❌ No | Only the current admin can call `transfer_admin`. If the attacker holds admin, they control it. |
| Re-take admin via `rotate_admin` | ❌ No | Requires a quorum of current admin signers; the attacker controls the signer set. |
| Pause the contract yourself | ❌ No | `pause_contract` is admin-only. |
| Read contract state | ✅ Yes | All read functions remain publicly accessible. |
| Call guardian early-unpause | ✅ Yes | If guardians were set before the seizure, they can vote for early unpause after a legitimate pause. Irrelevant if attacker hasn't paused. |
| Deploy a new contract instance | ✅ Yes | The safest recovery path. |

### Recovery procedure

**1. Immediately assess damage**

Audit all events from the `admin_transferred` transaction forward (see section 6
step 4). Determine whether payments were archived, tokens manipulated, or
merchants deactivated.

**2. Deploy a new contract instance**

```bash
git checkout <last-known-good-release-tag>
NETWORK=mainnet SOURCE_ACCOUNT=<deployer-secret> ./scripts/deploy.sh
```

Re-initialise with a new admin key:

```bash
stellar contract invoke \
  --id "$NEW_CONTRACT_ID" \
  --source-account "$NEW_ADMIN_KEY" \
  --network mainnet \
  -- set_admin --admin "$NEW_ADMIN_ADDR"
```

**3. Migrate integrations**

Update all integration points to the new contract ID:
- SDK configuration (`.lumenflow.toml`)
- Frontend environment variables (`LUMENFLOW_CONTRACT_ID`)
- Webhook Horizon SSE subscriptions
- CI/CD secrets
- Monitoring dashboards

**4. Re-register merchants**

Merchants must re-register on the new contract instance. Contact each merchant
with migration instructions.

**5. Notify Stellar validators (if warranted)**

For large-scale theft, contact the [Stellar Development Foundation security
team](https://www.stellar.org/security) and relevant Stellar validator operators.
Coordinate with your legal counsel for any required disclosures.

**6. Publish a post-mortem**

Follow the disclosure policy in [SECURITY.md](../SECURITY.md). A full incident
post-mortem should be published within 30 days.

---

## 9. Guardian-Based Early Unpause

When the contract is paused via `pause_with_reason`, a 7-day unpause timelock
is activated. The contract cannot be unpaused by the admin alone until the
timelock expires. To recover without waiting 7 days, 3 of the 5 registered
pause guardians must approve early unpause.

### Setting up guardians (before an incident)

```bash
# Register exactly 5 guardian addresses (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY \
  --network $NETWORK \
  -- set_pause_guardians \
  --admin $ADMIN_ADDR \
  --guardians '["<guard1>","<guard2>","<guard3>","<guard4>","<guard5>"]'
```

Guardians should be:
- Held by trusted operators who are independent of the admin key holder
- Distributed across at least 3 different people or teams
- Stored on separate HSMs or hardware wallets

### Guardian early-unpause procedure

Each guardian calls `approve_early_unpause` from their own key. No admin
involvement is needed:

```bash
stellar contract invoke --id $CONTRACT_ID \
  --source-account $GUARDIAN_KEY_N \
  --network $NETWORK \
  -- approve_early_unpause \
  --guardian $GUARDIAN_ADDR_N
```

When 3 of the 5 guardians have approved, the contract **automatically unpauses**
and clears the timelock, pause reason, and approval list. No further admin
call is needed.

### Guardian approval rules

| Rule | Detail |
|------|--------|
| Minimum approvals to auto-unpause | 3 out of 5 (`EARLY_UNPAUSE_THRESHOLD = 3`) |
| Each guardian may vote once per pause event | Duplicate vote returns `AlreadyApprovedUnpause` (74) |
| Non-guardian address returns | `NotAPauseGuardian` (75) |
| Approval list is cleared on unpause | Guardians must re-vote after each new `pause_with_reason` |

### Guardian errors

| Code | Name | When |
|------|------|------|
| 75 | `NotAPauseGuardian` | Caller not in the guardian list |
| 74 | `AlreadyApprovedUnpause` | Guardian has already voted for this pause event |

---

## 10. Post-Rotation Verification

Complete this checklist after every rotation (planned or emergency).

### Verification commands

```bash
# 1. Confirm new admin is accepted for an admin-only read
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$NEW_ADMIN_KEY" \
  --network $NETWORK \
  -- get_global_payment_stats \
  --admin "$NEW_ADMIN_ADDR" \
  --date_start null --date_end null
# Expected: GlobalStats object returned (no error)

# 2. Confirm old admin is rejected
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$OLD_ADMIN_KEY" \
  --network $NETWORK \
  -- pause_contract \
  --admin "$OLD_ADMIN_ADDR"
# Expected: error PaymentError::Unauthorized (1)

# 3. Confirm contract is unpaused and accepting payments
stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source-account "$ANY_KEY" \
  --network $NETWORK \
  -- get_contract_version
# Expected: version string returned

# 4. Confirm the rotation events and admin audit log entries on-chain
curl "https://horizon.stellar.org/contracts/$CONTRACT_ID/events?order=desc&limit=10" \
  | jq '.._embedded.records[] | select(.type=="contract") | {topic: .topic, value: .value}'
# Expect: admin_rotation_proposed, admin_rotation_approved (per signer),
#         admin_rotation_applied (and lumenflow/admin_transferred)
```

### Verification checklist

- [ ] New admin key successfully calls `get_global_payment_stats`
- [ ] Old admin key returns `Unauthorized` on any admin-only function
- [ ] `admin_rotation_proposed`, `admin_rotation_approved`, and `admin_rotation_applied` entries present in the admin audit log
- [ ] `lumenflow/admin_transferred` event visible in Horizon with correct `(old, new)` payload
- [ ] Pending rotation record cleared (no lingering pending rotation)
- [ ] Contract is unpaused (or pause state is intentional)
- [ ] All CI/CD secrets updated to new admin key and address
- [ ] All monitoring alert configs reference new admin address
- [ ] Secrets manager updated

---

## 11. Boundary Cases and Error Reference

### `rotate_admin` error table

| Scenario | Error | Code | What to do |
|----------|-------|------|------------|
| Caller is not a current admin signer | `Unauthorized` | 1 | Verify you are signing with a key in the current admin signer set. |
| `new_admin == current_admin` | `InvalidAdminAddress` | 3 | Use a different address for the new admin. |
| `new_admin` is the all-zeros address | `InvalidAdminAddress` | 3 | Generate a real funded Stellar keypair. |
| Signer already approved this rotation | `AlreadyApproved` | — | Wait for other signers to approve. |
| Pending rotation older than 48 hours | `RotationExpired` | — | Re-propose the rotation with `rotate_admin`. |
| No pending rotation exists | `NoPendingRotation` | — | Propose a rotation first with `rotate_admin`. |
| Contract is paused | *(no error)* | — | Rotation is not blocked by the pause flag. |

### `transfer_admin` error table

| Scenario | Error | Code | What to do |
|----------|-------|------|------------|
| Caller is not the current admin | `Unauthorized` | 1 | Verify you are signing with the correct key matching the current admin address. |
| `new_admin == current_admin` | `InvalidAdminAddress` | 3 | Use a different address for the new admin. |
| `new_admin` is the all-zeros address | `InvalidAdminAddress` | 3 | Generate a real funded Stellar keypair. |
| Current admin is in auth lockout | `AuthLockedOut` | 5 | `transfer_admin` uses the non-rate-limited `require_admin` helper — lockout does **not** block it. If you receive this, double-check you are calling `transfer_admin`, not another admin function. |
| Contract is paused | *(no error)* | — | `transfer_admin` is not blocked by the pause flag. You can rotate while paused. |

### Unpause errors after rotation

| Scenario | Error | Code | What to do |
|----------|-------|------|------------|
| `pause_with_reason` was used and timelock active | `TimelockActive` | 72 | Wait for the 7-day timelock to expire, or use guardian early-unpause (section 8). |
| Guardian approvals < 3 | `InsufficientUnpauseSignatures` | 73 | Collect more guardian votes. |
| Guardian already voted | `AlreadyApprovedUnpause` | 74 | Wait for other guardians to vote. |
| Caller is not a guardian | `NotAPauseGuardian` | 75 | Only addresses registered via `set_pause_guardians` can vote. |

### Concurrent rotation attempts

Only one pending rotation can exist at a time. A second `rotate_admin` call
while a rotation is pending is rejected; cancel the existing pending rotation
with `cancel_admin_rotation` (callable by any current admin signer) before
proposing a new one. For `transfer_admin`, the first transaction to be included
in a ledger wins; the second will fail with `Unauthorized` because the admin
has already changed. Always confirm the transaction hash on Horizon before
declaring the rotation complete.

### Pending rotation timeout (48 hours)

If the quorum is not reached within 48 hours of the `rotate_admin` proposal,
the pending rotation expires. Approvals after expiry fail with
`RotationExpired`, the admin key is unchanged, and an `admin_rotation_expired`
entry is written to the admin audit log. Re-propose with `rotate_admin` to
restart the 48-hour window.

### Transfer to a funded-but-unregistered Stellar account

`transfer_admin` accepts any non-zero Stellar address, including accounts that
have never been funded. If the new admin account has no XLM balance, it cannot
sign transactions on the Stellar network. The contract will hold the address as
admin but no admin operations will be executable.

**Always verify the new admin address is funded and the key is accessible before
executing the transfer.**

### Re-transfer after mistake

If the wrong address was transferred to but the key is still accessible, call
`transfer_admin` again from the mistaken address to the correct one:

```bash
stellar contract invoke --id $CONTRACT_ID \
  --source-account "$WRONG_ADMIN_KEY" \
  --network $NETWORK \
  -- transfer_admin \
  --current_admin "$WRONG_ADMIN_ADDR" \
  --new_admin "$CORRECT_ADMIN_ADDR"
```

If the key for the mistaken address is **not** accessible, admin is permanently
lost — deploy a new contract instance (section 7).

---

## 12. Two-Person Integrity Checklist

All production key rotations must be witnessed. Both operators sign the
rotation log.

| Step | Operator 1 (Executor) | Operator 2 (Witness) |
|------|-----------------------|----------------------|
| New admin key generated and public address verified | ☐ | ☐ |
| New admin account funded (XLM balance confirmed) | ☐ | ☐ |
| `rotate_admin` proposal command reviewed before execution | ☐ | ☐ |
| Quorum approvals collected within the 48-hour window | ☐ | ☐ |
| Transaction hashes recorded (proposal + each approval) | ☐ | ☐ |
| Admin audit log entries confirmed (`proposed`/`approved`/`applied`) | ☐ | ☐ |
| On-chain verification completed (new admin accepted, old rejected) | ☐ | ☐ |
| Contract unpaused and accepting payments | ☐ | ☐ |
| Old HSM device decommissioned | ☐ | ☐ |
| All secret stores updated | ☐ | ☐ |
| CI/CD secrets updated | ☐ | ☐ |
| Rotation log filed | ☐ | ☐ |

### Rotation log template

```
Date:              YYYY-MM-DD HH:MM UTC
Network:           mainnet | testnet
Old admin address: G...
New admin address: G...
Quorum threshold:  2-of-3 (default) / <configured>
Proposal tx hash:  <Stellar transaction ID>
Approval tx hashes: <Stellar transaction IDs, one per signer>
Horizon event:     lumenflow/admin_transferred confirmed at ledger <N>
Audit log entries: admin_rotation_proposed / _approved / _applied
Executor:          [Name, role]
Witness:           [Name, role]
Reason:            Planned / Compromise / HSM failure / Personnel change
Contract paused:   Yes / No
Contract unpaused: Yes / No (if No, explain)
Notes:
```

Store the completed log in your organization's secure audit trail system.

---

## 13. Admin API IP Allowlisting

Admin API endpoints (contract pause, emergency withdrawal, merchant
suspension, and the other privileged operations listed in section 3) are
protected by an IP allowlist middleware. Requests that do not originate from
an allowlisted CIDR are rejected with **HTTP 403 Forbidden** before any
authentication check runs — a non-allowlisted caller never receives `401`, so
no information about credential validity is leaked.

### Configuration

The allowlist is configured with a single environment variable holding a
comma-separated list of CIDR ranges:

| Variable | Format | Example |
|----------|--------|---------|
| `ADMIN_API_IP_ALLOWLIST` | Comma-separated IPv4/IPv6 CIDRs | `10.0.0.0/8,192.168.10.0/24,203.0.113.7/32` |

Notes:

- A bare address without a prefix is treated as a single-host range
  (`203.0.113.7` ≡ `203.0.113.7/32`).
- Whitespace around entries is ignored.
- If the variable is **unset or empty**, the middleware fails closed: all
  admin API requests are rejected with `403`. Never deploy admin endpoints
  without an explicit allowlist.
- Changes take effect on service restart (or config reload, where supported);
  the allowlist is not hot-reloaded from the environment.

Example deployment configuration:

```bash
# .env / secrets manager entry
ADMIN_API_IP_ALLOWLIST="10.0.0.0/8,192.168.10.0/24,203.0.113.7/32"
```

### Expected behaviour

| Caller IP | Result |
|-----------|--------|
| Inside an allowlisted CIDR, valid credentials | Request processed normally |
| Inside an allowlisted CIDR, invalid credentials | `401 Unauthorized` |
| Outside every allowlisted CIDR | `403 Forbidden` (regardless of credentials) |
| Allowlist unset/empty | `403 Forbidden` for all callers |

### Adding an operator IP range

1. Obtain the new operator's egress IP or VPN range from the operator and
   confirm it is a static, dedicated range (not a shared consumer ISP pool).
2. Add the CIDR to `ADMIN_API_IP_ALLOWLIST` in the secrets manager — never
   commit it to the repository.
3. Roll the service so the new value is loaded.
4. Verify from the new range:

   ```bash
   curl -s -o /dev/null -w "%{http_code}\n" \
     -H "Authorization: Bearer $ADMIN_TOKEN" \
     https://api.example.com/admin/health
   # Expected: 200
   ```

5. Verify a non-allowlisted source is still blocked (see below).

### Removing an operator IP range

1. Remove the CIDR from `ADMIN_API_IP_ALLOWLIST` and roll the service.
2. Confirm the removed range now receives `403`:

   ```bash
   curl -s -o /dev/null -w "%{http_code}\n" \
     -H "Authorization: Bearer $ADMIN_TOKEN" \
     https://api.example.com/admin/health
   # Expected: 403
   ```

3. Record the removal in the rotation log (section 11) with the operator name
   and reason (departure, device change, VPN re-IP, etc.).

### Rotating the allowlist

Treat allowlist changes like key rotation: two-person review, logged, and
verified from both an allowed and a denied source.

- [ ] Change reviewed by a second operator
- [ ] Updated in the secrets manager (not in source control)
- [ ] Service rolled and healthy
- [ ] Allowed source returns `200`/`401` (not `403`)
- [ ] Denied source returns `403`
- [ ] Change recorded in the rotation log

> **Tip:** When migrating between operator ranges, add the new range first,
> verify access, then remove the old range in a separate change. This avoids
> locking all operators out if a CIDR is mistyped.

---

## 14. Record Keeping
=======

- All key rotation events must be logged with date, operator, witness,
  transaction hash, and reason.
- Logs must be retained for a minimum of 2 years.
- Update the following after every rotation:

| Record | What to update |
|--------|---------------|
| Internal secrets manager | New admin public address and secret key reference |
| CI/CD repository secrets | `TESTNET_ADMIN_KEY`, `TESTNET_ADMIN_ADDRESS` (testnet); equivalent mainnet secrets |
| Monitoring dashboards | Admin address in alert rules and Grafana annotations |
| On-call runbook | Pointer to the new admin contact and HSM location |
| Incident response plan | Updated admin key holder list |

---

## 15. Automated Multi-Environment Secret Rotation (Zero-Downtime)

This section covers **automated rotation of application secrets** — RPC API
keys, webhook signing secrets, and service credentials — as opposed to the
on-chain contract admin key covered in sections 1–13. Rotation is performed by
a secret manager with **dual-active** support so there is never a window where
only an invalid secret exists.

> **Scope:** Secrets stored in AWS Secrets Manager (or HashiCorp Vault) and
> consumed by the backend, webhook workers, and RPC clients. The contract admin
> key remains HSM-backed and is rotated manually per sections 6–7.

### 15.1 Architecture overview

```
┌──────────────────┐   1. rotate (scheduled)   ┌───────────────────────┐
│ EventBridge /    │ ────────────────────────► │ Rotation Lambda / Job │
│ Vault scheduler  │                           │ (creates vN+1)        │
└──────────────────┘                           └──────────┬────────────┘
                                                          │ 2. put_secret_value
                                                          ▼
                                               ┌───────────────────────┐
                                               │ Secret (vN, vN+1 both │
                                               │ AWSCURRENT/AWSPREVIOUS│
                                               │ for 15 min overlap)   │
                                               └──────────┬────────────┘
                                                          │ 3. poll (≤60s)
                                                          ▼
                                               ┌───────────────────────┐
                                               │ Application (no       │
                                               │ restart; hot reload)  │
                                               └───────────────────────┘
```

Key properties:

- **Dual-active:** the old version stays valid (`AWSPREVIOUS`) while the new
  version (`AWSCURRENT`) is rolled out. Both are accepted by verifiers during
  the overlap.
- **No restart:** applications poll the secret manager and swap credentials in
  memory.
- **15-minute overlap:** after the overlap window, the old version is
  deactivated (stages removed / version destroyed per retention policy).

### 15.2 Secret inventory and naming

| Secret | Environments | Rotation period | Consumers |
|--------|--------------|-----------------|-----------|
| `lumenflow/<env>/rpc-api-key` | testnet, mainnet | 30 days | Backend RPC client, indexer |
| `lumenflow/<env>/webhook-signing-secret` | testnet, mainnet | 30 days | Webhook dispatcher, merchant verifiers |
| `lumenflow/<env>/admin-key-ref` | testnet, mainnet | 90 days (manual, see §6) | Deploy tooling |
| `lumenflow/<env>/monitoring-token` | testnet, mainnet | 90 days | Prometheus scrape, alerting |

`<env>` is `testnet` or `mainnet`. Secrets are **never** shared across
environments; see [secrets-and-local-env.md](secrets-and-local-env.md) for the
environment isolation policy.

### 15.3 Provisioning (Terraform)

All secret manager resources are declared in `infra/terraform/`. See
[infra/terraform/README.md](../infra/terraform/README.md) for module inputs and
state layout.

```hcl
# infra/terraform/secrets.tf (excerpt)
resource "aws_secretsmanager_secret" "rpc_api_key" {
  for_each = toset(["testnet", "mainnet"])
  name     = "lumenflow/${each.key}/rpc-api-key"
  kms_key_id = aws_kms_key.secrets.arn

  # Keep old versions for the overlap window + audit
  recovery_window_in_days = 7
}

resource "aws_secretsmanager_secret_rotation" "rpc_api_key" {
  for_each            = aws_secretsmanager_secret.rpc_api_key
  secret_id           = each.value.id
  rotation_lambda_arn = aws_lambda_function.rotate_secret.arn

  rotation_rules {
    automatically_after_days = 30
  }
}
```

Apply per environment:

```bash
cd infra/terraform
terraform workspace select testnet   # or mainnet
terraform apply -var-file=env/testnet.tfvars
```

For HashiCorp Vault, the equivalent is a KV v2 mount plus a rotation job:

```bash
vault secrets enable -path=lumenflow kv-v2
vault kv put lumenflow/testnet/rpc-api-key value=@- <<< "$INITIAL_KEY"
vault write lumenflow/rotate/rpc-api-key \
  rotation_period=720h \
  rotation_lambda="vault-rotation-job"
```

### 15.4 Rotation lambda / job

The rotation job **must** create a new version without deleting the old one.
The AWS Secrets Manager rotation contract uses four steps:

| Step | Action |
|------|--------|
| `createSecret` | Generate a new credential, store it as `AWSPENDING` on the new version. |
| `setSecret` | Push the new credential to the upstream provider (e.g. issue a new RPC key). |
| `testSecret` | Validate the new credential against the provider (a read-only call). |
| `finishSecret` | Move `AWSCURRENT` to the new version; the old version becomes `AWSPREVIOUS` and **remains active**. |

```python
# lambda/rotate_secret.py (excerpt)
def finish_secret(service_client, arn, token):
    metadata = service_client.describe_secret(SecretId=arn)
    current = next(v for v, m in metadata["VersionIdsToStages"].items()
                   if "AWSCURRENT" in m)
    if token == current:
        return  # already rotated by a concurrent invocation
    service_client.update_secret_version_stage(
        SecretId=arn,
        VersionStage="AWSCURRENT",
        MoveToVersionId=token,
        RemoveFromVersionId=current,   # old version keeps AWSPREVIOUS
    )
    # Schedule deactivation of the previous version after the overlap window
    schedule_previous_version_deactivation(arn, previous_version_id=current,
                                           delay_minutes=15)
```

> **Do not** call `delete_secret` or `remove_secret_version` inside the
> rotation job. Deactivation is a separate, delayed step (§15.6).

### 15.5 Application hot-reload (no restart)

Applications must read the **latest** version at runtime and refresh it
periodically. Never cache a secret for the process lifetime.

```python
# app/secrets.py (excerpt)
import os, threading, time
import boto3

CACHE_TTL_SECONDS = 60          # poll at most once per minute
_secret_cache: dict[str, tuple[str, float]] = {}
_lock = threading.Lock()

def get_secret(name: str) -> str:
    now = time.monotonic()
    with _lock:
        cached = _secret_cache.get(name)
        if cached and now - cached[1] < CACHE_TTL_SECONDS:
            return cached[0]

    client = boto3.client("secretsmanager")
    # AWSCURRENT is the latest active version
    resp = client.get_secret_value(SecretId=name, VersionStage="AWSCURRENT")
    value = resp["SecretString"]
    with _lock:
        _secret_cache[name] = (value, now)
    return value
```

Verification code (webhook signature checks, RPC auth) must accept **both**
`AWSCURRENT` and `AWSPREVIOUS` during the overlap window:

```python
def valid_webhook_signatures(secret_name: str) -> list[str]:
    client = boto3.client("secretsmanager")
    versions = client.list_secret_version_ids(SecretId=secret_name)
    out = []
    for vid, meta in versions["Versions"].items():
        stages = meta["VersionStages"]
        if "AWSCURRENT" in stages or "AWSPREVIOUS" in stages:
            out.append(client.get_secret_value(
                SecretId=secret_name, VersionId=vid)["SecretString"])
    return out
```

Operational notes:

- The poll interval (60 s) is well inside the 15-minute overlap, so every
  instance picks up the new secret before the old one is deactivated.
- On cache miss or provider error, fall back to the last known good value and
  emit a `lumenflow/secret_refresh_failed` metric (see
  [monitoring.md](monitoring.md)).
- Do **not** log secret values; log only the version ID and stage.

### 15.6 15-minute dual-active overlap and deactivation

Timeline for a single rotation:

| T+ | Event |
|----|-------|
| 0 min | Rotation job runs; new version created as `AWSPENDING`. |
| ~1 min | `testSecret` passes; `finishSecret` promotes new version to `AWSCURRENT`. Old version becomes `AWSPREVIOUS` and **stays valid**. |
| 1–16 min | **Dual-active window.** Both versions accepted by all consumers. Applications poll and swap within ≤60 s. |
| 16 min | Scheduled deactivation removes `AWSPREVIOUS` stage from the old version (or destroys it per retention policy). |
| 16 min+ | Only the new version is active. |

Deactivation job (EventBridge rule, `rate(1 minute)` scanning for due
deactivations, or a delayed task):

```python
def deactivate_previous_version(arn: str, version_id: str):
    client = boto3.client("secretsmanager")
    client.update_secret_version_stage(
        SecretId=arn,
        VersionStage="AWSPREVIOUS",
        RemoveFromVersionId=version_id,
        MoveToVersionId="",   # no promotion; just drop the stage
    )
```

> **Guardrail:** the deactivation job must refuse to run if fewer than 15
> minutes have elapsed since promotion, and must abort if any consumer still
> reports using the old version (check the `secret_version_in_use` gauge).

### 15.7 Per-environment procedures

#### Testnet

1. Rotation is fully automated (`automatically_after_days = 30`).
2. Overlap window may be shortened to 5 minutes in testnet tfvars, but never
   below the 60 s poll interval × 2.
3. Verify after each rotation:

   ```bash
   aws secretsmanager describe-secret \
     --secret-id lumenflow/testnet/rpc-api-key \
     --query 'VersionIdsToStages'
   # Expect exactly one AWSCURRENT; AWSPREVIOUS absent after overlap
   ```

#### Mainnet

1. Rotation is scheduled but **requires a change ticket**; the EventBridge
   rule is enabled only during the approved window.
2. Overlap window is fixed at **15 minutes** (do not shorten).
3. Two-person integrity applies: one operator triggers, one witnesses the
   `VersionIdsToStages` transition and the application `secret_version_in_use`
   metric.
4. Verify:

   ```bash
   # Confirm dual-active during the window
   aws secretsmanager describe-secret \
     --secret-id lumenflow/mainnet/webhook-signing-secret \
     --query 'VersionIdsToStages'

   # Confirm consumers switched (Grafana / Prometheus)
   # secret_version_in_use{env="mainnet",stage="AWSCURRENT"} == instance count
   # secret_version_in_use{env="mainnet",stage="AWSPREVIOUS"} == 0 after T+16m
   ```
5. Record the rotation in the audit log (same template as §12).

### 15.8 Rollback

If the new secret is faulty, roll back **before** the overlap window closes:

```bash
# 1. Find the previous version ID
PREV=$(aws secretsmanager describe-secret \
  --secret-id lumenflow/mainnet/rpc-api-key \
  --query 'VersionIdsToStages' --output json \
  | jq -r 'to_entries[] | select(.value[]=="AWSPREVIOUS") | .key')

# 2. Promote the previous version back to AWSCURRENT
aws secretsmanager update-secret-version-stage \
  --secret-id lumenflow/mainnet/rpc-api-key \
  --version-stage AWSCURRENT \
  --move-to-version-id "$PREV" \
  --remove-from-version-id "$(aws secretsmanager describe-secret \
      --secret-id lumenflow/mainnet/rpc-api-key \
      --query 'VersionIdsToStages' --output json \
      | jq -r 'to_entries[] | select(.value[]=="AWSCURRENT") | .key')"
```

Applications pick up the rollback within one poll interval (≤60 s) with no
restart. After the overlap window has closed and the old version has been
deactivated, rollback requires re-issuing a fresh credential from the provider
and running a new rotation.

### 15.9 Failure modes

| Failure | Detection | Response |
|---------|-----------|----------|
| Rotation job fails mid-way | CloudWatch alarm on lambda errors | Old version remains `AWSCURRENT`; no impact. Investigate and re-run. |
| New secret invalid at provider | `testSecret` fails | Rotation aborts before promotion; old version stays active. |
| Consumer fails to refresh | `secret_version_in_use{stage="AWSPREVIOUS"} > 0` at T+16m | Deactivation job aborts; page on-call; restart the affected consumer. |
| Deactivation job runs early | Guardrail check | Job refuses; alert fires. |
| Secret leaked | Security alert | Rotate immediately (out-of-band), then follow §7 containment. |

### 15.10 Related documents

- [secrets-and-local-env.md](secrets-and-local-env.md) — secrets management
  policy, local credential handling, and environment isolation.
- [infra/terraform/README.md](../infra/terraform/README.md) — Terraform module
  layout, workspace/state conventions, and how to apply secret resources.
- [monitoring.md](monitoring.md) — `secret_version_in_use` and
  `secret_refresh_failed` metrics and alerts.

---

## Related Documents

| Document | Purpose |
|----------|---------|
| [SECURITY.md](../SECURITY.md) | Responsible disclosure and incident response |
| [docs/auth-model.md](auth-model.md) | Complete auth table for all contract functions |
| [docs/access-control.md](access-control.md) | Storage access control model |
| [docs/deployment-guide.md](deployment-guide.md) | Contract deployment procedures |
| [docs/deployment-runbook.md](deployment-runbook.md) | Step-by-step deployment and verification runbook |
| [docs/secrets-and-local-env.md](secrets-and-local-env.md) | Secrets management and local credentials policy |
| [docs/monitoring.md](monitoring.md) | Horizon SSE, Prometheus, suspicious_activity alert setup |
| [infra/terraform/README.md](../infra/terraform/README.md) | Terraform infrastructure, including secret manager provisioning |
