#!/usr/bin/env bash
# scripts/verify-rollback.sh — Verify that a canary rollback completed successfully.
#
# Usage:
#   NETWORK=<local|testnet|mainnet> \
#   STABLE_CONTRACT_ID=<contract-id> \
#   ./scripts/verify-rollback.sh
#
# Description:
#   After rollback-canary.sh restores the previous stable contract ID, this
#   script verifies that the rollback is effective by:
#     1. Confirming the canonical contract ID file points to the stable contract
#     2. Confirming the canary contract ID file is empty (canary decommissioned)
#     3. Running the smoke test against the stable contract
#     4. Confirming the stable contract is not paused
#
# Exit codes:
#   0 — rollback verified; stable contract is healthy
#   1 — one or more verification steps failed
#
# Environment variables:
#   NETWORK              — Stellar network: local | testnet | mainnet  (default: testnet)
#   STABLE_CONTRACT_ID   — Required: the expected stable contract ID to verify against
#   ADMIN_KEY            — Admin secret key (for smoke test)
#   MERCHANT_KEY         — Merchant secret key (for smoke test)
#   PAYER_KEY            — Payer secret key (for smoke test)
#   TOKEN_ADDRESS        — SAC token address (for smoke test)
#   ADMIN_ADDRESS        — Admin public address
#   MERCHANT_ADDRESS     — Merchant public address
#   PAYER_ADDRESS        — Payer public address
#   SKIP_SMOKE           — Set to "true" to skip the smoke test (dry-run mode)
#   SMOKE_TIMEOUT_SECONDS — Max time to wait for smoke tests (default: 300 = 5 min)
#   PAGE_ONCALL          — Set to "false" to disable on-call paging on failure (default: true)
#   ONCALL_WEBHOOK_URL   — Webhook URL used to page the on-call team
#   ONCALL_PAGE_CMD      — Optional custom command invoked to page on-call
#   ROLLBACK_GATE        — Set to "true" when invoked automatically by rollback scripts
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKSPACE_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

NETWORK="${NETWORK:-testnet}"
SKIP_SMOKE="${SKIP_SMOKE:-false}"
SMOKE_TIMEOUT_SECONDS="${SMOKE_TIMEOUT_SECONDS:-300}"
PAGE_ONCALL="${PAGE_ONCALL:-true}"
ROLLBACK_GATE="${ROLLBACK_GATE:-false}"
=======

# Colour output helpers (no-op when not in a terminal)
red()    { printf '\033[0;31m%s\033[0m\n' "$*"; }
green()  { printf '\033[0;32m%s\033[0m\n' "$*"; }
yellow() { printf '\033[0;33m%s\033[0m\n' "$*"; }

PASS=0
FAIL=0

step_pass() { green "  ✅ $*"; PASS=$((PASS + 1)); }
step_fail() { red   "  ❌ $*"; FAIL=$((FAIL + 1)); }
step_warn() { yellow "  ⚠️  $*"; }

# Page the on-call team immediately when a rollback verification fails.
page_oncall() {
  local reason="$1"

  if [[ "$PAGE_ONCALL" != "true" ]]; then
    yellow "  ⚠️  On-call paging disabled (PAGE_ONCALL=$PAGE_ONCALL)"
    return 0
  fi

  red "  🚨 PAGING ON-CALL TEAM: $reason"

  if [[ -n "${ONCALL_PAGE_CMD:-}" ]]; then
    if bash -c "$ONCALL_PAGE_CMD" <<<"$reason"; then
      green "  ✅ On-call paged via ONCALL_PAGE_CMD"
    else
      red "  ❌ ONCALL_PAGE_CMD failed — page on-call manually!"
    fi
    return 0
  fi

  if [[ -n "${ONCALL_WEBHOOK_URL:-}" ]]; then
    local payload
    payload="$(printf '{"text":"🚨 ROLLBACK VERIFICATION FAILED (%s/%s): %s"}' \
      "$NETWORK" "$STABLE_CONTRACT_ID" "$reason")"
    if command -v curl &> /dev/null; then
      if curl -fsS -X POST -H 'Content-Type: application/json' \
          -d "$payload" "$ONCALL_WEBHOOK_URL" > /dev/null; then
        green "  ✅ On-call paged via webhook"
      else
        red "  ❌ Webhook page failed — page on-call manually!"
      fi
    else
      red "  ❌ curl not found — cannot send webhook page; page on-call manually!"
    fi
    return 0
  fi

  yellow "  ⚠️  No ONCALL_WEBHOOK_URL or ONCALL_PAGE_CMD configured — page on-call manually!"
}
=======

