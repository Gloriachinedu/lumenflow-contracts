# Testnet / Mainnet Credential Separation

This document defines the policy and implementation for separating testnet and
mainnet credentials at the infrastructure boundary in LumenFlow.

---

## Principle

Testnet and mainnet credentials must be strictly isolated. A compromise of testnet
credentials must never be able to affect mainnet. This is enforced at three layers:

1. **GitHub Actions secrets** — separate secret names per environment
2. **Workflow files** — each workflow references only the secrets for its target network
3. **CI validation** — the `validate-credentials.yml` workflow enforces the separation on every PR

---

## Secret Naming Convention

All GitHub Actions secrets follow the `<NETWORK>_<PURPOSE>` pattern:

| Secret name | Environment | Purpose |
|---|---|---|
| `TESTNET_DEPLOYER_KEY` | testnet | Stellar secret key for the deploy account |
| `TESTNET_ADMIN_KEY` | testnet | Stellar secret key for the contract admin |
| `TESTNET_MERCHANT_KEY` | testnet | Stellar secret key for smoke test merchant |
| `TESTNET_PAYER_KEY` | testnet | Stellar secret key for smoke test payer |
| `TESTNET_TOKEN_ADDRESS` | testnet | SAC token address for smoke tests |
| `TESTNET_ADMIN_ADDRESS` | testnet | Public address of the testnet admin |
| `TESTNET_MERCHANT_ADDRESS` | testnet | Public address of the testnet merchant |
| `TESTNET_PAYER_ADDRESS` | testnet | Public address of the testnet payer |
| `TESTNET_SOURCE_ACCOUNT` | testnet | Source account for rollback operations |
| `MAINNET_DEPLOYER_KEY` | mainnet | Stellar secret key for the deploy account |
| `MAINNET_ADMIN_KEY` | mainnet | Stellar secret key for the contract admin |
| `MAINNET_SOURCE_ACCOUNT` | mainnet | Source account for mainnet operations |
| `MAINNET_ADMIN_ADDRESS` | mainnet | Public address of the mainnet admin |

> **Rule:** A workflow that targets testnet must reference only `TESTNET_*` secrets.
> A workflow that targets mainnet must reference only `MAINNET_*` secrets.

---

## Credential Inventory

The table below is the authoritative inventory of every credential LumenFlow uses.
Each credential is scoped to a single environment (`local`, `testnet`, or `mainnet`)
and must never be reused across environments.

