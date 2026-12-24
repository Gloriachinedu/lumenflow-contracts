# ADR 0001: Stellar Turret-Based Off-Chain Computation for Batch Payment Pre-Flight Validation

- **Status:** Proposed
- **Date:** 2025-01-01
- **Deciders:** Product, Engineering
- **Related Issue:** #1658 — [Product] Add Stellar Turret integration option for off-chain computation

## Context

Large batch payment payloads (hundreds to thousands of recipients) require pre-flight validation before submission: verifying destination accounts exist and are funded, checking asset trustlines and issuer authorization, enforcing per-recipient and aggregate limits, and detecting duplicate or malformed entries. Some of these checks — particularly complex fee calculations and eligibility rules — are expensive or impractical to perform on-chain within a single transaction's resource budget.

Stellar Turrets are off-chain, verifiable computation services that execute signed functions and return results that can be attested on-chain. They offer a way to offload expensive validation logic from the client and the ledger.

We need to decide whether batch payment pre-flight validation should be performed:

1. **On-chain** (via a Soroban contract or transaction simulation), or
2. **Off-chain via Stellar Turrets**, or
3. **A hybrid**, with Turret integration as an optional enhancement.

## Decision Drivers

- **Cost:** Ledger fees and resource limits for on-chain validation vs. Turret hosting/operational costs.
- **Latency:** Round-trip time for pre-flight checks in interactive and automated flows.
- **Trust assumptions:** Who runs the Turret, and how results are verified.
- **Failure modes:** Behavior when the Turret is unavailable, slow, or returns invalid results.
- **Complexity:** Engineering effort to build, test, and operate each approach.
- **Backwards compatibility:** Existing SDK behavior must not regress for users who do not configure a Turret.

## Options Considered

### Option A: On-Chain Computation Only

Perform all pre-flight validation via a Soroban contract or client-side simulation against ledger state.

**Pros:**
- Single source of truth; results are inherently consistent with ledger state.
- No external dependency or additional trust assumptions.
- No operational overhead for hosting a service.

**Cons:**
- Complex fee calculations and eligibility rules can exceed per-transaction resource budgets for large batches.
- Simulation costs (CPU/memory) scale with batch size and can be significant.
- Iterating on validation rules requires contract upgrades and redeployment.
- Client-side simulation duplicates logic and can drift from on-chain rules.

### Option B: Stellar Turret Off-Chain Computation

Delegate validation to a Turret function that receives the batch payload, performs expensive checks off-chain, and returns a signed result.

**Pros:**
- Offloads expensive computation; no ledger resource budget constraints.
- Faster iteration on validation rules without contract upgrades.
- Can aggregate external data (e.g., eligibility lists) not available on-chain.
- Results can be attested on-chain for auditability.

**Cons:**
- Introduces an external dependency and a new trust assumption (the Turret operator).
- Requires signature verification to ensure result integrity.
- Availability and latency depend on the Turret service.
- Operational cost to host and monitor the Turret.

### Option C: Hybrid — Optional Turret with Local/On-Chain Fallback

Use a Turret when configured, and fall back to local client-side validation and/or on-chain simulation otherwise.

**Pros:**
- Preserves existing behavior for users who do not opt in.
- Enables off-chain computation for large batches where it adds the most value.
- Graceful degradation when the Turret is unavailable.
- Allows incremental rollout and A/B evaluation.

**Cons:**
- More code paths to test and maintain.
- Requires clear semantics for when the Turret is authoritative vs. advisory.

## Evaluation

| Criterion | On-Chain Only | Turret Only | Hybrid (Optional Turret) |
|---|---|---|---|
| Cost | High for large batches (resource fees) | Turret hosting cost; low per-request ledger cost | Low for small batches; Turret cost only when opted in |
| Latency | Simulation round-trip; scales with batch size | Network round-trip to Turret | Local fast path; Turret only when configured |
| Trust | Trustless (ledger state) | Trusts Turret operator; mitigated by signatures | Trustless by default; opt-in trust when configured |
| Failure Modes | Deterministic; fails on resource exhaustion | Turret outage blocks validation | Falls back to local/on-chain on Turret failure |
| Complexity | Medium (contract + simulation) | Medium-High (service + signing) | High (both paths) |
| Iteration Speed | Slow (contract upgrades) | Fast | Fast when Turret enabled |

## Decision

Adopt **Option C: Hybrid — Optional Turret with Local/On-Chain Fallback**.

- The SDK's `validateBatchPayment` will call a configured Turret endpoint when one is provided.
- When no Turret is configured, or when the Turret call fails or times out, the SDK falls back to local client-side validation and/or on-chain simulation.
- Turret results are treated as advisory pre-flight checks; final authority remains with the ledger at submission time.
- Turret responses must be signed, and the SDK verifies signatures before trusting results.
- Turret integration is opt-in and disabled by default to preserve existing behavior and trust assumptions.

## Consequences

**Positive:**
- Large batch payments can leverage off-chain computation without forcing all users onto a Turret.
- Existing users see no behavioral change.
- Validation rules can evolve quickly on the Turret side.

**Negative:**
- Additional code paths and configuration surface in the SDK.
- Documentation must clearly explain trust assumptions and fallback behavior.
- Requires a prototype Turret function and signature verification logic.

**Neutral:**
- Turret adoption is expected to grow incrementally as operators deploy trusted instances.

## Implementation Notes

- Prototype a Turret function that validates a batch payment payload (recipient existence, trustlines, limits, duplicates, fee estimates).
- Add `validateBatchPayment` Turret integration in the SDK, gated by configuration.
- Document the architecture and fallback behavior in `docs/ARCHITECTURE.md`.
- Add tests covering: Turret configured and healthy, Turret configured and failing (fallback), Turret not configured (local path), and invalid Turret signature (reject and fall back).

## References

- Issue #1658 — [Product] Add Stellar Turret integration option for off-chain computation
- Stellar Turrets documentation
- `docs/ARCHITECTURE.md`