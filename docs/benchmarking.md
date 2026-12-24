# Benchmarking

**Version:** 1.1.0 — **Last updated:** 2026-07-26

This document describes the benchmark harness for the LumenFlow smart contract,
how to run hot-path performance measurements locally, how to interpret Soroban
CPU-instruction and memory-byte output, how to read and update the regression
baseline, and how to trigger the CI benchmark job manually.

---

## Goals

The benchmark harness measures relative runtime across all public hot-path
contract operations to:

- Establish baseline performance metrics for each release.
- Detect regressions (>10 % wall-clock increase) before they reach `main`.
- Guide optimisation work by identifying the costliest storage and compute paths.

---

## Prerequisites

Before running benchmarks locally, make sure you have:

- **Rust toolchain 1.87.0** (the version pinned in `rust-toolchain.toml`). Install
  it with `rustup toolchain install 1.87.0` or simply let `rustup` pick it up
  automatically from the workspace root.
- **A release-mode build cache.** Benchmarks compile in `--release`; the first
  run is slow (several minutes) while dependencies build.
- **A quiet machine.** Close CPU-heavy applications and plug in laptops so
  frequency scaling does not skew results.
- **Optional:** `gh` CLI (GitHub CLI) if you want to trigger CI jobs from the
  terminal.

Verify your setup from the workspace root:

```bash
rustc --version   # should report 1.87.0
cargo --version
```

---

## Measured hot paths

| Benchmark | Reads | Writes | Dominant cost |
|-----------|------:|-------:|---------------|
| `process_payment_with_signature` | ~8 | ~6 | ed25519 verification |
| `get_merchant_payment_history` | ~22 | 0 | index scan + sort |
| `cleanup_expired_payments` | ~12 | ~10 | index scan + remove |
| `batch_payment` (10 items) | ~60 | ~40 | per-item sig verify + storage |
| `create_escrow` | ~5 | ~3 | token transfer + write |
| `release_escrow` | ~3 | ~2 | timestamp check + transfer |

> **Note:** "Reads" and "Writes" are approximate counts of Soroban storage
> operations (persistent + temporary + instance).  Actual instruction-unit
> consumption in a live network depends on entry sizes, key complexity, and
> XDR serialisation overhead.

---

## Running benchmarks locally

### From the workspace root

```bash
cargo bench --manifest-path contracts/lumenflow/Cargo.toml
```

### From the contract directory

```bash
cd contracts/lumenflow
cargo bench
```

Criterion prints a statistical summary including mean, standard deviation, and
change vs the saved baseline.  The first run saves the baseline automatically
under `contracts/lumenflow/target/criterion/`.

### Run a single benchmark

Pass a filter substring after `--` to run only matching benchmarks:

```bash
# Only the payment hot path
cargo bench --manifest-path contracts/lumenflow/Cargo.toml -- process_payment

# Only escrow benchmarks
cargo bench --manifest-path contracts/lumenflow/Cargo.toml -- escrow
```

### Save a named baseline

```bash
cargo bench --manifest-path contracts/lumenflow/Cargo.toml -- --save-baseline v1.0.0
```

### Compare against a saved baseline

```bash
cargo bench --manifest-path contracts/lumenflow/Cargo.toml -- --baseline v1.0.0
```

