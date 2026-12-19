#!/usr/bin/env bash
# scripts/check-benchmark-regression.sh
#
# Runs cargo bench for the lumenflow contract, compares each measured result
# against the baseline in contracts/lumenflow/benches/benchmark_baseline.json,
# and fails with exit code 1 if any benchmark exceeds
#   baseline_mean × (1 + threshold_percent / 100).
#
# It then builds the release WASM binary and checks its size against the budget
# in wasm-size-history.json (`limit_bytes`, `hard_limit_bytes`) and against
# `pr_increase_threshold_bytes` relative to the most recent recorded entry
# (issue #1715). Set SKIP_WASM_SIZE=1 to run only the benchmarks.
#
# Outputs:
#   • A summary table to stdout.
#   • A markdown-formatted comment block to benchmark-results.md (suitable for
#     posting as a PR comment via actions/github-script).
#
# Usage:
#   ./scripts/check-benchmark-regression.sh
#
# Requirements:
#   • cargo (Rust toolchain)
#   • jq  ≥ 1.6
#   • python3 or awk for arithmetic (uses awk for portability)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
BASELINE_FILE="${REPO_ROOT}/contracts/lumenflow/benches/benchmark_baseline.json"
BENCH_OUTPUT_FILE="${REPO_ROOT}/bench_raw_output.txt"
RESULTS_MD="${REPO_ROOT}/benchmark-results.md"

# ── Validate prerequisites ─────────────────────────────────────────────────

if ! command -v jq &>/dev/null; then
  echo "ERROR: jq is required but not found. Install it with: apt-get install jq" >&2
  exit 1
fi

if [[ ! -f "${BASELINE_FILE}" ]]; then
  echo "ERROR: baseline file not found at ${BASELINE_FILE}" >&2
  exit 1
fi

# ── Run benchmarks ─────────────────────────────────────────────────────────

echo "==> Running cargo bench (this may take a few minutes)…"
cargo bench \
  --manifest-path "${REPO_ROOT}/contracts/lumenflow/Cargo.toml" \
  2>&1 | tee "${BENCH_OUTPUT_FILE}"

echo ""
echo "==> Comparing results against baseline…"
echo ""

# ── Parse and compare ──────────────────────────────────────────────────────
#
# Criterion outputs lines like:
#   process_payment_with_signature
#                   time:   [44.321 µs 45.123 µs 45.987 µs]
#
# We extract the middle value (mean) from each "time:" line and look up the
# benchmark name from the preceding identifier line.
#
# Supported time units: ns, µs (us), ms, s.

OVERALL_STATUS=0
RESULT_ROWS=()

# Read baseline entries.
BENCH_NAMES=$(jq -r '.benchmarks | keys[]' "${BASELINE_FILE}")

