# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

> **Note:** This file is generated automatically by
> [semantic-release](https://github.com/semantic-release/semantic-release) on each
> release (see `.releaserc.json` and `changelog.config.js`). Do not edit released
> sections by hand — entries are derived from conventional commit messages.
> Changelog categories map to conventional commit types: `feat` → Added,
> `fix` → Fixed, `perf` → Performance, `security` → Security.

## [Unreleased]

### Added
- **[#1684]** Automated `CHANGELOG.md` generation via semantic-release. Releases now
  derive changelog entries from conventional commit messages, with categories mapped
  to `feat` (Added), `fix` (Fixed), `perf` (Performance), and `security` (Security).
  Conventional commit format requirements are documented in `CONTRIBUTING.md`, and PR
  titles are linted with `commitlint` in CI.
- `Custom(String)` variant to `MerchantCategory` enum (max 32 chars, non-empty). Validated on merchant registration. Resolves #114.
- Per-merchant nonce tracking in `process_payment_with_signature` to prevent signature replay attacks. The `nonce` parameter (equal to `get_merchant_nonce() + 1`) is included in the signature payload; the merchant nonce counter is incremented on every successful payment. Adds `get_merchant_nonce(merchant_address)` public read function. Resolves #563.
- Per-merchant rolling-window rate limiting on `process_payment_with_signature` and `batch_payment`. Default cap: 100 payments per 300-ledger window (~25 min). Configurable via `set_rate_limit(admin, limit)`. Returns `RateLimitExceeded` (error 90) when exceeded. Resolves #565.
- Time-locked payment escrow: `create_escrow`, `release_escrow`, `cancel_escrow_before_lock`, and `get_escrow` functions. Funds are held inside the contract until `unlock_at`; the merchant may release after that time; the payer may cancel before it. Emits `escrow_created`, `escrow_released`, `escrow_cancelled` events. Documented in `docs/escrow-guide.md`. Resolves #564.
- Comprehensive benchmark coverage for all public hot-path functions: `process_payment_with_signature`, `get_merchant_payment_history`, `cleanup_expired_payments`, `batch_payment` (10 items), `create_escrow`, and `release_escrow`. Storage operation counts and dominant costs documented per benchmark. CI regression gate: >10% wall-clock increase blocks PR merge. Updated `docs/benchmarking.md` with version stamp (1.0.0, 2026-07-26) and full table of expected storage costs. Resolves #562.
- Merchant onboarding funnel instrumentation: `frontend/onboarding-analytics.js` (schema-validated, PII-stripping, no-op-by-default event emitter) wired into `frontend/onboarding.html`, with the funnel model, event catalogue and completion-metric definitions in `docs/merchant-onboarding-metrics.md`. Unit tests in `frontend/tests/onboarding-analytics.test.js`. Resolves #904.
- Security regression catalogue (`docs/security/regression-catalog.md`) mapping every previously fixed vulnerability to its guard test, plus `scripts/security-regression-check.sh` — a cheap CI gate that fails when a regression test is removed or renamed. Resolves #903.
- Pre-mainnet audit engagement plan (`docs/audit/audit-engagement-plan.md`): scope, firm-selection criteria, auditor handoff package, timeline, remediation SLAs, re-audit triggers, and a machine-checked mainnet deployment gate (`scripts/audit-readiness-check.sh`). Resolves #902.
- Vulnerability disclosure & incident response workflow (`docs/security/vulnerability-disclosure-and-incident-response.md`), operator runbook (`docs/runbooks/incident-response-runbook.md`), RFC 9116 `.well-known/security.txt`, and `scripts/security-disclosure-check.sh` validating the disclosure surface. Resolves #901.
- **[#1350]** Signature expiry window for `process_payment_with_signature`. A `timestamp` field (Unix seconds, u64 big-endian) must now be included in the signature payload, appended after the `amount` field. The contract rejects signatures whose timestamp is older than the configured window (default 5 minutes / 300 seconds) with `ContractError::SignatureExpired` (error 27). The window is admin-configurable via the new `set_signature_expiry_window(admin, window_secs)` entrypoint. Payload format documented in `docs/signature-format.md`.
- **[#1351]** Print stylesheet for payment receipt pages. `@media print` rules added to `frontend/styles.css` hide navigation, wallet status widget, and action buttons, and format receipt content cleanly for A4/Letter paper. The LumenFlow logo renders at an appropriate print size.
- **[#1352]** Cosign keyless signing for release artifacts. Every WASM and CLI binary published via `.github/workflows/release.yml` is now signed using Sigstore Cosign keyless signing with the GitHub OIDC token. The `.sig` and `.cert` bundles are published alongside each artifact. Verification instructions added to `docs/wasm-verification.md`.
- **[#1354]** Fuzz target `fuzz_batch_payment_deserialize` in `contracts/lumenflow/fuzz/fuzz_targets/`. Feeds arbitrary byte sequences as the `payments` JSON parameter to the batch payment deserializer and verifies no panics occur on any input. Documented in `docs/testing-guide.md`.

### Changed
- **[#1350] Breaking:** `process_payment_with_signature` signature payload extended with a new `timestamp` field (u64 big-endian, 8 bytes) appended after `amount`. The entrypoint now accepts a `timestamp: u64` parameter. **Existing signatures are incompatible** — callers must regenerate signatures with the timestamp field included. See `docs/signature-format.md` for the updated payload layout and SDK examples.
- `process_payment_with_signature` signature payload extended: nonce (8-byte big-endian u64) now included between `contract_address` and `order_id`. **Breaking change for existing signature payloads** — callers must regenerate signatures to include the nonce field. See `docs/signature-format.md` for updated payload layout and SDK examples.

- `Custom(String)` variant to `MerchantCategory` enum (max 32 chars, non-empty). Validated on merchant registration. Resolves #114.

## [1.0.0] - 2026-05-17

### Added

- Initial release of the LumenFlow payment processing smart contract.
- Merchant registration, deactivation, and profile management.
- Payment processing with ed25519 signature verification.
- Refund lifecycle: initiate → approve/reject → execute.
- Multi-signature payment support with configurable threshold.
- Paginated payment history queries for merchants and payers.
- Filtering by date range, amount range, token, and status.
- Sorting by date or amount (ascending/descending).
- Global payment statistics (admin only).
- Payment record archiving and automated cleanup.
- Comprehensive test suite using `soroban-sdk` testutils.
- CI/CD workflows for lint, test, WASM build, and release.
- Deploy and test helper scripts.

[Unreleased]: https://github.com/Gloriachinedu/lumenflow-contracts/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/Gloriachinedu/lumenflow-contracts/releases/tag/v1.0.0