Named baselines are stored under `contracts/lumenflow/target/criterion/<bench>/<baseline>/`
and are local to your machine.  The **regression gate** baseline that CI uses is
a separate, committed file — see
[Benchmark Regression CI](#benchmark-regression-ci).

---

## Soroban CPU instruction and memory byte budgets

Soroban meters contract execution in two resources:

- **CPU instructions** — a deterministic count of VM instructions executed
  (arithmetic, host-function calls, signature verification, storage access,
  XDR serialisation, etc.).  This is the primary cost driver on-chain.
- **Memory bytes** — the peak number of bytes allocated during execution,
  including host-side buffers for storage entries and XDR values.

Both are enforced against network-configured budgets.  When a contract exceeds
either budget, the transaction fails with a budget-exceeded error rather than
running out of wall-clock time.  Because instruction counts are deterministic,
they are the right metric for comparing contract versions; wall-clock time is
only a proxy.

### How the test framework reports budgets

The Soroban test framework (`soroban_sdk::Env`) tracks CPU instructions and
memory bytes for every invocation.  In tests you can read them directly:

```rust
let env = Env::default();
// ... invoke the contract ...
let cpu = env.budget().cpu_instruction_cost();
let mem = env.budget().memory_bytes_cost();
println!("cpu={cpu} mem={mem}");
```

The Criterion harness in `contracts/lumenflow/benches/benchmark.rs` runs each
hot path inside a fresh `Env` and reports wall-clock timings.  To additionally
measure the deterministic instruction budget for a hot path, run the
instruction-budget benchmark with the `SOROBAN_TEST_BUDGET` environment
variable enabled:

```bash
SOROBAN_TEST_BUDGET=1 cargo bench --manifest-path contracts/lumenflow/Cargo.toml -- instruction_budget
```

This prints the CPU instruction and memory byte cost per benchmark alongside
the Criterion timing output.  Use these numbers when you need to confirm a
change stays within the network budgets, or when comparing the relative cost of
two implementations on a machine-independent basis.

### Interpreting Criterion output

Criterion outputs results in this form:

```
process_payment_with_signature
                        time:   [12.345 µs 12.567 µs 12.789 µs]
                        change: [−0.23% +0.42% +1.07%] (p = 0.38 > 0.05)
                        No change in performance detected.
```

- The three numbers in `time` are the **lower bound, mean, and upper bound** of
  the confidence interval for the measured runtime.  The mean is the value
  compared against the baseline.
- The three numbers in `change` are the confidence interval of the change
  relative to the saved baseline.
- The **p-value** indicates statistical significance.  A change is only
  considered real when `p < 0.05`; when `p > 0.05` Criterion reports
  "No change in performance detected."
- A **positive change > 10 %** with `p < 0.05` is treated as a regression.
- A **negative change** is an improvement.

### Optimisation targets

Benchmark results can highlight:

- **Signature verification** — the single largest CPU cost in `process_payment_with_signature`.
- **Storage index scanning** — grows linearly with the number of payments per merchant.
- **Batch payment** — dominated by per-item signature verification.
- **Cleanup iteration** — cost scales with merchant count × payment count.

---

## Benchmark harness

The harness is in `contracts/lumenflow/benches/benchmark.rs`.  It uses an
in-memory Soroban test environment (`Env::default()` + `mock_all_auths()`) so
that results are deterministic and reproducible without a live network.

### `benchmark_process_payment`

Exercises the full `process_payment_with_signature` path:

1. Merchant nonce validation (`get_merchant_nonce`)
2. Rate-limit counter check and increment
3. Payload construction (network ID + contract address + nonce + order_id + amount)
4. Ed25519 signature verification (dominant CPU cost)
5. Platform fee calculation
6. Token transfer (payer → merchant)
7. Payment record write + merchant and payer index appends
8. Merchant stats update
9. Global stats update
10. Suspicious-activity threshold check
11. Event emission

### `benchmark_query_history`

Pre-loads 20 payment records then exercises `get_merchant_payment_history`:

1. Merchant payment index read
2. 20 individual payment record reads
3. Filter pass (no filter — full pass)
4. `sort_unstable_by` over native `Vec`
5. Cursor-based pagination slice
6. Result construction

### `benchmark_cleanup`

Pre-loads 10 payments then advances time past the cleanup window before exercising
`cleanup_expired_payments`:

1. Merchant list read
2. Per-merchant payment index read
3. Per-payment age check
4. Storage removal for expired records

### `benchmark_batch_payment`

Creates a 10-item batch and exercises the full batch path for each item:

1. Rate-limit check and increment per merchant
2. Token-allow check
3. Ed25519 verification
4. Token transfer
5. Payment storage write + index updates
6. Stats updates

### `benchmark_create_escrow`

Exercises `create_escrow`:

1. Token-allow check
2. Merchant active check
3. Token transfer (payer → contract address)
4. Escrow record write

### `benchmark_release_escrow`

Exercises `release_escrow` after `unlock_at` has passed:

1. Escrow record read
2. Status and timestamp checks
3. Escrow status update write
4. Token transfer (contract → merchant)

---

## Notes

This harness measures in-memory timings.  Soroban's on-chain instruction-unit
(CPU + memory) costs may differ from wall-clock time, but the relative ordering
of hot-path costs is stable and useful for prioritising optimisations.

For reproducible comparisons, always run benchmarks on the same machine and
avoid background load.  Use `--baseline` to compare across branches.

---

## Benchmark Regression CI

The `benchmark-regression` job in `.github/workflows/ci.yml` runs automatically
on every pull request and gates merges that would introduce a performance
regression.

### Baseline file

The baseline is stored in:

```
contracts/lumenflow/benches/benchmark_baseline.json
```

It records the expected mean execution time (in nanoseconds) and the regression
threshold for each tracked benchmark:

```json
{
  "version": 1,
  "updated_at": "2026-10-20",
  "benchmarks": {
    "process_payment_with_signature": { "mean_ns": 45000, "threshold_percent": 10 },
    "merchant_payment_history_query": { "mean_ns": 12000, "threshold_percent": 10 },
    "cleanup_expired_payments":       { "mean_ns": 8000,  "threshold_percent": 10 }
  }
}
```

#### Schema

| Field | Type | Description |
|-------|------|-------------|
| `version` | integer | Schema version. Currently `1`. |
| `updated_at` | string | ISO date (`YYYY-MM-DD`) of the last baseline update. |
| `benchmarks` | object | Map of benchmark name → baseline entry. |
| `benchmarks.<name>.mean_ns` | integer | Expected mean execution time in nanoseconds. |
| `benchmarks.<name>.threshold_percent` | number | Allowed regression percentage above `mean_ns` before CI fails. |

The benchmark names in `benchmarks` must match the names Criterion prints
(e.g. `process_payment_with_signature`, `merchant_payment_history_query`,
`cleanup_expired_payments`).

### How the CI check works

1. The `benchmark-regression` job checks out the PR branch and installs the
   pinned Rust toolchain (1.87.0).
2. It runs `./scripts/check-benchmark-regression.sh`, which:
   - Executes `cargo bench --manifest-path contracts/lumenflow/Cargo.toml`.
   - Parses Criterion's stdout for each benchmark's mean time.
   - Converts the measured value to nanoseconds.
   - Compares it to `baseline_mean × (1 + threshold_percent / 100)`.
   - Prints a summary table to stdout and writes a markdown report to
     `benchmark-results.md`.
   - Exits with code 1 if **any** benchmark exceeds its allowed maximum.
3. Regardless of the script's exit code, the `Post benchmark results as PR comment`
   step reads `benchmark-results.md` and posts (or updates) a PR comment with
   the full result table, making it easy to review at a glance.
4. If the script exited non-zero the job fails and the PR check is marked as
   failing, blocking merge until the regression is addressed.

### Regression threshold

The threshold is **10%** above the recorded baseline mean.  For example, if
`process_payment_with_signature` has a baseline of 45,000 ns, any measurement
above 49,500 ns causes a failure.

The threshold is configurable per benchmark inside `benchmark_baseline.json` by
adjusting `threshold_percent`.

### Updating the baseline

When an intentional performance change is made (e.g., an optimisation that
genuinely improves hot-path speed), update the baseline to reflect the new
measurements:

```bash
./scripts/update-benchmark-baseline.sh
```

The script:
1. Runs `cargo bench` on the local machine.
2. Parses the output and replaces each `mean_ns` in
   `contracts/lumenflow/benches/benchmark_baseline.json` with the new value.
3. Updates `updated_at` to today's date.

After running the script, review the diff and commit the updated file alongside
the change that caused the improvement:

```bash
git diff contracts/lumenflow/benches/benchmark_baseline.json
git add contracts/lumenflow/benches/benchmark_baseline.json
git commit -m "perf: update benchmark baseline after <description>"
```

> **Important:** never update the baseline to paper over a regression.
> Only update it when the change represents a genuine improvement or a
> deliberate architectural trade-off that has been reviewed by the team.

### Triggering the CI benchmark job manually

The `benchmark-regression` job runs automatically on pull requests, but you can
also trigger it on demand:

**From the terminal (GitHub CLI):**

```bash
# Trigger the CI workflow on your current branch
gh workflow run ci.yml --ref "$(git rev-parse --abbrev-ref HEAD)"

# Watch the run and follow the benchmark-regression job
gh run watch
```

**From the GitHub Actions UI:**

1. Open the repository's **Actions** tab and select the **CI** workflow.
2. Click **Run workflow**, choose your branch, and confirm.
3. Once the run starts, open the `benchmark-regression` job to see the live
   output and the posted PR comment.

**Re-running an existing job:**

If a previous run already exists for your branch, open it in the **Actions**
tab, click **Re-run jobs → Re-run failed jobs** (or **Re-run all jobs**), and
select the `benchmark-regression` job.  This is useful after updating the
baseline or after a flaky runner.

---

## Load Test Baseline (k6 concurrent batch payments)

In addition to the in-memory Criterion benchmarks above, `scripts/load-test.sh`
runs a k6-based network load test against a deployed contract (see
`.github/workflows/load-test.yml`). The `concurrent_batch_payments` scenario
(added in Issue #1084) simulates `BATCH_CLIENTS` (default: 10) concurrent
clients, each submitting a single `batch_payment` call containing
`BATCH_ITEMS` (default: 10) items.

**Recorded baseline (testnet, 10 clients x 10 items):**

| Metric | Baseline |
|--------|---------:|
| P95 latency | 1200 ms |
| Throughput | ~8 payments/sec |
| Error rate | < 1% |

**Regression gate:** CI fails the load test if the measured P95 latency for
the `concurrent_batch_payments` scenario exceeds the baseline by more than
**20%** (i.e. > 1440 ms). This is enforced via the `BASELINE_P95_MS` env var
and a k6 threshold on the `lumenflow_batch_payment_duration` metric, and is
reported alongside throughput and error rate in the load test JSON output
and CI job summary.

To re-baseline after an intentional performance change, update
`BASELINE_P95_MS` in `.github/workflows/load-test.yml` and the table above
to the new measured value.