for bench_name in ${BENCH_NAMES}; do
  baseline_mean=$(jq -r ".benchmarks[\"${bench_name}\"].mean_ns" "${BASELINE_FILE}")
  threshold=$(jq -r ".benchmarks[\"${bench_name}\"].threshold_percent" "${BASELINE_FILE}")

  # Look for the criterion output block for this benchmark name.
  # The "time:" line immediately follows the benchmark name.
  # Extract the mean (middle value) from:  [lower mean upper]
  time_line=$(grep -A5 "^${bench_name}$" "${BENCH_OUTPUT_FILE}" 2>/dev/null \
              | grep "time:" | head -1 || true)

  if [[ -z "${time_line}" ]]; then
    echo "  WARNING: No criterion output found for '${bench_name}'. Skipping." >&2
    RESULT_ROWS+=("| ${bench_name} | ${baseline_mean} ns | N/A | ⚠️ not found | — |")
    continue
  fi

  # Extract the three bracketed numbers (criterion outputs lower, mean, upper).
  # Example: "  time:   [44.321 µs 45.123 µs 45.987 µs]"
  # We want the second number (mean).
  raw_mean=$(echo "${time_line}" | grep -oP '\[\K[^\]]+' | head -1 | awk '{print $3, $4}')
  raw_value=$(echo "${raw_mean}" | awk '{print $1}')
  raw_unit=$(echo "${raw_mean}"  | awk '{print $2}')

  # Convert to nanoseconds.
  case "${raw_unit}" in
    ns)          measured_ns=$(awk "BEGIN{printf \"%.0f\", ${raw_value}}") ;;
    "µs"|us)     measured_ns=$(awk "BEGIN{printf \"%.0f\", ${raw_value} * 1000}") ;;
    ms)          measured_ns=$(awk "BEGIN{printf \"%.0f\", ${raw_value} * 1000000}") ;;
    s)           measured_ns=$(awk "BEGIN{printf \"%.0f\", ${raw_value} * 1000000000}") ;;
    *)
      echo "  WARNING: Unknown time unit '${raw_unit}' for '${bench_name}'. Skipping." >&2
      RESULT_ROWS+=("| ${bench_name} | ${baseline_mean} ns | N/A | ⚠️ unknown unit | — |")
      continue
      ;;
  esac

  # Compute maximum allowed ns.
  max_ns=$(awk "BEGIN{printf \"%.0f\", ${baseline_mean} * (1 + ${threshold} / 100)}")

  # Compute percent change vs baseline.
  pct_change=$(awk "BEGIN{printf \"%+.1f\", (${measured_ns} - ${baseline_mean}) / ${baseline_mean} * 100}")

  if [[ "${measured_ns}" -gt "${max_ns}" ]]; then
    status="❌ REGRESSION"
    OVERALL_STATUS=1
  elif [[ "${measured_ns}" -lt "${baseline_mean}" ]]; then
    status="✅ improved"
  else
    status="✅ ok"
  fi

  echo "  ${bench_name}: ${measured_ns} ns (baseline ${baseline_mean} ns, limit ${max_ns} ns) → ${pct_change}% — ${status}"
  RESULT_ROWS+=("| \`${bench_name}\` | ${baseline_mean} ns | ${measured_ns} ns | ${pct_change}% | ${status} |")
done

# ── WASM binary size (issue #1715) ─────────────────────────────────────────

WASM_HISTORY_FILE="${REPO_ROOT}/wasm-size-history.json"
WASM_ARTIFACT="${REPO_ROOT}/target/wasm32-unknown-unknown/release/lumenflow.wasm"
WASM_STATUS="— skipped"
WASM_SIZE_BYTES=""
WASM_BUDGET=""
WASM_DELTA=""