echo ""
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo "  LumenFlow Rollback Verification"
echo "  Network: $NETWORK"
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo ""

# Require STABLE_CONTRACT_ID
if [[ -z "${STABLE_CONTRACT_ID:-}" ]]; then
  red "ERROR: STABLE_CONTRACT_ID must be set"
  red "       This is the contract ID that should be active after the rollback."
  exit 1
fi

# ── Step 1: Canonical ID file points to stable contract ──────────────────────

case "$NETWORK" in
  mainnet) CONTRACT_ID_FILE="$WORKSPACE_ROOT/mainnet-contract-id.txt" ;;
  local)   CONTRACT_ID_FILE="$WORKSPACE_ROOT/local-contract-id.txt" ;;
  *)       CONTRACT_ID_FILE="$WORKSPACE_ROOT/testnet-contract-id.txt" ;;
esac

echo "[1/4] Verifying canonical contract ID file..."

if [[ ! -f "$CONTRACT_ID_FILE" ]]; then
  step_fail "Contract ID file not found: $CONTRACT_ID_FILE"
else
  ACTIVE_ID="$(cat "$CONTRACT_ID_FILE")"
  ACTIVE_ID="${ACTIVE_ID//[$'\r\n']/}"

  if [[ "$ACTIVE_ID" == "$STABLE_CONTRACT_ID" ]]; then
    step_pass "Canonical ID file points to stable contract: $ACTIVE_ID"
  else
    step_fail "Canonical ID file contains '$ACTIVE_ID', expected '$STABLE_CONTRACT_ID'"
  fi
fi

# ── Step 2: Canary ID file is empty ──────────────────────────────────────────

CANARY_ID_FILE="$WORKSPACE_ROOT/canary-contract-id.txt"

echo ""
echo "[2/4] Verifying canary contract ID file is cleared..."

if [[ ! -f "$CANARY_ID_FILE" ]]; then
  step_pass "canary-contract-id.txt does not exist (canary slot clear)"
else
  CANARY_ID="$(cat "$CANARY_ID_FILE")"
  CANARY_ID="${CANARY_ID//[$'\r\n']/}"
  if [[ -z "$CANARY_ID" ]]; then
    step_pass "canary-contract-id.txt is empty (canary slot cleared)"
  else
    step_fail "canary-contract-id.txt still contains '$CANARY_ID' — rollback may be incomplete"
  fi
fi

# ── Step 3: Stable contract is not paused ────────────────────────────────────

echo ""
echo "[3/4] Verifying stable contract is not paused..."

if command -v stellar &> /dev/null; then
  EXTRA_ARGS=()
  [[ -n "${RPC_URL:-}" ]] && EXTRA_ARGS+=(--rpc-url "$RPC_URL")
  [[ -n "${NETWORK_PASSPHRASE:-}" ]] && EXTRA_ARGS+=(--network-passphrase "$NETWORK_PASSPHRASE")

  # get_contract_version is a read-only call that fails if the contract is paused
  # (the pause mechanism rejects all invocations). We use it as a liveness probe.
  if stellar contract invoke \
      --id "$STABLE_CONTRACT_ID" \
      --network "$NETWORK" \
      "${EXTRA_ARGS[@]}" \
      --source-account "${SOURCE_ACCOUNT:-}" \
      -- get_contract_version 2>&1 | grep -qv "ContractPaused"; then
    step_pass "Stable contract responds to get_contract_version (not paused)"
  else
    step_fail "Stable contract may be paused — manual intervention required"
  fi
else
  step_warn "stellar CLI not found — skipping liveness probe (install stellar CLI to enable)"
fi

# ── Step 4: Smoke test against stable contract ───────────────────────────────

echo ""
echo "[4/4] Running smoke test against stable contract..."

if [[ "$SKIP_SMOKE" == "true" ]]; then
  step_warn "SKIP_SMOKE=true — smoke test skipped"
elif [[ ! -f "$WORKSPACE_ROOT/scripts/smoke_test.sh" ]]; then
  step_warn "scripts/smoke_test.sh not found — smoke test skipped"
