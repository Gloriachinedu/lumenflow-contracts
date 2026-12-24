# LumenFlow

**Scalable, secure, and decentralized smart contracts for Soroban on Stellar.**

[![CI](https://github.com/Gloriachinedu/lumenflow-contracts/actions/workflows/ci.yml/badge.svg)](https://github.com/Gloriachinedu/lumenflow-contracts/actions/workflows/ci.yml)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/Gloriachinedu/lumenflow-contracts/badge)](https://securityscorecards.dev/viewer/?uri=github.com/Gloriachinedu/lumenflow-contracts)
[![Coverage](https://codecov.io/gh/Gloriachinedu/lumenflow-contracts/branch/main/graph/badge.svg)](https://codecov.io/gh/Gloriachinedu/lumenflow-contracts)
[![WASM Size](https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fraw.githubusercontent.com%2FGloriachinedu%2Flumenflow-contracts%2Fmain%2Fwasm-size-history.json&query=%24.entries%5B-1%3A%5D%5B0%5D.size_kb&suffix=%20KB&label=WASM%20size&color=blue)](wasm-size-history.json)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Stellar](https://img.shields.io/badge/Stellar-Soroban-blueviolet)](https://soroban.stellar.org)
[![Audited by](https://img.shields.io/badge/Audited%20By-TBD-lightgrey)](docs/audit/audit-report.md)
[![Discord](https://img.shields.io/discord/123456789012345678?color=7289da&label=Discord&logo=discord&logoColor=ffffff)](https://discord.gg/lumenflow)
[![Run in Postman](https://run.pstmn.io/button.svg)](https://www.postman.com/lumenflow/workspace/lumenflow-public/collection/lumenflow-api)

[English](README.md) | [Español](README.es.md) | [Português](README.pt.md)

---

## Quick Start

Spin up a local Stellar node, deploy the contract, and seed it with test data in one command:

```bash
# Set the deployer key and seed keys, then start everything
export SOURCE_ACCOUNT=<your-local-secret-key>
export ADMIN_KEY=<admin-secret>   ADMIN_ADDRESS=<admin-address>
export MERCHANT1_KEY=<m1-secret>  MERCHANT1_ADDRESS=<m1-address>
export MERCHANT2_KEY=<m2-secret>  MERCHANT2_ADDRESS=<m2-address>
export MERCHANT3_KEY=<m3-secret>  MERCHANT3_ADDRESS=<m3-address>
export PAYER_KEY=<payer-secret>   PAYER_ADDRESS=<payer-address>
export TOKEN_ADDRESS=<sac-token-address>

docker compose up
```

The `setup` service waits for the Stellar node to pass its health check, then
builds and deploys the contract, writes the `CONTRACT_ID` to a shared volume at
`/shared/contract-id.txt`, and seeds 3 merchants, 5 payments, and 2 refunds.

Generate local keys with:

```bash
stellar keys generate --network local alice
stellar keys address alice
```

Fund them via the local Friendbot:

```bash
curl "http://localhost:8000/friendbot?addr=<address>"
```

Tear everything down (including the shared volume) with:

```bash
docker compose down -v
```

---

## Install

### SDK (JavaScript / TypeScript)

```bash
npm install @lumenflow/sdk
```

```ts
import { LumenFlowClient } from '@lumenflow/sdk';
```

See the [SDK quickstart guide](sdk/README.md#quick-start) for full usage.

### Upcoming: Python SDK

A Python SDK is on the roadmap. The proposed API surface is:

- `LumenFlowClient` — client entry point (network, contract ID, signer configuration)
- `process_payment` — submit a signed payment
- `get_payment` — fetch a single payment by order ID
- `list_payments` — paginated payment history queries

The API shape is still open for discussion — see the stub reference at
[`docs/api-reference/python-sdk.md`](docs/api-reference/python-sdk.md) and share
feedback in the [Python SDK GitHub Discussion](https://github.com/Gloriachinedu/lumenflow-contracts/discussions).

### CLI (Rust / crates.io)

```bash
cargo install lumenflow-cli
```

Verify the installation:

```bash
lumenflow-cli --version
```

### Pre-built CLI binaries

Pre-built CLI binaries are published with every [GitHub Release](https://github.com/Gloriachinedu/lumenflow-contracts/releases).

**Linux (x86_64)**
```bash
curl -fsSL https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-x86_64-unknown-linux-gnu.tar.gz \
  | tar -xz -C /usr/local/bin lumenflow-cli
```

**Linux (arm64)**
```bash
curl -fsSL https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-aarch64-unknown-linux-gnu.tar.gz \
  | tar -xz -C /usr/local/bin lumenflow-cli
```

**macOS (x86_64)**
```bash
curl -fsSL https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-x86_64-apple-darwin.tar.gz \
  | tar -xz -C /usr/local/bin lumenflow-cli
```

**macOS (Apple Silicon / arm64)**
```bash
curl -fsSL https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-aarch64-apple-darwin.tar.gz \
  | tar -xz -C /usr/local/bin lumenflow-cli
```

**Windows (x86_64, PowerShell)**
```powershell
Invoke-WebRequest -Uri "https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-x86_64-pc-windows-msvc.zip" -OutFile lumenflow-cli.zip
Expand-Archive lumenflow-cli.zip -DestinationPath $env:USERPROFILE\bin
```

> **No linker toolchain required.** The Windows archive ships a pre-built
> `lumenflow-cli.exe` compiled for the `x86_64-pc-windows-msvc` target, so you
> no longer need Visual Studio Build Tools, the MSVC linker, or a full Rust
> toolchain to install the CLI on Windows. Just download, extract, and run.

**Verify the Windows download (PowerShell)**
```powershell
# Download the published checksum alongside the archive
Invoke-WebRequest -Uri "https://github.com/Gloriachinedu/lumenflow-contracts/releases/latest/download/lumenflow-cli-v<VERSION>-x86_64-pc-windows-msvc.zip.sha256" -OutFile lumenflow-cli.zip.sha256

# Compare the archive hash against the published value
$expected = (Get-Content lumenflow-cli.zip.sha256 -Raw).Split()[0].ToLower()
$actual   = (Get-FileHash lumenflow-cli.zip -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected) { "✅ Checksum OK" } else { throw "❌ Checksum mismatch" }
```

Replace `<VERSION>` with the desired release tag (e.g. `1.0.0`). Checksums for each archive are published as `.sha256` files alongside the binaries on the release page and are also listed in [`docs/release-hashes.md`](docs/release-hashes.md).

**Install from source**
```bash
cargo install --path cli/lumenflow-cli
```

---

## Overview

LumenFlow is a production-grade payment processing smart contract for the [Stellar Soroban](https://soroban.stellar.org) network. It provides:

- **Merchant management** — registration, profiles, deactivation
- **Payment processing** — ed25519 signature-verified token transfers
- **Refund lifecycle** — initiate → approve/reject → execute
- **Multi-signature payments** — configurable threshold approvals
- **Payment history queries** — paginated, filtered, and sorted
- **Admin controls** — global stats, archiving, automated cleanup

## Security & Docs

- **Full contract API reference** (all functions, parameters, return types, errors): [`docs/api-reference.md`](docs/api-reference.md)
- **Interactive API explorer** for the public contract entrypoints: [`docs/openapi.yaml`](docs/openapi.yaml)
- Architecture overview available in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- Audit plan and scope published in `docs/audit/audit-report.md`
- Refund lifecycle state diagram available in `docs/refund-lifecycle.md`
- Testing guidance available in `docs/testing-guide.md`
- Multisig payment flow guide available in `docs/multisig-guide.md`
- Contributor onboarding video script available in [docs/onboarding-video-script.md](docs/onboarding-video-script.md)
- **SDK integration walkthrough video** (Node.js): [watch on YouTube](https://www.youtube.com/watch?v=lumenflow-sdk-integration) · [read the transcript](docs/sdk-integration-transcript.md)
- **Postman collection** for the public API: [Run in Postman](https://www.postman.com/lumenflow/workspace/lumenflow-public/collection/lumenflow-api) · source file [`docs/lumenflow.postman_collection.json`](docs/lumenflow.postman_collection.json)
- Secrets and secure local environment setup in [`docs/secrets-and-local-env.md`](docs/secrets-and-local-env.md)
- Payment link generator guide in [`docs/payment-link-guide.md`](docs/payment-link-guide.md)
- **SDK quickstart guide** (install → init → register merchant → submit payment → check history): [`sdk/README.md#quick-start`](sdk/README.md#quick-start)

## Refund lifecycle overview

```mermaid
stateDiagram-v2
    [*] --> Pending
    Pending --> Approved : merchant approves
    Pending --> Rejected : merchant rejects
    Approved --> Completed : merchant executes refund
    Rejected --> [*]
```

## Notes

This contract uses saturating accumulation for global payment and refund volumes to prevent runtime panics in release mode.

For interactive contract testing, load the OpenAPI file in Swagger UI or any compatible viewer. Soroban contract calls are authenticated through signed transactions rather than a bearer token, so each request should include the required signer and authorization context.

---

## Prerequisites

| Tool | Install |
|------|---------|
| Rust (stable, ≥ 1.81.0) | https://rustup.rs |
| Stellar CLI | https://developers.stellar.org/docs/tools/stellar-cli |
| Docker Desktop (local network) | https://www.docker.com/products/docker-desktop |

**Minimum Supported Rust Version (MSRV): 1.81.0.**
The workspace declares `rust-version = "1.81.0"` in `Cargo.toml`, which is the
single source of truth for the MSRV. CI enforces it via the nightly
`toolchain-matrix.yml` workflow (`.github/workflows/toolchain-matrix.yml`),
which builds and tests the workspace against three toolchain legs — **stable**,
**beta**, and **MSRV** (the `rust-version` value read from `Cargo.toml`, currently
1.81.0). The MSRV leg fails the build if any workspace member requires a newer
compiler, preventing accidental adoption of newer language features.

Any Rust stable release ≥ 1.81.0 is supported; earlier versions are not.

Verify:

```bash
rustc --version
cargo --version
stellar --version
docker --version
```

Add the WASM target:

```bash
rustup target add wasm32-unknown-unknown
```

---

## Project Structure

```
lumenflow-contracts/
├── contracts/
│   ├── lumenflow/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs        # Contract entry points
│   │       ├── types.rs      # Data structures
│   │       ├── storage.rs    # Persistent storage helpers
│   │       ├── error.rs      # Typed error codes
│   │       ├── helper.rs     # Auth & validation utilities
│   │       └── test.rs       # Unit tests
│   └── router/               # Payment router contract
├── scripts/
│   ├── deploy.sh             # Build + deploy helper
│   └── test.sh               # Lint + test runner
├── cli/
│   └── lumenflow-cli/        # CLI tool and config loader
├── .github/
│   ├── workflows/
│   │   ├── ci.yml            # Lint, test, WASM build
│   │   └── release.yml       # Tag-triggered release
│   ├── ISSUE_TEMPLATE/
│   └── PULL_REQUEST_TEMPLATE.md
├── Cargo.toml                # Workspace manifest
├── rust-toolchain.toml
├── CHANGELOG.md
├── CONTRIBUTING.md
├── LICENSE
└── SECURITY.md
```

## CLI Usage

The `lumenflow` CLI provides quick access to common contract workflows such as payments, refunds, history queries, and admin statistics.

### Configuration

The CLI loads configuration from a `.lumenflow.toml` file by default, and environment variables override values from the file. The CLI also loads a `.env` file if present.

Example `.lumenflow.toml`:

```toml
network = "testnet"
contract_id = "GC..."
source_account = "S..."
```

Supported environment variables:

- `LUMENFLOW_NETWORK` — Stellar network (`local`, `testnet`, `mainnet`)
- `LUMENFLOW_CONTRACT_ID` — deployed contract ID
- `LUMENFLOW_SOURCE` — source account secret key used for CLI commands

You can also pass a custom config file path with `--config`.

### Pay

```bash
lumenflow pay --merchant G... --amount 1000 --order_id ORDER_001
```

### Refund

```bash
lumenflow refund init --order_id ORDER_001 --amount 500
```

### History

```bash
lumenflow history --merchant G...
```

### Stats

```bash
lumenflow stats
```

## Merchant Onboarding

New merchants can register through the following flow:

1. **Connect Wallet**: Ensure your Stellar wallet is connected.
2. **Check Registration**: Call `is_registered(address)` to check if you already have a profile.
3. **Register**: Call `register_merchant` with your business details and category.
4. **Verification**: Upon success, you will be redirected to the dashboard where you can start accepting payments.

Existing profiles can be retrieved using `get_merchant(address)`.

---

## Build

```bash
# From the workspace root
cargo build --target wasm32-unknown-unknown --release --package lumenflow
```

The compiled WASM is at:

```
target/wasm32-unknown-unknown/release/lumenflow.wasm
```

**Current binary size:** ~55 KB (well within Soroban's 128 KB contract size limit).

CI enforces a 100 KB threshold — the build fails if the WASM exceeds this size. To check locally:

```bash
wc -c target/wasm32-unknown-unknown/release/lumenflow.wasm
```

---

## Testing

```bash
# Run all tests
cargo test --all-features

# Run a specific test
cargo test test_successful_refund_flow

# Full lint + test pipeline
./scripts/test.sh

# Generate coverage report locally (requires cargo-llvm-cov)
COVERAGE=1 ./scripts/test.sh
# → writes lcov.info to the workspace root
```

Coverage thresholds are enforced in CI via Codecov: **80% minimum line coverage for contract code** and **85% minimum line coverage for SDK code**. PRs that drop coverage below these thresholds fail the coverage check. Install `cargo-llvm-cov` once with:

```bash
cargo install cargo-llvm-cov --locked
```

## Benchmarking

Performance benchmarks for contract hot paths are available in [`contracts/lumenflow/benches/benchmark.rs`](contracts/lumenflow/benches/benchmark.rs) and documented in [`docs/benchmarking.md`](docs/benchmarking.md).

```bash
cargo bench --manifest-path contracts/lumenflow/Cargo.toml
```

The benchmark harness reports relative runtime for:

- `process_payment_with_signature`
- merchant payment history queries
- `cleanup_expired_payments`

Benchmark results help identify optimization targets and compare the cost of hot-path operations.

## Code Coverage

Install `cargo-llvm-cov` once:

```bash
cargo install cargo-llvm-cov
rustup component add llvm-tools-preview
```

Generate a local HTML report:

```bash
COVERAGE=1 ./scripts/test.sh
# Report: coverage/index.html
# lcov data: lcov.info
```

CI enforces minimum line coverage thresholds through Codecov — **80% for contract code** and **85% for SDK code** — and uploads both the HTML report and `lcov.info` as build artifacts. The Codecov status checks (`patch` and `project`) fail any PR that falls below these thresholds, and uncovered lines are annotated directly in the PR diff view.

Test coverage includes:

- Merchant registration and deactivation
- Payment processing with signature verification
- Duplicate order ID rejection
- Refund initiation, approval, rejection, and execution
- Refund window and amount validation
- Multi-signature payment threshold enforcement
- Paginated history queries with filters and sorting
- Global statistics tracking
- Payment cleanup by age

---

## Local Network Setup

A `docker-compose.yml` is provided to spin up a local Stellar node with Soroban RPC enabled.

```bash
# Validate the compose file before starting the local node
docker compose -f docker-compose.yml config

# 1. Start the local node and deploy the contract in one step
SOURCE_ACCOUNT=<secret-key> ./scripts/local_up.sh

# 2. Initialise admin (use the CONTRACT_ID printed by the script)
stellar contract invoke \
  --id <CONTRACT_ID> \
  --source-account <admin-secret-key> \
  --rpc-url http://localhost:8000/soroban/rpc \
  --network-passphrase "Standalone Network ; February 2017" \
  -- set_admin \
  --admin <admin-address>

# Stop the node when done
docker compose down
```

Secrets and local credentials should never be committed to the repository. Use environment variables or local `.env` files, and keep `.env.example` as the only example configuration file in source control.

Works on Linux and macOS (requires Docker Desktop or Docker Engine with Compose v2).

---

## Smoke Test

The smoke test script validates that the deployed contract is functional by exercising the admin initialization, merchant registration, payment path, and merchant retrieval.

### Run the smoke test

```bash
CONTRACT_ID=<contract-id> \
ADMIN_KEY=<admin-secret> \
MERCHANT_KEY=<merchant-secret> \
PAYER_KEY=<payer-secret> \
TOKEN_ADDRESS=<token-address> \
ADMIN_ADDRESS=<admin-address> \
MERCHANT_ADDRESS=<merchant-address> \
PAYER_ADDRESS=<payer-address> \
NETWORK=testnet \
./scripts/smoke_test.sh
```

By default the script automatically generates a throwaway ed25519 keypair, derives the canonical signature payload (see [docs/signature-format.md](docs/signature-format.md)), signs it, and passes the real signature to `process_payment_with_signature`. No manual key management is required for a standard run.

### Required environment variables

- `CONTRACT_ID` — deployed contract ID
- `ADMIN_KEY` — admin account secret key
- `MERCHANT_KEY` — merchant account secret key
- `PAYER_KEY` — payer account secret key
- `TOKEN_ADDRESS` — testnet SAC token address used for payment
- `ADMIN_ADDRESS` — admin public address
- `MERCHANT_ADDRESS` — merchant public address
- `PAYER_ADDRESS` — payer public address
- `NETWORK` — target network (`testnet` by default)

### Signature mode

The smoke test exercises **real ed25519 signature verification** by default. `scripts/generate_smoke_keypair.sh` handles key generation and signing:

1. Queries `get_merchant_nonce(merchant_address)` from the chain.
2. Constructs the canonical payload:
   `network_id (32 B) || contract_address XDR || nonce u64 BE (8 B) || order_id ScVal XDR || amount i128 BE (16 B)`
3. Generates a fresh throwaway ed25519 keypair using Node.js built-ins.
4. Signs the payload and exports `SMOKE_SIG`, `SMOKE_PUBKEY`, and `SMOKE_NONCE`.

For the full payload specification see **[docs/signature-format.md](docs/signature-format.md)**.

You may supply your own pre-computed values by setting all three variables before calling the script:

```bash
export SMOKE_SIG=<128-hex-char signature>
export SMOKE_PUBKEY=<64-hex-char public key>
export SMOKE_NONCE=<nonce u64>
./scripts/smoke_test.sh
```

Or run the helper manually:

```bash
eval "$(./scripts/generate_smoke_keypair.sh \
  --contract-id  "$CONTRACT_ID" \
  --merchant     "$MERCHANT_ADDRESS" \
  --order-id     "SMOKE_$(date +%s)" \
  --amount       1 \
  --network      testnet)"
./scripts/smoke_test.sh
```

> ⚠️ **Zeroed values are only valid for local/test builds.** The testnet WASM is compiled with `--release` and does **not** include the `#[cfg(test)]` bypass in `verify_signature`. Passing all-zero signatures against a live deployment will fail with `InvalidSignature`.

### Expected success criteria

The smoke test passes when each step succeeds without returning a non-zero exit code. It executes:

1. `set_admin`
2. `register_merchant`
3. `process_payment_with_signature` (with a genuine ed25519 signature)
4. `get_merchant`

On success, the script prints:

```text
✅ Smoke test passed.
```

### GitHub Actions secrets

To run the smoke test from GitHub Actions, set these repository secrets:

- `TESTNET_ADMIN_KEY`
- `TESTNET_MERCHANT_KEY`
- `TESTNET_PAYER_KEY`
- `TESTNET_TOKEN_ADDRESS`
- `TESTNET_ADMIN_ADDRESS`
- `TESTNET_MERCHANT_ADDRESS`
- `TESTNET_PAYER_ADDRESS`

The CI workflows (`testnet-smoke.yml` and `smoke_test.yml`) automatically run `generate_smoke_keypair.sh` before the smoke test step — no additional secrets are needed for signature generation.

---

## Escrow Smoke Test

The escrow smoke test validates the full escrow hold/release/cancel lifecycle
once the escrow functions from [#1111] are deployed.

### Run the escrow smoke test

```bash
CONTRACT_ID=<contract-id> \
ADMIN_KEY=<admin-secret>       ADMIN_ADDRESS=<admin-address> \
MERCHANT_KEY=<merchant-secret> MERCHANT_ADDRESS=<merchant-address> \
PAYER_KEY=<payer-secret>       PAYER_ADDRESS=<payer-address> \
TOKEN_ADDRESS=<token-address> \
NETWORK=testnet \
./scripts/smoke_test_escrow.sh
```

### Required environment variables

Same as the standard smoke test plus `ADMIN_ADDRESS`, `MERCHANT_ADDRESS`, and `PAYER_ADDRESS` (all already listed above).

### Expected success criteria

The escrow smoke test covers two paths and passes when all steps exit zero:

**Path A — hold → release**

1. `escrow_hold` — payer locks funds in escrow
2. Verify payer balance decreased (funds locked)
3. `get_escrow` — confirm escrow record exists on-chain
4. `escrow_release` — merchant releases funds
5. Verify merchant balance increased
6. `get_escrow` — confirm record removed after release

**Path B — hold → cancel**

1. `escrow_hold` — payer locks funds in escrow
2. `escrow_cancel` — payer cancels and reclaims funds
3. Verify payer balance restored
4. `get_escrow` — confirm record removed after cancel

On success the script prints:

```text
✅ Escrow smoke test passed.
```

### CI integration

The `escrow-smoke` job in `.github/workflows/testnet-smoke.yml` runs the
escrow smoke test automatically. It is gated by the repository variable
`ESCROW_SMOKE_ENABLED=true` — set this once [#1111] is merged and deployed to
testnet. The same GitHub Actions secrets used by the standard smoke test apply.

---

## Contract API

For a complete list of contract error codes, their descriptions, and remediation steps, see **[docs/errors.md](docs/errors.md)**.

### Admin Configuration

```bash
# Set admin (one-time)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_admin --admin $ADMIN_ADDR

# Transfer admin rights
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- transfer_admin --current_admin $ADMIN_ADDR --new_admin $NEW_ADMIN_ADDR

# Add allowed token (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- add_allowed_token --admin $ADMIN_ADDR --token $TOKEN_ADDR

# Remove allowed token (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- remove_allowed_token --admin $ADMIN_ADDR --token $TOKEN_ADDR

# Set platform fee (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_platform_fee --admin $ADMIN_ADDR --fee_bps 250 --fee_recipient $FEE_RECIPIENT_ADDR

# Set large payment threshold (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_large_payment_threshold --admin $ADMIN_ADDR --threshold 100000

# Set payment cleanup period (seconds)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_payment_cleanup_period --admin $ADMIN_ADDR --period 7776000

# Set multisig expiry duration (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_multisig_expiry_duration --admin $ADMIN_ADDR --duration 2592000

# Set refund window (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_refund_window --admin $ADMIN_ADDR --window_secs 2592000

# Set minimum refund amount (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- set_min_refund_amount --admin $ADMIN_ADDR --amount 100

# Pause the contract (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- pause_contract --admin $ADMIN_ADDR

# Unpause the contract (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- unpause_contract --admin $ADMIN_ADDR

# Get contract version
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_contract_version
```

### Merchant Management

```bash
# Check registration
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- is_registered --merchant_address $MERCHANT_ADDR

# Register
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- register_merchant \
  --merchant_address $MERCHANT_ADDR \
  --name "My Store" \
  --description "Store description" \
  --contact_info "contact@store.com" \
  --category Retail

# Update merchant profile
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- update_merchant \
  --merchant_address $MERCHANT_ADDR \
  --name "My Store Updated" \
  --description "Updated description" \
  --contact_info "support@store.com" \
  --category Retail

# Update just the merchant category (self-service, at most once per 30 days;
# an admin can call this at any time with --source-account $ADMIN_KEY and --caller $ADMIN_ADDR)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- update_merchant_category \
  --caller $MERCHANT_ADDR \
  --merchant_address $MERCHANT_ADDR \
  --category Digital

# Verify merchant (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- verify_merchant --admin $ADMIN_ADDR --merchant_address $MERCHANT_ADDR

# Unverify merchant (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- unverify_merchant --admin $ADMIN_ADDR --merchant_address $MERCHANT_ADDR

# Reactivate merchant (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- reactivate_merchant --admin $ADMIN_ADDR --merchant_address $MERCHANT_ADDR

# Deactivate merchant (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- deactivate_merchant --admin $ADMIN_ADDR --merchant_address $MERCHANT_ADDR

# Get merchant info
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_merchant --merchant_address $MERCHANT_ADDR

# List merchants (admin only, cursor-based pagination)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- get_merchants --admin $ADMIN_ADDR --cursor null --limit 10
```

### GDPR Data Deletion

Merchants in the EU can exercise their right to erasure under GDPR Article 17. See [`PRIVACY.md`](PRIVACY.md) for the full policy and [`docs/merchant-onboarding.md#data-deletion`](docs/merchant-onboarding.md#data-deletion) for step-by-step instructions.

```bash
# Step 1 — merchant submits deletion request (only the merchant can call this)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- request_merchant_data_deletion \
  --merchant $MERCHANT_ADDR

# Step 2 — admin confirms and executes the anonymisation within 30 days
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- confirm_merchant_data_deletion \
  --admin $ADMIN_ADDR \
  --merchant $MERCHANT_ADDR
```

On completion the `name`, `description`, and `contact_info` fields are replaced with `[deleted]` and a `lumenflow/merchant_data_deleted` event is emitted.

### Payment Processing

For detailed information on the signature payload format and how to build it in various languages, see **[docs/signature-format.md](docs/signature-format.md)**.

For batch payment processing (up to 10 items per call), error codes, partial failure handling, and idempotent re-submission, see **[docs/batch-payments.md](docs/batch-payments.md)**.

```bash
# Process payment with signature
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- process_payment_with_signature \
  --payer $PAYER_ADDR \
  --order_id "ORDER_001" \
  --merchant_address $MERCHANT_ADDR \
  --token_address $TOKEN_ADDR \
  --amount 1000 \
  --memo "Invoice #001" \
  --tags null \
  --signature "<64-byte-signature>" \
  --merchant_public_key "<32-byte-public-key>"

# Batch payment (atomic, up to 10 items)
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- batch_payment \
  --payments '[{"order_id":"ORDER_002","merchant_address":"$MERCHANT_ADDR","token_address":"$TOKEN_ADDR","amount":500,"memo":"Batch item 1","tags":null,"signature":"<64-byte-signature>","merchant_public_key":"<32-byte-public-key>"}]'

# Get payment by ID
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_payment_by_id --caller $CALLER_ADDR --order_id "ORDER_001"

# Get payment summary (public)
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_payment_summary --order_id "ORDER_001"

# Update payment status after a refund (merchant or admin)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- update_payment_status \
  --caller $MERCHANT_ADDR \
  --order_id "ORDER_001" \
  --refunded_amount 500

# Archive payment (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- archive_payment_record --admin $ADMIN_ADDR --order_id "ORDER_001"

# Cleanup expired payments (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- cleanup_expired_payments --admin $ADMIN_ADDR
```

### Payment Requests

```bash
# Create a payment request
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- create_payment_request \
  --merchant $MERCHANT_ADDR \
  --request_id "REQ_001" \
  --token_address $TOKEN_ADDR \
  --amount 2500 \
  --memo "Invoice request" \
  --ttl 86400

# Pay a payment request
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- pay_payment_request --payer $PAYER_ADDR --request_id "REQ_001"

# Cancel an unexpired payment request early (merchant only)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- cancel_payment_request --caller $MERCHANT_ADDR --request_id "REQ_001"

# Bulk-remove all expired payment requests (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- cancel_expired_payment_requests --admin $ADMIN_ADDR
```

### Payment History Queries

```bash
# Merchant history (paginated, sorted by date descending)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- get_merchant_payment_history \
  --merchant <merchant-address> \
  --cursor null \
  --limit 10 \
  --filter null \
  --sort_field Date \
  --sort_order Descending

# Payer history with amount filter
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- get_payer_payment_history \
  --payer <payer-address> \
  --cursor null \
  --limit 10 \
  --filter '{"amount_min":100,"amount_max":5000,"status":"Any"}' \
  --sort_field Amount \
  --sort_order Ascending

# Global stats (admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $ADMIN_KEY --network $NETWORK \
  -- get_global_payment_stats \
  --admin $ADMIN_ADDR \
  --date_start null \
  --date_end null

# Merchant stats (merchant only)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- get_merchant_stats --merchant $MERCHANT_ADDR
```

**Filter fields:** `date_start`, `date_end`, `amount_min`, `amount_max`, `token`, `status` (`Any` | `Completed` | `PartiallyRefunded` | `FullyRefunded`)

**Sort fields:** `Date` | `Amount`  
**Sort orders:** `Ascending` | `Descending`  
**Pagination:** cursor-based using `order_id`; max 100 results per page.

`PaymentPage` response fields:
- `payments`: records returned for the current page
- `next_cursor`: cursor to request the next page (or `null` if none)
- `total_matching`: total count of records that match the query before applying `limit`

### Refunds

Refund rules:
- Window: 30 days from `paid_at`
- Minimum refund amount: 100 stroops by default (admin-configurable via `set_min_refund_amount`)
- Partial refunds allowed; cumulative total cannot exceed original amount
- Initiator: payer or merchant
- Approver/Rejector: merchant or admin
- Executor: merchant (signs the token transfer)

```bash
# Initiate
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- initiate_refund \
  --caller <caller-address> \
  --refund_id "REFUND_001" \
  --order_id "ORDER_001" \
  --amount 500 \
  --reason "Customer request"

# Approve
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- approve_refund --caller <merchant-address> --refund_id "REFUND_001"

# Reject
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- reject_refund --caller <merchant-address> --refund_id "REFUND_001"

# Execute (merchant signs the transfer)
stellar contract invoke --id $CONTRACT_ID --source-account $MERCHANT_KEY --network $NETWORK \
  -- execute_refund --refund_id "REFUND_001"

# Get refund status
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_refund --refund_id "REFUND_001"

# List all refunds for an order (payer, merchant, or admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $CALLER_KEY --network $NETWORK \
  -- get_refunds_for_order --caller <caller-address> --order_id "ORDER_001"
```

### Multi-Signature Payments

```bash
# Initiate
stellar contract invoke --id $CONTRACT_ID --source-account $INITIATOR_KEY --network $NETWORK \
  -- initiate_multisig_payment \
  --initiator <initiator-address> \
  --payment_id "MS_001" \
  --merchant_address <merchant-address> \
  --token_address <token-address> \
  --amount 5000 \
  --signers '["<signer1>","<signer2>"]' \
  --required_signatures 2

# Sign
stellar contract invoke --id $CONTRACT_ID --source-account $SIGNER_KEY --network $NETWORK \
  -- sign_multisig_payment \
  --signer <signer-address> \
  --payment_id "MS_001" \
  --signature <signature-bytes>

# Execute (once threshold met)
stellar contract invoke --id $CONTRACT_ID --source-account $PAYER_KEY --network $NETWORK \
  -- execute_multisig_payment --payer <payer-address> --payment_id "MS_001"

# Cancel multisig payment (initiator or admin only)
stellar contract invoke --id $CONTRACT_ID --source-account $INITIATOR_KEY --network $NETWORK \
  -- cancel_multisig_payment \
  --caller $INITIATOR_ADDR \
  --payment_id "MS_001"

# Get multisig payment details
stellar contract invoke --id $CONTRACT_ID --source-account $SIGNER_KEY --network $NETWORK \
  -- get_multisig_payment \
  --caller $SIGNER_ADDR \
  --payment_id "MS_001"
```

---

## Events

Full event payload documentation and subscription guides can be found in [docs/events-reference.md](docs/events-reference.md).

For production monitoring — Horizon SSE streaming, alert thresholds, and example code — see [docs/monitoring.md](docs/monitoring.md).

| Event name | Trigger |
|---|---|
| `lumenflow/admin_set` | Admin initialised |
| `lumenflow/merchant_registered` | New merchant registered |
| `lumenflow/merchant_updated` | Merchant profile updated |
| `lumenflow/merchant_deactivated` | Merchant deactivated |
| `lumenflow/payment_processed` | Payment completed |
| `lumenflow/payment_archived` | Payment record removed |
| `lumenflow/refund_initiated` | Refund request opened |
| `lumenflow/refund_approved` | Refund approved |
| `lumenflow/refund_rejected` | Refund rejected |
| `lumenflow/refund_executed` | Refund transfer completed |
| `lumenflow/multisig_initiated` | Multisig payment created |
| `lumenflow/multisig_executed` | Multisig payment executed |
| `lumenflow/payment_request_paid` | Payment request completed |
| `lumenflow/suspicious_activity` | Safety threshold exceeded |
| `lumenflow/merchant_deletion_requested` | Merchant submitted a GDPR data-deletion request |
| `lumenflow/merchant_data_deleted` | Merchant PII fields anonymised after admin confirmation |

---

## Frontend Quickstart

The `frontend/` directory contains three standalone HTML pages that let you interact with LumenFlow without any build step.

| Page | File | Purpose |
|------|------|---------|
| Payment History | `frontend/history.html` | Browse and filter your payment records |
| Payment Receipt | `frontend/receipt.html` | View a receipt for a specific order |
| Multisig Payment | `frontend/multisig.html` | Initiate and sign multi-signature payments |

### Progressive Web App (PWA)

All frontend pages ship with a `manifest.json` and a service worker (`sw.js`) so the payment UI can be installed on mobile devices and used offline for receipt viewing.

**Install on Android (Chrome):**
1. Open `history.html` or `receipt.html` in Chrome on your Android device.
2. Tap the browser menu (⋮) and select **"Add to Home screen"** (or wait for the automatic install banner).
3. Confirm the installation — LumenFlow will appear as a home-screen app.

**Install on iOS (Safari):**
1. Open any page in Safari.
2. Tap the **Share** button (□↑) and choose **"Add to Home Screen"**.
3. Tap **Add** — the app icon will appear on your home screen.

**Install on desktop (Chrome / Edge):**
1. Open any page in the browser.
2. Click the install icon (⊕) in the address bar, or open the browser menu and choose **"Install LumenFlow"**.

**Offline use:**
The service worker caches the app shell and mock receipt data on first load. Receipt pages work offline using cached data. When connectivity is restored the cache is updated automatically.

**Lighthouse PWA score:**
Run a Lighthouse audit from Chrome DevTools (Lighthouse → Mobile → PWA) against a locally served build to verify the score. The target is 90+.

### Open locally

Simply open any file directly in a browser:

```bash
# Linux / macOS
xdg-open frontend/history.html   # Linux
open frontend/history.html        # macOS

# Or serve with any static server to avoid browser CORS restrictions
npx serve frontend
# then visit http://localhost:3000
```

### Demo mode vs live mode

By default the pages run in **demo mode** — they render with hard-coded mock data so you can preview the UI without a deployed contract.

To switch to **live mode**, set the following environment variables before serving the pages (or edit the `<script>` block at the top of each HTML file):

| Variable | Description | Example |
|----------|-------------|---------|
| `LUMENFLOW_CONTRACT_ID` | Deployed contract address | `CABC…XYZ` |
| `LUMENFLOW_NETWORK` | Stellar network to connect to | `testnet` or `mainnet` |
| `LUMENFLOW_RPC_URL` | Soroban RPC endpoint | `https://soroban-testnet.stellar.org` |

Example using a simple HTTP server with injected config:

```bash
export LUMENFLOW_CONTRACT_ID="CABC...XYZ"
export LUMENFLOW_NETWORK="testnet"
export LUMENFLOW_RPC_URL="https://soroban-testnet.stellar.org"
npx serve frontend
```

> **Note:** The pages connect to Stellar Freighter or a compatible browser wallet for transaction signing. Install the [Freighter extension](https://www.freighter.app/) before using live mode.

---

## Testnet Deployment

```bash
NETWORK=testnet SOURCE_ACCOUNT=<testnet-secret-key> ./scripts/deploy.sh
```

Get testnet XLM from the [Stellar Friendbot](https://friendbot.stellar.org).

---

## Verifying the Deployed WASM

LumenFlow supports independent, reproducible verification of the deployed contract binary.
Every release publishes a SHA-256 hash in [docs/release-hashes.md](docs/release-hashes.md)
so that anyone can confirm the on-chain binary matches the open-source code.

### Quick verify

```bash
# 1. Clone the repo at the release tag
git clone https://github.com/Gloriachinedu/lumenflow-contracts.git
cd lumenflow-contracts
git checkout v1.0.0          # replace with the target version

# 2. Install the pinned toolchain (reads rust-toolchain.toml automatically)
rustup show

# 3. Run the verification script
./scripts/verify-build.sh v1.0.0
```

A passing run prints `✅  Hash match — build is reproducible for v1.0.0.`

### What is checked

| Factor | Pinned by |
|--------|-----------|
| Rust compiler version | `rust-toolchain.toml` (`channel = "1.87.0"`) |
| All dependency versions | `Cargo.lock` (committed to this repo) |
| Compiler flags | `[profile.release]` in `Cargo.toml` |

### Compare against the on-chain binary

```bash
# Download the released artifact from GitHub Releases
curl -LO https://github.com/Gloriachinedu/lumenflow-contracts/releases/download/v1.0.0/lumenflow_v1.0.0.wasm.sha256
cat lumenflow_v1.0.0.wasm.sha256
```

Both the local build and the GitHub Release artifact must produce the same SHA-256.

---

## Troubleshooting

For a full list of common errors (build, deploy, runtime, and upgrade) with causes and resolution steps, see the **[Troubleshooting Guide](docs/troubleshooting.md)**.

Quick reference for the most frequent issues:

**WASM target missing:**
```bash
rustup target add wasm32-unknown-unknown
```

**Local network fails to start:**
```bash
stellar network container restart local
```

**Insufficient XLM for fees:** Fund your account via Friendbot (testnet) or acquire XLM (mainnet).

**Test failures:** Ensure `soroban-sdk` version in `Cargo.toml` matches `rust-toolchain.toml` channel.

> Found an error not listed? Open a PR using the [troubleshooting entry template](.github/ISSUE_TEMPLATE/troubleshooting_entry.yml).

---

## Frontend Dev Server

A lightweight local preview server is included under `frontend/` for working on static UI pages without a production build step.

**Requirements:** Node.js ≥ 18

```bash
# One-command start (installs deps on first run)
./scripts/dev.sh
```

Or run directly:

```bash
cd frontend
npm install   # first time only
npm run dev   # starts http://localhost:3000 with live reload
```

The server watches `**/*.html`, `**/*.css`, and `**/*.js` inside `frontend/` and refreshes the browser automatically on changes.

---

## Community & Support

Need help or want to discuss LumenFlow?

- **Discord Server:** Join our [Discord community](https://discord.gg/lumenflow) to chat with developers and other users.
- **Q&A Discussions:** Ask questions in [GitHub Discussions — Q&A](https://github.com/Gloriachinedu/lumenflow-contracts/discussions/categories/q-a).
- **Developer Help:** SDK, deployment, and tooling questions in [Developer Help](https://github.com/Gloriachinedu/lumenflow-contracts/discussions/categories/developer-help).
- **Feature Requests:** Propose and discuss new features in [Feature Requests](https://github.com/Gloriachinedu/lumenflow-contracts/discussions/categories/feature-requests).
- **Support Guidelines:** See [SUPPORT.md](SUPPORT.md) for where to get help and how to report bugs.

---

## Webhook / Off-Chain Notifications

Merchants can receive real-time payment event notifications in their backend systems via the Horizon event stream. See [docs/webhook-integration.md](docs/webhook-integration.md) for a full guide including a Node.js example server and idempotency best practices.

---

## Dependency Updates

Dependencies are kept current automatically via [Dependabot](https://docs.github.com/en/code-security/dependabot), configured in [`.github/dependabot.yml`](.github/dependabot.yml).

### Covered ecosystems

| Ecosystem | Directory | Schedule |
|-----------|-----------|----------|
| `cargo` (Rust workspace, contracts, CLI) | `/` | Monthly |
| `npm` (SDK) | `/sdk` | Weekly |
| `npm` (frontend) | `/frontend` | Weekly |
| `github-actions` (workflows) | `/` | Weekly |

### Policy

- **Schedule:** `npm` and `github-actions` dependencies are checked **weekly**; `cargo` dependencies are checked **monthly** to limit churn in the contract workspace.
- **Target branch:** every Dependabot PR targets `main`.
- **Labels:** all Dependabot PRs are automatically labelled `dependencies` so they can be filtered and triaged easily.
- **Security updates:** Dependabot alerts for vulnerable dependencies create pull requests **immediately**, independent of the regular schedule. These should be reviewed and merged with priority.
- **Review:** routine version bumps are merged once CI passes; major version bumps and security fixes require maintainer review.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). All contributions are welcome — bug fixes, features, documentation, and tests.

New contributors should start with the [Developer Onboarding Guide](docs/ONBOARDING.md).

## Governance

See [GOVERNANCE.md](GOVERNANCE.md) for project decision-making, the RFC process, and maintainer responsibilities.

## Localization and Translation

We maintain localized versions of the README to support Spanish and Portuguese readers. The translated files are:

- [README.es.md](README.es.md)
- [README.pt.md](README.pt.md)

### Translation workflow

1. Update the canonical `README.md` with new content or structural changes.
2. Notify translators and update the corresponding localized files.
3. Verify that key docs and examples are preserved in translations.
4. Keep translations synchronized by reviewing changes during each release or docs update.

### Prioritized documents for translation

1. `README.md` — primary project overview and getting started guide.
2. `SECURITY.md` — responsible disclosure and incident reporting.
3. `docs/errors.md` — complete error code catalogue, descriptions, and remediation steps.
4. `docs/events-reference.md` — event payload definitions and integrations.
5. `sdk/README.md` — SDK usage and helper method guidance.

## Security

See [SECURITY.md](SECURITY.md) for responsible disclosure instructions.

Supply-chain security is continuously assessed with the [OpenSSF Scorecard](https://securityscorecards.dev/viewer/?uri=github.com/Gloriachinedu/lumenflow-contracts) workflow (`.github/workflows/scorecard.yml`), which runs weekly and on every push to `main`. Results are published to the GitHub Code Scanning dashboard. The repository targets an OpenSSF Scorecard score of **at least 7/10 before mainnet deployment**.

| Topic | Document |
|-------|----------|
| Reporting policy | [SECURITY.md](SECURITY.md) · [`.well-known/security.txt`](.well-known/security.txt) |
| Disclosure & incident-response workflow | [docs/security/vulnerability-disclosure-and-incident-response.md](docs/security/vulnerability-disclosure-and-incident-response.md) |
| Incident response runbook | [docs/runbooks/incident-response-runbook.md](docs/runbooks/incident-response-runbook.md) |
| Security regression catalogue | [docs/security/regression-catalog.md](docs/security/regression-catalog.md) (`scripts/security-regression-check.sh`) |

## Security Audit

[![Audit: Pending](https://img.shields.io/badge/Audit-Pending-orange)](docs/audit/audit-report-v1.0.md)

A formal third-party security audit of the LumenFlow smart contract is in progress before mainnet launch.

| Item | Detail |
|------|--------|
| Engagement plan | [docs/audit/audit-engagement-plan.md](docs/audit/audit-engagement-plan.md) |
| Audit report | [docs/audit/audit-report-v1.0.md](docs/audit/audit-report-v1.0.md) |
| Audit scope | All public contract functions, storage layout, signature verification, access control |
| Status | 🔴 Pending — audit in progress |
| Mainnet deployment | Blocked until all Critical and High findings are resolved (`scripts/audit-readiness-check.sh --mainnet`) |

All Critical findings will have remediation PRs before mainnet deployment. A re-audit is scheduled after any Critical finding remediation.

## License

[MIT](LICENSE) © 2026 LumenFlow Contributors

## License Policy

Dependency licenses and security advisories are enforced automatically. Every pull request runs `cargo deny check` in CI, and any denied license or unresolved security advisory blocks the merge.

### Allowed licenses

The following licenses are permitted for dependencies (see [`deny.toml`](deny.toml)):

- MIT
- Apache-2.0
- Apache-2.0 WITH LLVM-exception
- ISC
- BSD-2-Clause
- BSD-3-Clause
- Unicode-DFS-2016
- CC0-1.0
- Zlib

### Requesting an exception

If a dependency uses a license outside this list, it must be explicitly allowed rather than silently accepted:

1. Add the license (or crate) to the `licenses.exceptions` list in [`deny.toml`](deny.toml).
2. Document the rationale for the exception and an expiry/review date in a comment next to the entry.
3. Mirror the exception in [`audit.toml`](audit.toml) so the advisory and license policies stay in sync.
4. Explain the exception in the pull request description so reviewers can evaluate it.

Exceptions without a documented rationale and expiry will be rejected during review.

### Running the check locally

```bash
make deny
```

This runs `cargo deny check` against the workspace using the repository's `deny.toml` and `audit.toml` configuration, matching what CI executes on every pull request.

## Handsoff notes

<!-- handsoff-issue-1332 -->
- #1332: [Frontend] Ensure all icon SVGs have accessible title and desc elements