| Credential | Purpose | Scope | Rotation frequency | Storage location |
|---|---|---|---|---|
| Deploy key (`<NETWORK>_DEPLOYER_KEY`) | Signs and submits contract deployment transactions | One Stellar account per network; deploy only | Every 90 days, and immediately on suspected compromise or when a maintainer with access leaves | GitHub Actions secrets (`TESTNET_DEPLOYER_KEY`, `MAINNET_DEPLOYER_KEY`); local: gitignored `.env.<network>` |
| Admin key (`<NETWORK>_ADMIN_KEY`) | Signs privileged contract admin operations (config, upgrades, pauses) | One Stellar account per network; contract admin role | Every 90 days, and immediately on suspected compromise | GitHub Actions secrets (`TESTNET_ADMIN_KEY`, `MAINNET_ADMIN_KEY`); local: gitignored `.env.<network>`; see `docs/admin-key-rotation.md` |
| Smoke-test keys (`TESTNET_MERCHANT_KEY`, `TESTNET_PAYER_KEY`) | Sign smoke-test payments between merchant and payer accounts | Testnet only; disposable test accounts | Every 30 days (or per smoke-test run for ephemeral accounts) | GitHub Actions secrets only; never used on mainnet |
| Rollback source account (`<NETWORK>_SOURCE_ACCOUNT`) | Source account for rollback and recovery operations | One Stellar account per network; rollback only | Every 90 days, and immediately after any rollback is executed | GitHub Actions secrets (`TESTNET_SOURCE_ACCOUNT`, `MAINNET_SOURCE_ACCOUNT`); local: gitignored `.env.<network>` |
| Webhook signing secret (`<NETWORK>_WEBHOOK_SIGNING_SECRET`) | HMAC key used to sign and verify outbound webhook payloads | Per environment; shared by the webhook sender and receivers | Every 180 days, and immediately if a receiver or log leaks it | GitHub Actions secrets; production value in the deployment platform's secret store; local: gitignored `.env.<network>` |
| RPC API key (`<NETWORK>_RPC_API_KEY`) | Authenticates requests to the Stellar RPC / Horizon provider | Per environment and per provider project; read-only RPC access | Every 180 days, and immediately on provider-side leak reports | GitHub Actions secrets; local: gitignored `.env.<network>`; never committed to `scripts/env/*.env` |
| Monitoring credentials (`<NETWORK>_MONITORING_TOKEN`, `<NETWORK>_MONITORING_DSN`) | Authenticate metrics, logs, and error reporting to the monitoring backend | Per environment; write-only ingest scope | Every 180 days, and immediately if a token appears in logs or client bundles | Deployment platform secret store; GitHub Actions secrets for CI smoke checks; local: gitignored `.env.<network>` |
| AWS credentials (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`) | Terraform plan/apply for dev and testnet infrastructure | Dev/testnet AWS account only; no mainnet access | Every 90 days via IAM key rotation | GitHub Actions secrets; never stored locally outside an AWS profile |

> **Rule:** Every credential above must exist as a separate value per environment.
> A testnet value must never be copied into a mainnet secret slot, and vice versa.
> Public addresses (`*_ADDRESS`) and token addresses (`*_TOKEN_ADDRESS`) are not
> secrets but follow the same `<NETWORK>_*` naming convention.

---

## Creating Credentials in a Fresh Environment

Follow these steps in order when bootstrapping a new environment (for example, a
new testnet deployment or a rebuilt mainnet setup). Replace `<network>` with
`testnet` or `mainnet` throughout.

### 1. Deploy key

1. Generate a new Stellar keypair locally: `stellar keys generate <network>-deployer --network <network>`.
2. Record the public key as `<NETWORK>_DEPLOYER_ADDRESS` (non-secret).
3. Fund the account on the target network (friendbot on testnet; a transfer from
   an existing funded account on mainnet).
4. Store the secret key as the GitHub Actions secret `<NETWORK>_DEPLOYER_KEY`
   (`Settings → Secrets → Actions → New repository secret`).
5. For local use, write it only to the gitignored `.env.<network>` file (see
   `docs/secrets-and-local-env.md`).

### 2. Admin key

1. Generate a separate keypair: `stellar keys generate <network>-admin --network <network>`.
   Never reuse the deploy key.
2. Fund the account on the target network.
3. Store the secret as `<NETWORK>_ADMIN_KEY` and the public key as
   `<NETWORK>_ADMIN_ADDRESS`.
4. Transfer the contract admin role to this account as part of deployment.
5. Record the creation date so the 90-day rotation schedule can be tracked; see
   `docs/admin-key-rotation.md` for the full rotation procedure.

### 3. Smoke-test keys (testnet only)

1. Generate two disposable keypairs, `<network>-merchant` and `<network>-payer`.
2. Fund both via friendbot.
3. Store `TESTNET_MERCHANT_KEY`, `TESTNET_PAYER_KEY`, `TESTNET_MERCHANT_ADDRESS`,
   and `TESTNET_PAYER_ADDRESS` as GitHub Actions secrets.
4. Do not create these secrets in the mainnet environment.

### 4. Rollback source account

1. Generate a dedicated keypair: `stellar keys generate <network>-rollback --network <network>`.
2. Fund it with enough XLM to cover rollback transaction fees.
3. Store the secret as `<NETWORK>_SOURCE_ACCOUNT` (the variable name is historical;
   it holds the secret key) and keep the public address in the runbook.

### 5. Webhook signing secret

1. Generate a random 32-byte value, e.g. `openssl rand -hex 32`.
2. Store it as `<NETWORK>_WEBHOOK_SIGNING_SECRET` in GitHub Actions secrets and in
   the deployment platform's secret store.
3. Configure the same value on every webhook receiver for that environment.
4. Never reuse a testnet signing secret on mainnet receivers.

### 6. RPC API key

1. Create a project/API key in the RPC provider dashboard for the target network.
2. Restrict the key to read-only RPC access and, where supported, to the CI and
   deployment egress IPs.
3. Store it as `<NETWORK>_RPC_API_KEY` in GitHub Actions secrets and the deployment
   platform secret store.
4. Keep only the non-secret RPC URL in `scripts/env/<network>.env`; the key is
   appended at runtime from the environment variable.

### 7. Monitoring credentials

1. Create a write-only ingest token (and DSN, if the backend uses one) in the
   monitoring provider for the target environment.
2. Store them as `<NETWORK>_MONITORING_TOKEN` and `<NETWORK>_MONITORING_DSN` in the
   deployment platform secret store, and in GitHub Actions secrets if CI smoke
   checks emit metrics.
3. Verify the token has no read or admin scope.

### 8. AWS credentials (dev/testnet only)

1. Create an IAM user or role scoped to the dev/testnet AWS account with the
   permissions required by `terraform-plan.yml`.
2. Generate an access key pair and store it as `AWS_ACCESS_KEY_ID` and
   `AWS_SECRET_ACCESS_KEY` in GitHub Actions secrets.
3. Do not create AWS secrets in the mainnet environment.

After creating all credentials, open a PR and run `validate-credentials.yml` to
confirm the separation checks pass.

---

## Environment Files

The `scripts/env/` directory contains non-secret network configuration (RPC URLs,
passphrases) for each environment:

| File | `NETWORK` value | Secret? |
|---|---|---|
| `scripts/env/local.env` | `local` | No |
| `scripts/env/testnet.env` | `testnet` | No |
| `scripts/env/mainnet.env` | `mainnet` | No — RPC URL placeholder only |

These files are tracked in git. They **must not** contain secret keys. Secret keys
are passed through environment variables injected by the CI secret store or locally
via gitignored `.env.<network>` files (see `docs/secrets-and-local-env.md`).

The `NETWORK` value in each env file must match its filename (e.g., `mainnet.env`
must contain `NETWORK=mainnet`). This is validated by the `validate-credentials.yml`
workflow.

---

## Workflow Separation Matrix

| Workflow | Target network | Secrets used |
|---|---|---|
| `ci.yml` | none (unit tests) | none |
| `deploy-testnet.yml` | testnet | `TESTNET_*` |
| `testnet-smoke.yml` | testnet | `TESTNET_*` |
| `smoke_test.yml` | testnet | `TESTNET_*` |
| `terraform-plan.yml` | dev/testnet | `AWS_*` |
| `deploy-mainnet.yml` | mainnet | `MAINNET_*` |

> **No workflow should reference credentials from both testnet and mainnet.**

---

## CI Validation

The `.github/workflows/validate-credentials.yml` workflow runs on every PR and
push to `main`/`develop`. It performs four checks:

1. **Mainnet secrets in testnet workflows** — fails if any `MAINNET_*` secret is
   referenced in a testnet workflow file.
2. **Testnet secrets in mainnet workflows** — fails if any `TESTNET_*` secret is
   referenced in a mainnet workflow file.
3. **Env file NETWORK values** — verifies that each `scripts/env/*.env` file
   declares the correct `NETWORK` value.
4. **Accidental secret key commits** — scans tracked files for patterns matching
   Stellar secret keys (56-char base32 strings starting with `S`).

A PR that violates any of these checks cannot be merged until the violation is resolved.

---

## Local Development

For local development, use separate gitignored env files per network:

```bash
cp .env.example .env.testnet
cp .env.example .env.mainnet
```

Never populate the same `.env` file with both testnet and mainnet keys. The deploy
scripts load `.env.<network>` based on the `NETWORK` variable, so only the correct
credentials are loaded at runtime.

---

## Failure Modes

| Failure | Effect | Remediation |
|---|---|---|
| Mainnet key used in testnet workflow | CI check fails; PR blocked | Remove the mainnet secret reference; use the corresponding `TESTNET_*` secret |
| Wrong `NETWORK` in env file | CI check fails; deploy may target wrong network | Correct the `NETWORK` value in `scripts/env/<network>.env` |
| Secret key committed to git | CI gitleaks scan fails; PR blocked | Rotate the key immediately; remove from git history with `git filter-repo` |
| Testnet key set as mainnet secret in GitHub repo | Not detectable by CI | Enforce naming convention when adding/rotating secrets in GitHub settings |

---

## Rotating Credentials

When rotating a secret key:

1. Generate a new key for the affected network only.
2. Fund the new key on the target network.
3. Update the GitHub Actions secret (`Settings → Secrets → Actions`).
4. Verify the relevant workflow runs successfully with the new key.
5. Revoke the old key by draining its XLM balance and abandoning it.

Never copy a key from testnet to mainnet or vice versa.

For the full admin key rotation runbook (including contract admin transfer and
verification steps), see `docs/admin-key-rotation.md`. For how secrets are stored
and loaded locally and in CI, see `docs/secrets-and-local-env.md`.

---

## Review Requirement

Changes to this document — and any change that adds, removes, or renames a
credential — must be reviewed and approved by a maintainer before merge. The
`validate-credentials.yml` workflow must pass on the PR.

---

## References

- `docs/admin-key-rotation.md` — Admin key rotation runbook
- `docs/secrets-and-local-env.md` — Local and CI secrets management
- `.github/workflows/validate-credentials.yml` — Automated separation checks
- `.github/workflows/secrets-scan.yml` — Gitleaks scan
- `.gitleaks.toml` — Secret detection rules
- `scripts/env/` — Non-secret environment configuration files