else
  # Validate required smoke test variables
  SMOKE_REQUIRED_VARS=(
    "ADMIN_KEY" "MERCHANT_KEY" "PAYER_KEY" "TOKEN_ADDRESS"
    "ADMIN_ADDRESS" "MERCHANT_ADDRESS" "PAYER_ADDRESS"
  )

  MISSING_VARS=()
  for v in "${SMOKE_REQUIRED_VARS[@]}"; do
    [[ -z "${!v:-}" ]] && MISSING_VARS+=("$v")
  done

  if [[ "${#MISSING_VARS[@]}" -gt 0 ]]; then
    step_warn "Smoke test variables not set: ${MISSING_VARS[*]} — skipping smoke test"
    step_warn "Set these variables or pass SKIP_SMOKE=true to suppress this warning"
  else
    export CONTRACT_ID="$STABLE_CONTRACT_ID"
    export NETWORK

    mkdir -p "$WORKSPACE_ROOT/rollback-verify-results"
    SMOKE_LOG="$WORKSPACE_ROOT/rollback-verify-results/smoke-$(date +%Y%m%d-%H%M%S).log"

    SMOKE_STATUS=0
    if command -v timeout &> /dev/null; then
      timeout "${SMOKE_TIMEOUT_SECONDS}s" \
        bash "$WORKSPACE_ROOT/scripts/smoke_test.sh" 2>&1 | tee "$SMOKE_LOG" || SMOKE_STATUS=$?
    else
      bash "$WORKSPACE_ROOT/scripts/smoke_test.sh" 2>&1 | tee "$SMOKE_LOG" || SMOKE_STATUS=$?
    fi

    if [[ "$SMOKE_STATUS" -eq 0 ]]; then
      step_pass "Smoke test passed against stable contract $STABLE_CONTRACT_ID"
      echo "       Log: $SMOKE_LOG"
    elif [[ "$SMOKE_STATUS" -eq 124 ]]; then
      step_fail "Smoke test TIMED OUT after ${SMOKE_TIMEOUT_SECONDS}s against stable contract $STABLE_CONTRACT_ID"
      echo "       Log: $SMOKE_LOG"
      page_oncall "Smoke test timed out after ${SMOKE_TIMEOUT_SECONDS}s (network=$NETWORK, contract=$STABLE_CONTRACT_ID)"
    else
      step_fail "Smoke test FAILED against stable contract $STABLE_CONTRACT_ID"
      echo "       Log: $SMOKE_LOG"
      echo "       Review the log above for the failing step."
      page_oncall "Smoke test failed (exit=$SMOKE_STATUS, network=$NETWORK, contract=$STABLE_CONTRACT_ID)"
    fi
=======
  fi
fi

# ── Summary ───────────────────────────────────────────────────────────────────

echo ""
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo "  Rollback Verification Summary"
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo ""

if [[ "$FAIL" -eq 0 ]]; then
  green "✅ All $PASS checks passed — rollback is verified."
  echo ""
  echo "  Stable contract : $STABLE_CONTRACT_ID"
  echo "  Network         : $NETWORK"
  echo ""
  exit 0
else
  red "❌ $FAIL check(s) FAILED ($PASS passed)."
  echo ""
  echo "  Stable contract : $STABLE_CONTRACT_ID"
  echo "  Network         : $NETWORK"
  echo ""
  if [[ "$ROLLBACK_GATE" == "true" ]]; then
    red "  ROLLBACK CONSIDERED FAILED — smoke tests did not pass within ${SMOKE_TIMEOUT_SECONDS}s."
    echo ""
  fi
  page_oncall "Rollback verification failed with $FAIL failed check(s) (network=$NETWORK, contract=$STABLE_CONTRACT_ID)"
  echo ""
=======
  echo "  Recommended actions:"
  echo "  1. Review the failures above."
  echo "  2. Check the canonical contract ID file: $CONTRACT_ID_FILE"
  echo "  3. If the contract is paused, unpause with:"
  echo "     stellar contract invoke --id $STABLE_CONTRACT_ID \\"
  echo "       --network $NETWORK -- unpause_contract --admin <ADMIN_ADDRESS>"
  echo "  4. See docs/runbooks/incident-response-runbook.md for escalation steps."
  echo ""
  exit 1
fi
