# Build Artifact Retention & Cleanup

## S3 Backup Retention

The reusable Terraform S3 module applies a lifecycle rule to objects under
`backups/`. By default, current and noncurrent object versions transition to
S3 Glacier after 30 days and expire after 365 days. The module's
`backup_lifecycle` input can override the prefix and both retention periods.
Expiration must be greater than the transition age.

The lifecycle configuration is managed by Terraform, so applying the updated
module updates the rule on its bucket, including buckets already in Terraform
state. Objects outside the configured backup prefix are unaffected by this
rule.

## Restore Drill Results

A monthly backup restore drill verifies that backups are actually recoverable,
not just created. The drill is automated by
`.github/workflows/backup-restore.yml`, which runs on the **first Monday of
each month** (and can also be triggered manually via `workflow_dispatch`).

Each drill:

1. Provisions a fresh, isolated environment.
2. Restores the latest backup into it.
3. Runs smoke tests against the restored data.
4. Measures the **Recovery Time Objective (RTO)** — the drill fails if the
   restore takes **4 hours or more**.
5. Sends an alert to the on-call team on any failure.

### Recording results

After every run the workflow appends a row to the table below (newest first)
and commits the update to this file. Do not edit the table by hand; it is
managed by the `backup-restore.yml` workflow.

| Drill date | RTO | Outcome | Backup checksum |
|---|---|---|---|
| _No drills recorded yet_ | — | — | — |

## CI Artifact Retention

The LumenFlow CI pipeline uploads the compiled WASM binary as a GitHub Actions artifact after every successful build.

| Artifact | Workflow | Job | Retention |
|---|---|---|---|
| `lumenflow-wasm` (`lumenflow.wasm`) | `.github/workflows/ci.yml` | `build` | **30 days** |
| Release artifacts (WASM, CLI binaries, checksums, signatures) | `.github/workflows/release.yml` | release jobs | **30 days** as Actions artifacts; **indefinite** via GitHub Releases |

This is configured in `.github/workflows/ci.yml`:

```yaml
- name: Upload WASM artifact
  uses: actions/upload-artifact@v4
  with:
    name: lumenflow-wasm
    path: target/wasm32-unknown-unknown/release/lumenflow.wasm
    retention-days: 30
```

Every `upload-artifact` step in `.github/workflows/release.yml` also sets
`retention-days: 30`, so intermediate build artifacts are pruned automatically.
Release artifacts — the WASM binary, CLI binaries, checksums, and signatures —
are published as assets on GitHub Releases, where they are retained
indefinitely and are not subject to the 30-day Actions artifact expiry.

After 30 days, GitHub automatically deletes the artifact. You can also delete artifacts manually from the **Actions → workflow run → Artifacts** section in the GitHub UI, or via the GitHub CLI:

```bash
# List artifacts for a run
gh api repos/Gloriachinedu/lumenflow-contracts/actions/artifacts

# Delete a specific artifact by ID
gh api --method DELETE repos/Gloriachinedu/lumenflow-contracts/actions/artifacts/<artifact-id>
```

## Cost Impact

GitHub Actions artifact storage is billed per GB-month, and artifacts that are
never pruned accumulate indefinitely — every CI run adds another copy of the
build output. Setting `retention-days: 30` on all `upload-artifact` steps caps
this accumulation: only the last 30 days of build artifacts are stored at any
time, which keeps storage costs bounded and predictable regardless of how many
commits are pushed.

Release assets (WASM, CLI binaries, checksums, signatures) are intentionally
permanent. They are small, published only on tagged releases, and are required
for users to verify and consume released versions, so their storage cost is
negligible and expected.

## Quarterly Storage Audit

Repository storage is audited **quarterly** to confirm the retention policy is
being enforced and to catch unexpected growth. The audit is tracked as a
recurring issue (or a scheduled workflow) so it is not forgotten.

Checklist for each audit:

1. List all artifacts in the repository:

   ```bash
   gh api repos/Gloriachinedu/lumenflow-contracts/actions/artifacts
   ```

2. Identify any artifacts older than 30 days or unexpectedly large.
3. Verify that release assets (WASM, CLI binaries, checksums, signatures) are
   attached to their GitHub Releases.
4. Delete stale artifacts that were not pruned automatically:

   ```bash
   gh api --method DELETE repos/Gloriachinedu/lumenflow-contracts/actions/artifacts/<artifact-id>
   ```

5. Record the audit date and findings in the tracking issue.

## Local Build Artifact Cleanup

Cargo writes build outputs to the `target/` directory. Over time this can grow to several gigabytes.

### Remove all build output

```bash
cargo clean
```

### Remove only the WASM release build

```bash
rm -rf target/wasm32-unknown-unknown/release/lumenflow.wasm
```

### Remove only the debug build

```bash
rm -rf target/debug
```

### Check disk usage before cleaning

```bash
du -sh target/
```

> **Tip:** `target/` is listed in `.gitignore` and is never committed. It is safe to delete at any time — Cargo will rebuild from source on the next `cargo build`.