check_wasm_size() {
  if [[ "${SKIP_WASM_SIZE:-0}" == "1" ]]; then
    echo "  SKIP_WASM_SIZE=1 — skipping the WASM size check."
    return
  fi

  if [[ ! -f "${WASM_HISTORY_FILE}" ]]; then
    echo "  WARNING: ${WASM_HISTORY_FILE} not found. Skipping the WASM size check." >&2
    return
  fi

  echo "==> Building release WASM binary…"
  cargo build \
    --manifest-path "${REPO_ROOT}/contracts/lumenflow/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --release \
    --package lumenflow > /dev/null

  if [[ ! -f "${WASM_ARTIFACT}" ]]; then
    echo "ERROR: WASM artifact not found at ${WASM_ARTIFACT}" >&2
    OVERALL_STATUS=1
    WASM_STATUS="❌ artifact missing"
    return
  fi

  WASM_SIZE_BYTES=$(wc -c < "${WASM_ARTIFACT}" | tr -d ' ')
  WASM_BUDGET=$(jq -r '.limit_bytes' "${WASM_HISTORY_FILE}")
  local hard_limit
  hard_limit=$(jq -r '.hard_limit_bytes' "${WASM_HISTORY_FILE}")
  local increase_threshold
  increase_threshold=$(jq -r '.pr_increase_threshold_bytes' "${WASM_HISTORY_FILE}")
  local last_size
  last_size=$(jq -r '.entries[-1].size_bytes' "${WASM_HISTORY_FILE}")

  WASM_DELTA=$(awk "BEGIN{printf \"%+d\", ${WASM_SIZE_BYTES} - ${last_size}}")

  echo "  WASM size: ${WASM_SIZE_BYTES} bytes (budget ${WASM_BUDGET}, hard limit ${hard_limit}, recorded ${last_size}, delta ${WASM_DELTA})"

  if [[ "${WASM_SIZE_BYTES}" -gt "${hard_limit}" ]]; then
    echo "  ❌ ${WASM_SIZE_BYTES} bytes exceeds the hard limit of ${hard_limit} bytes (wasm-size-history.json)." >&2
    WASM_STATUS="❌ above hard limit"
    OVERALL_STATUS=1
  elif [[ "${WASM_SIZE_BYTES}" -gt "${WASM_BUDGET}" ]]; then
    echo "  ❌ ${WASM_SIZE_BYTES} bytes exceeds the budget of ${WASM_BUDGET} bytes (wasm-size-history.json)." >&2
    echo "     Reduce the binary, or raise the budget deliberately with a note in wasm-size-history.json." >&2
    WASM_STATUS="❌ above budget"
    OVERALL_STATUS=1
  elif [[ "${WASM_DELTA#+}" -gt "${increase_threshold}" && "${WASM_DELTA}" != -* ]]; then
    echo "  ❌ The binary grew by ${WASM_DELTA} bytes, more than the ${increase_threshold} byte threshold." >&2
    WASM_STATUS="❌ grew ${WASM_DELTA} bytes"
    OVERALL_STATUS=1
  else
    WASM_STATUS="✅ within budget"
  fi
}

check_wasm_size

# ── Write markdown results file ────────────────────────────────────────────

UPDATED_AT=$(jq -r '.updated_at' "${BASELINE_FILE}")
RUN_DATE=$(date -u +"%Y-%m-%d %H:%M UTC")

{
  echo "## Benchmark Regression Report"
  echo ""
  echo "> Generated: ${RUN_DATE}"
  echo "> Baseline version: \`${UPDATED_AT}\` — \`contracts/lumenflow/benches/benchmark_baseline.json\`"
  echo "> Regression threshold: **10%** above baseline mean"
  echo ""
  if [[ "${OVERALL_STATUS}" -eq 0 ]]; then
    echo "**Result: ✅ No regressions detected.**"
  else
    echo "**Result: ❌ One or more benchmarks exceeded the regression threshold.**"
  fi
  echo ""
  echo "| Benchmark | Baseline | Measured | Change | Status |"
  echo "|-----------|----------|----------|--------|--------|"
  for row in "${RESULT_ROWS[@]}"; do
    echo "${row}"
  done
  echo ""
  echo "To update the baseline after an intentional performance change, run:"
  echo "\`\`\`bash"
  echo "./scripts/update-benchmark-baseline.sh"
  echo "\`\`\`"
  echo ""
  echo "### WASM binary size"
  echo ""
  if [[ -n "${WASM_SIZE_BYTES}" ]]; then
    echo "| Metric | Value |"
    echo "|--------|-------|"
    echo "| Measured size | ${WASM_SIZE_BYTES} bytes |"
    echo "| Budget | ${WASM_BUDGET} bytes |"
    echo "| Change vs. last recorded build | ${WASM_DELTA} bytes |"
    echo "| Status | ${WASM_STATUS} |"
    echo ""
    echo "Budgets live in \`wasm-size-history.json\`."
  else
    echo "${WASM_STATUS}."
  fi
} > "${RESULTS_MD}"

echo ""
echo "==> Results written to ${RESULTS_MD}"
echo ""

# ── Final summary ──────────────────────────────────────────────────────────

if [[ "${OVERALL_STATUS}" -ne 0 ]]; then
  echo "FAIL: A benchmark regressed beyond the ${threshold}% threshold, or the WASM binary is over budget." >&2
  echo "      Review ${RESULTS_MD} for details." >&2
  exit 1
else
  echo "PASS: All benchmarks within acceptable range and the WASM binary is within budget."
fi
