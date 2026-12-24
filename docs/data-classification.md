# LumenFlow Data Classification and Retention

This document defines how each data element processed by LumenFlow is classified, where it is stored, how long it is retained, and what controls govern access and deletion. It is the authoritative reference for privacy impact assessments, compliance reviews, and operational runbooks.

For the full GDPR policy and data subject rights, see [PRIVACY.md](../PRIVACY.md).  
For artifact and CI retention, see [docs/artifact-retention.md](artifact-retention.md).

---

## Classification Tiers

| Tier | Label | Definition | Examples |
|------|-------|------------|---------|
| 1 | **Personal** | Directly identifies a natural person | Name, email address |
| 2 | **Pseudonymous** | Cannot directly identify a person without additional information, but is linkable | Stellar public key (wallet address) |
| 3 | **Potentially Personal** | May identify a person depending on context (e.g., sole trader using personal details) | Free-text description, memo |
| 4 | **Non-Personal** | No reasonable likelihood of identifying a person | Amounts, timestamps, business categories |
| 5 | **System / Operational** | Internal infrastructure data with no direct business-data PII | Prometheus metrics, cursor files |

---

## On-Chain Contract Storage

Data stored in Soroban contract storage is replicated across all Stellar network validators and is **blockchain-immutable** except where an explicit anonymisation mechanism exists (see [Anonymisable fields](#anonymisable-fields)).

### Merchant Profile (`Merchant` struct)

| Field | Type | Classification | Anonymisable | Notes |
|-------|------|----------------|-------------|-------|
| `address` | `Address` | Tier 2 — Pseudonymous | No | Retained as reference integrity anchor after deletion |
| `name` | `String` | Tier 1/3 — Personal / Potentially Personal | **Yes** | Replaced with `[deleted]` on confirmed deletion request |
| `description` | `String` | Tier 3 — Potentially Personal | **Yes** | Replaced with `[deleted]` on confirmed deletion request |
| `contact_info` | `String` | Tier 1 — Personal | **Yes** | Replaced with `[deleted]` on confirmed deletion request |
| `category` | `MerchantCategory` | Tier 4 — Non-Personal | No | Business category enum |
| `active` | `bool` | Tier 4 — Non-Personal | No | Account status flag |
| `verified` | `bool` | Tier 4 — Non-Personal | No | Admin-assigned verification status |
| `registered_at` | `u64` | Tier 4 — Non-Personal | No | Unix timestamp |
| `total_received` | `i128` | Tier 4 — Non-Personal | No | Cumulative payment volume in stroops |

### Payment Record (`PaymentOrder` struct)

| Field | Type | Classification | Anonymisable | Notes |
|-------|------|----------------|-------------|-------|
| `order_id` | `String` | Tier 4 — Non-Personal | No | Merchant-assigned unique identifier |
| `payer` | `Address` | Tier 2 — Pseudonymous | No | Blockchain-immutable; see [Payer Data](#payer-data-on-chain-vs-off-chain) |
| `merchant_address` | `Address` | Tier 2 — Pseudonymous | No | Blockchain-immutable |
| `token_address` | `Address` | Tier 4 — Non-Personal | No | SAC token contract address |
| `amount` | `i128` | Tier 4 — Non-Personal | No | Amount in stroops |
| `memo` | `Option<String>` | Tier 3 — Potentially Personal | No | User-provided note; avoid storing PII here |
| `tags` | `Option<Vec<String>>` | Tier 4 — Non-Personal | No | Merchant-defined categorisation tags |
| `paid_at` | `u64` | Tier 4 — Non-Personal | No | Unix timestamp |
| `status` | `PaymentStatus` | Tier 4 — Non-Personal | No | `Completed` / `PartiallyRefunded` / `FullyRefunded` |
| `refunded_amount` | `i128` | Tier 4 — Non-Personal | No | Cumulative refunded stroops |

### Refund Record (`RefundRecord` struct)

| Field | Type | Classification | Anonymisable | Notes |
|-------|------|----------------|-------------|-------|
| `refund_id` | `String` | Tier 4 — Non-Personal | No | Unique refund identifier |
| `order_id` | `String` | Tier 4 — Non-Personal | No | Links to the originating payment |
| `amount` | `i128` | Tier 4 — Non-Personal | No | Requested refund amount in stroops |
| `reason` | `Option<String>` | Tier 3 — Potentially Personal | No | User-provided reason; avoid PII |
| `initiated_at` | `u64` | Tier 4 — Non-Personal | No | Unix timestamp |
| `status` | `RefundStatus` | Tier 4 — Non-Personal | No | `Pending` / `Approved` / `Rejected` / `Executed` |

### Multi-Signature Payment (`MultisigPayment` struct)

| Field | Type | Classification | Anonymisable | Notes |
|-------|------|----------------|-------------|-------|
| `payment_id` | `String` | Tier 4 — Non-Personal | No | Unique payment identifier |
| `initiator` | `Address` | Tier 2 — Pseudonymous | No | Initiating address |
| `merchant_address` | `Address` | Tier 2 — Pseudonymous | No | Recipient merchant |
| `signers` | `Vec<Address>` | Tier 2 — Pseudonymous | No | Authorised signer set |
| `amount` | `i128` | Tier 4 — Non-Personal | No | Amount in stroops |
| `required_signatures` | `u32` | Tier 4 — Non-Personal | No | Approval threshold |

### Payment Request (`PaymentRequest` struct)

| Field | Type | Classification | Anonymisable | Notes |
|-------|------|----------------|-------------|-------|
| `request_id` | `String` | Tier 4 — Non-Personal | No | Merchant-assigned identifier |
| `merchant` | `Address` | Tier 2 — Pseudonymous | No | Requesting merchant |
| `token_address` | `Address` | Tier 4 — Non-Personal | No | SAC token |
| `amount` | `i128` | Tier 4 — Non-Personal | No | Requested amount |
| `memo` | `Option<String>` | Tier 3 — Potentially Personal | No | Avoid storing PII in memo |
| `ttl` | `u64` | Tier 4 — Non-Personal | No | Time-to-live in seconds |

### Payer Data (On-Chain vs. Off-Chain)

Payer-related data is split between the Soroban ledger (immutable) and off-chain systems (deletable). The table below is the authoritative summary; the full GDPR erasure procedure is in [PRIVACY.md § 5](../PRIVACY.md#5-right-to-erasure-right-to-be-forgotten).

#### On-Chain Payer Data — **Not Deletable**

| Data element | Location | Classification | Deletable | Notes |
|--------------|----------|----------------|-----------|-------|
| Payer address (`PaymentOrder.payer`) | Contract storage | Tier 2 — Pseudonymous | **No** | Blockchain-immutable; retained for financial record-keeping (GDPR Art. 6(1)(c)) |
| Payer nonce (`Nonce` storage key) | Contract storage | Tier 2 — Pseudonymous | **No** | Required for replay protection; integrity-critical |
| Payer index entries (`PayerIndex` / payer→order mappings) | Contract storage | Tier 2 — Pseudonymous | **No** | Reference-integrity anchor; cannot be removed from the ledger |
| Payer address in event logs (`payment_processed`, etc.) | Horizon archive | Tier 2 — Pseudonymous | **No** | Permanently immutable on-chain event history |

> **Important:** On-chain payer data cannot be erased from the Soroban ledger. Erasure requests therefore apply only to off-chain copies. This limitation is disclosed to data subjects in [PRIVACY.md](../PRIVACY.md).

#### Off-Chain Payer Data — **Deletable Within 30 Days**

| Data element | Location | Classification | Deletable | Mechanism |
|--------------|----------|----------------|-----------|-----------|
| Off-chain nonce stores / caches | Backend services | Tier 2 — Pseudonymous | **Yes** | `dataDeletion.ts` erasure workflow |
| Payer index caches | Backend services | Tier 2 — Pseudonymous | **Yes** | `dataDeletion.ts` erasure workflow |
| Receipts (off-chain copies) | Backend / storage | Tier 2 + Tier 3 | **Yes** | `dataDeletion.ts` erasure workflow |
| Application logs containing payer identifiers | Log aggregation | Tier 2 — Pseudonymous | **Yes** | `dataDeletion.ts` erasure workflow (log purge) |

**Deletion guarantees:**

- A valid right-to-erasure request triggers off-chain payer data deletion via `sdk/src/security/dataDeletion.ts`.
- Deletion is completed **within 30 days** of a validated request.
- Every deletion is confirmed by an **audit log entry** recording the request ID, the data categories deleted, and the completion timestamp. No deletion is considered complete without its audit log entry.
- On-chain payer data (address, nonce, payer index entries) is explicitly excluded and documented as non-deletable.

For the implementation, see `sdk/src/security/dataDeletion.ts`. For the data subject request procedure, see [PRIVACY.md § 5](../PRIVACY.md#5-right-to-erasure-right-to-be-forgotten).

---

## On-Chain Event Logs (Horizon Archive)

Events emitted by LumenFlow are recorded on the Stellar blockchain and indexed by Horizon nodes. They are **permanently immutable** — neither LumenFlow's deletion procedure nor any admin function can remove them.

| Event | Data included | Classification |
|-------|--------------|----------------|
| `lumenflow/admin_set` | Admin `Address` | Tier 2 — Pseudonymous |
| `lumenflow/merchant_registered` | Merchant `Address` | Tier 2 — Pseudonymous |
| `lumenflow/merchant_updated` | Merchant `Address` | Tier 2 — Pseudonymous |
| `lumenflow/merchant_deactivated` | Merchant `Address` | Tier 2 — Pseudonymous |
| `lumenflow/payment_processed` | `order_id`, payer `Address`, `amount`; merchant `Address` in `topic[2]` | Tier 2 + Tier 4 |
| `lumenflow/refund_initiated` | `refund_id`, `order_id`; merchant `Address` in `topic[2]` | Tier 2 + Tier 4 |
| `lumenflow/refund_approved` | `refund_id`, `order_id`; merchant `Address` in `topic[2]` | Tier 2 + Tier 4 |
| `lumenflow/refund_rejected` | `refund_id`, `order_id`; merchant `Address` in `topic[2]` | Tier 2 + Tier 4 |
| `lumenflow/refund_executed` | `refund_id`, `order_id`; merchant `Address` in `topic[2]` | Tier 2 + Tier 4 |
| `lumenflow/payment_archived` | `order_id` | Tier 4 — Non-Personal |
| `lumenflow/multisig_initiated` | `payment_id` | Tier 4 — Non-Personal |
| `lumenflow/multisig_executed` | `payment_id` | Tier 4 — Non-Personal |
| `lumenflow/payment_request_paid` | `request_id` | Tier 4 — Non-Personal |
| `lumenflow/suspicious_activity` | `reason`, actor `Address`, `value` | Tier 2 + Tier 4 |
| `lumenflow/merchant_deletion_requested` | Merchant `Address` | Tier 2 — Pseudonymous |
| `lumenflow/merchant_data_deleted` | Merchant `Address` | Tier 2 — Pseudonymous |
| `lumenflow/contract_paused` | `()` or `(reason, lock_until)` | Tier 4 / Tier 3 |
| `lumenflow/contract_unpaused` | `()` or `"multisig_override"` | Tier 4 — Non-Personal |

> **Note:** Event topics (`topic[2]` merchant addresses) appear in Horizon's SSE stream verbatim. Applications that store Horizon event data off-chain must treat these records as Tier-2 pseudonymous data.

---

## Retention Schedule

### Contract Storage Retention

| Data type | Default retention | Configuration | Deletion mechanism |
|-----------|-----------------|---------------|--------------------|
| Merchant profile (non-PII fields) | Indefinite | Not configurable | Admin: `deactivate_merchant` (soft); no hard delete |
| Merchant profile (PII fields: `name`, `description`, `contact_info`) | Until deletion confirmed | N/A | `request_merchant_data_deletion` + `confirm_merchant_data_deletion` |
| Payment records | 90 days (cleanup period) | `set_payment_cleanup_period` (admin) | `cleanup_expired_payments` (admin); `archive_payment_record` (admin, single record) |
| Refund records | Tied to payment record lifetime | Same as payment records | Removed with associated payment |
| Multi-signature payments | 30 days (expiry duration) | `set_multisig_expiry_duration` (admin) | Automatically expired; not queryable after expiry |
| Payment requests | TTL set by merchant at creation | Per-request `ttl` field | Automatically expired after TTL |
| Merchant nonce | Indefinite | Not configurable | Not deletable; integrity requirement |
| Payer nonce | Indefinite | Not configurable | Not deletable; replay-protection integrity requirement |
| Payer index entries | Indefinite | Not configurable | Not deletable; reference-integrity anchor |
| Global stats | Indefinite | Not configurable | Not deletable; aggregate counters |

### Off-Chain / Infrastructure Retention

| Artifact / data | Location | Retention | Owner |
|-----------------|----------|-----------|-------|
| CI WASM build artifacts | GitHub Actions | 30 days | DevOps Team |
| Prometheus metrics (scraped) | Prometheus TSDB | Configurable (default: 15 days) | DevOps Team |
| Grafana dashboard snapshots | Grafana instance | Configurable | DevOps Team |
| Exporter cursor file | Monitoring host | Persistent (until manual deletion) | DevOps Team |
| Replay script SQLite output | Local / ephemeral | Manual cleanup after use | Operator |
| Horizon event stream (historical) | Stellar archive nodes | Subject to Stellar Foundation policy | Stellar Foundation |
| GitHub Actions logs | GitHub | 90 days (GitHub default) | GitHub |
| Testnet deployment secrets | GitHub Secrets | Until manually rotated or deleted | Smart Contract Team |
| Off-chain nonce stores / caches | Backend services | Deleted within 30 days of valid erasure request | Backend Team |
| Payer index caches | Backend services | Deleted within 30 days of valid erasure request | Backend Team |
| Off-chain receipts | Backend / storage | Deleted within 30 days of valid erasure request | Backend Team |
| Application logs with payer identifiers | Log aggregation | Deleted within 30 days of valid erasure request | Backend Team |

---

## Anonymisable Fields

The following fields can be anonymised via the contract's data-deletion workflow. After anonymisation, the value is replaced with the UTF-8 string `[deleted]`.

| Record type | Field | Anonymisation trigger |
|-------------|-------|----------------------|
| `Merchant` | `name` | Admin confirms `confirm_merchant_data_deletion` |
| `Merchant` | `description` | Admin confirms `confirm_merchant_data_deletion` |
| `Merchant` | `contact_info` | Admin confirms `confirm_merchant_data_deletion` |

Fields **not** anonymised by this process (immutable or integrity-critical):

- `Merchant.address` — retained as a pseudonymous reference anchor
- All `PaymentOrder` fields — retained for financial record-keeping under GDPR Art. 6(1)(c)
- All on-chain event log entries — blockchain-immutable

For the full deletion procedure, see [PRIVACY.md § 5](../PRIVACY.md#5-right-to-erasure-right-to-be-forgotten) and [docs/merchant-onboarding.md — Data Deletion](merchant-onboarding.md#data-deletion).

---

## Production Log Redaction

All production log output is filtered through the redaction layer before it is written to any sink (stdout, log aggregation, monitoring exporter). A leaked private key, webhook secret, or signature in a log line is treated as a critical security incident.

### Canonical sensitive field set

The following field names are redacted wherever they appear in a log record (matching is case-insensitive and ignores `_` / `-` separators):

| Field | Aliases / variants |
|-------|--------------------|
| `privateKey` | `private_key`, `secretKey`, `secret_key`, `signingKey`, `signing_key` |
| `secret` | `webhookSecret`, `webhook_secret`, `clientSecret`, `client_secret`, `apiSecret`, `api_secret` |
| `signature` | `sig`, `x-signature`, `x_signature`, `hmac` |
| `authorization` | `auth`, `authHeader`, `auth_header`, `x-api-key`, `x_api_key`, `apiKey`, `api_key` |
| `password` | `passwd`, `pwd`, `passphrase` |

### Redaction placeholder

Every redacted value is replaced with the literal string `[REDACTED]`. The placeholder is never truncated, hashed, or partially masked — the original value must not be recoverable from the log line.

### Recursive sanitization behaviour

Redaction is applied recursively to the entire log record before serialization:

- **Nested objects** — every key at any depth is checked against the sensitive field set; matching values are replaced with `[REDACTED]`.
- **Arrays** — each element is sanitized recursively, so secrets inside arrays of objects (e.g. `headers: [{ name, value }]`) are redacted.
- **Headers** — HTTP header maps are sanitized key-by-key; `authorization`, `x-api-key`, and `x-signature` are always redacted regardless of casing.
- **Strings** — free-form log messages are scanned for inline `key=value` / `key: value` patterns and JSON fragments; the value portion of any sensitive key is replaced with `[REDACTED]` while the surrounding message is preserved.
- **Cycles and depth** — recursive traversal is depth-limited and cycle-safe so sanitization can never throw or hang on malformed input.

### Shared rules across components

The SDK and the monitoring exporter implement the same rule set and must be kept in sync:

- `sdk/src/security/logRedaction.ts` — canonical field set, placeholder, and recursive sanitizer used by the webhook relay, event poller, and all SDK logging.
- `monitoring/exporter/redact.py` — Python equivalent applied to exporter log lines and metric labels before emission.

Any change to the sensitive field set or placeholder must be made in both implementations and covered by the integration test that injects a secret-bearing log line and asserts it is redacted in the output.

---

## Access Control by Data Tier
=======

| Tier | Read access | Write / update access | Delete / anonymise access |
|------|-------------|----------------------|--------------------------|
| Tier 1 — Personal (`name`, `description`, `contact_info`) | Merchant (own record), Admin | Merchant (own record via `update_merchant`) | Admin (`confirm_merchant_data_deletion`) |
| Tier 2 — Pseudonymous (wallet addresses) | Any caller (public blockchain) | N/A (immutable after set) | Not deletable on-chain; off-chain copies deleted via `dataDeletion.ts` within 30 days |
| Tier 3 — Potentially Personal (`memo`, `reason`) | Merchant + Payer (via `get_payment_by_id`), Admin | Set at creation only | Not deletable; avoid placing PII here |
| Tier 4 — Non-Personal (amounts, timestamps, stats) | Public | Contract functions per permission model | Admin (`cleanup_expired_payments`, `archive_payment_record`) |

For the complete permission matrix, see [docs/access-control.md](access-control.md).

---

## Guidance for Integrators

- **Do not store PII in `memo` or `reason` fields.** These fields are non-anonymisable. Use opaque reference IDs (e.g., invoice numbers) instead of names or email addresses.
- **Treat all wallet addresses as pseudonymous (Tier 2)**, not anonymous. With additional data (KYC records, IP logs), addresses can potentially be linked to natural persons.
- **Off-chain systems that index Horizon events** must apply their own retention and deletion policies to comply with GDPR and equivalent regulations. LumenFlow's on-contract deletion procedure does not extend to off-chain copies. Off-chain payer data (nonce stores, payer index caches, receipts, logs) must be deleted within 30 days of a valid erasure request via `sdk/src/security/dataDeletion.ts`, with each deletion confirmed by an audit log entry.
- **Replay script output** (`replay-db-*.sqlite`, `replay-output-*.csv`) contains pseudonymous identifiers. Delete these files after use or store them in a secure, access-controlled location.
- **Test data:** Never use real personal data in test environments. Use generated/synthetic merchant profiles when testing against local or testnet deployments.

---

## Tagged Source Files (PII)

Source files that read, write, transmit, or otherwise handle personal or pseudonymous data must carry the following comment near the top of the file:

```ts
// DATA: PII - see docs/data-classification.md
```

The tag signals to developers and reviewers that the file requires extra scrutiny for data protection compliance (minimisation, retention, redaction, and erasure). Any file carrying the tag must also have a reviewer entry in `CODEOWNERS`; the CI lint step fails the build if a tagged file is not covered by a `CODEOWNERS` rule.

The following source files are currently tagged:

| File | Data handled |
|------|--------------|
| `sdk/src/security/dataDeletion.ts` | Off-chain payer data erasure workflow (Tier 2 / Tier 3) |
| `sdk/src/security/dataEncryption.ts` | Encryption of stored personal data (Tier 1 / Tier 2) |
| `sdk/src/security/fieldMinimization.ts` | Minimisation of personal data fields (Tier 1 / Tier 3) |
| `sdk/src/security/logRedaction.ts` | Redaction of payer identifiers in logs (Tier 2) |
| `frontend/payment-history.js` | Payer and merchant addresses, memos (Tier 2 / Tier 3) |
| `frontend/receipt.js` | Receipt rendering with payer/merchant identifiers (Tier 2 / Tier 3) |
| `webhook/webhook-server.js` | Webhook payloads containing payer and merchant data (Tier 2 / Tier 3) |

When adding a new file that handles PII, add the tag comment, ensure a matching `CODEOWNERS` entry exists, and add the file to the table above.

---

## Further Reading

- [PRIVACY.md](../PRIVACY.md) — full GDPR policy and data subject rights
- [docs/artifact-retention.md](artifact-retention.md) — CI and build artifact retention
- [docs/access-control.md](access-control.md) — contract permission matrix
- [docs/storage-schema.md](storage-schema.md) — storage key design and TTL configuration
- [docs/merchant-onboarding.md](merchant-onboarding.md) — data deletion step-by-step guide
- [docs/receipt-privacy-audit.md](receipt-privacy-audit.md) — receipt privacy audit
- `sdk/src/security/dataDeletion.ts` — off-chain payer data deletion implementation
