# ADR-010: Layer-2 Settlement Design for Off-Chain Payment Channels

| Field | Value |
| --- | --- |
| **Title** | Layer-2 Settlement Design for Off-Chain Payment Channels |
| **Status** | Proposed |
| **Date** | 2025-01-15 |
| **Deciders** | Maintainers (pending review — requires approval by two maintainers) |
| **Related** | Issue #1752, `ROADMAP.md` (Layer-2 item) |

## Context

Layer-2 settlement is a long-term roadmap item for this project. Today, all value transfers and state transitions are settled directly on the Stellar network (and, where applicable, via Soroban smart contracts). On-chain settlement provides strong finality guarantees but imposes per-operation costs (fees, ledger close latency, and throughput limits) that make it unsuitable for high-frequency, low-value micropayments or interactive use cases.

Before any implementation work begins, we need to capture the design space for off-chain settlement so that future contributors have a shared vocabulary and a documented rationale for the direction we choose. This ADR is intentionally exploratory: it records the problem, evaluates the main alternatives, and proposes a direction. It does **not** commit to an implementation schedule.

### Problem statement

We want to support payment flows that are:

1. **Frequent and small** — e.g. per-request micropayments, streaming payments, or machine-to-machine settlement — where on-chain fees dominate the transferred value.
2. **Fast to confirm** — users expect sub-second perceived confirmation for interactive flows.
3. **Eventually settled on-chain** — the ultimate source of truth remains the Stellar ledger, and participants must be able to exit unilaterally without trusting a counterparty or operator.
4. **Bounded in trust assumptions** — any off-chain component must have a clearly documented trust model and a credible dispute/exit path.

### Constraints and environment

- **Stellar ledgers** close roughly every 5 seconds and provide deterministic finality once a ledger is closed and validated. There is no probabilistic reorg model like proof-of-work chains.
- **Soroban** smart contracts can hold funds in escrow, verify signatures, and enforce dispute logic, but contract execution and storage are metered and cost fees.
- **Transaction fees and base reserves** mean that opening and closing channels has a non-trivial fixed cost that must be amortized over many off-chain updates.
- **No native channel primitive** exists on Stellar today; any channel or batch mechanism must be built from accounts, Soroban contracts, and signed off-chain messages.
- **Interoperability** with existing Stellar assets (including issued assets and Stellar Asset Contracts) is a requirement; we should not introduce a new asset type unless unavoidable.

### Decision criteria

Every alternative below is evaluated against three criteria:

1. **Finality time** — how quickly a payment is considered irrevocably settled from the user's perspective, and how quickly funds can be recovered in a dispute or exit scenario.
2. **Trust model** — what participants must trust (counterparty, operator, sequencer, liveness assumptions) and what happens if that trust is violated.
3. **Implementation complexity** — the engineering effort to build, audit, operate, and reason about the system, including on-chain contract surface, off-chain infrastructure, and wallet support.

Secondary considerations (noted but not weighted equally): capital efficiency, privacy, liquidity requirements, and upgrade path.

## Decision

We propose to pursue **bilateral payment/state channels** as the first Layer-2 settlement mechanism, with a design that keeps the door open for a **hub-and-spoke channel network** as a later extension. Rollup-style batch settlement is documented as an alternative but is **not** selected for the initial direction because it introduces an operator/sequencer trust assumption and significantly higher implementation complexity without a clear finality advantage on Stellar's already-fast ledger.

Concretely, the proposed direction is:

- **Channel primitive**: a Soroban escrow contract that locks funds for a pair of participants and accepts co-signed state updates (balance commitments) off-chain. The latest co-signed state is submitted on-chain to close the channel or to dispute a stale close.
- **Unilateral exit**: either party can submit the latest state they hold; a challenge window allows the counterparty to submit a newer state. After the challenge window elapses, funds are released according to the latest valid state.
- **Off-chain transport**: channel updates are exchanged directly between participants (or via a relay) and are not required to touch the ledger until close/dispute. Transport is out of scope for this ADR.
- **Settlement finality**: an off-chain payment is considered *provisionally final* once both parties have co-signed the updated state, and *irrevocably final* once the channel is closed on-chain (or the challenge window has elapsed without dispute). This distinction must be surfaced in user-facing documentation and APIs.
- **Extensibility**: the channel contract should be written so that a future hub-and-spoke routing layer can reuse the same channel primitive without contract changes.

This ADR is **Proposed**. It must be reviewed and approved by **two maintainers** before its status is changed to **Accepted**. Implementation work should not begin until the ADR is Accepted and a follow-up implementation issue is opened.

## Consequences

### Positive

- **Low finality time for off-chain payments**: co-signed updates give sub-second perceived confirmation, with on-chain finality available on demand.
- **Strong trust model**: participants only need to trust the Stellar ledger and the Soroban contract; no operator or sequencer is required for bilateral channels.
- **Bounded complexity**: the on-chain surface is a single escrow/dispute contract, which is auditable and testable.
- **Clear exit path**: unilateral exit with a challenge window means funds are never permanently locked by an unresponsive counterparty.
- **Composable**: the same primitive can later support hub-and-spoke routing and streaming payments.

### Negative / risks

- **Capital lockup**: funds must be locked in a channel before use; this is a poor fit for one-off payments where the open/close cost exceeds the payment value.
- **Liveness requirement**: the challenge window requires participants (or watchtowers) to be online to respond to disputes; we must document this and consider watchtower support.
- **Wallet and UX complexity**: wallets must manage channel state, co-signing, and the provisional-vs-final distinction.
- **Contract risk**: a bug in the escrow/dispute contract could lead to loss of funds; requires thorough audit and conservative release.
- **No privacy improvement**: channel updates are off-chain, but on-chain close reveals the final balances; privacy is not a goal of this ADR.
- **Does not solve cross-channel routing**: bilateral channels alone do not provide a payment network; hub-and-spoke is a separate future decision.

### Follow-up work (not part of this ADR)

- Open an implementation issue for the channel escrow contract once this ADR is Accepted.
- Document the provisional-vs-final finality model in user-facing docs.
- Evaluate watchtower designs for the challenge window.
- Revisit rollup-style batch settlement if throughput or fee requirements outgrow bilateral channels.

## Alternatives considered

### Alternative 1: Bilateral payment/state channels (selected)

Two participants lock funds in a Soroban escrow contract and exchange co-signed state updates off-chain. The latest co-signed state is submitted on-chain to close or dispute.

- **Finality time**: Excellent for off-chain updates (sub-second, co-signature bound); on-chain finality on close is bounded by the Stellar ledger close time plus the challenge window.
- **Trust model**: Trust-minimized — participants trust only the ledger and the contract. No third-party operator. Requires liveness during the challenge window.
- **Implementation complexity**: Moderate — one escrow/dispute contract, co-signing protocol, and wallet state management. No off-chain infrastructure required for bilateral use.
- **Assessment**: Best fit for the stated problem. Meets all three criteria with the lowest trust assumption.

### Alternative 2: Rollup-style batch settlement

An operator (sequencer) collects many off-chain transactions, batches them, and periodically submits a compressed batch plus a validity proof (or fraud proof) to a Soroban verifier contract on Stellar.

- **Finality time**: Off-chain transactions are *soft-final* immediately but only *hard-final* once the batch is posted and verified on-chain. Finality depends on batch cadence and proof verification cost. On Stellar, where ledgers already close in ~5 seconds, the finality advantage over on-chain settlement is smaller than on slower chains.
- **Trust model**: Requires trusting the sequencer for liveness and censorship resistance; validity proofs reduce trust in correctness but add proving infrastructure. Fraud-proof designs require a challenge window and watchers. This is a strictly weaker trust model than bilateral channels for the same use cases.
- **Implementation complexity**: High — sequencer infrastructure, batch compression, proof system (or fraud-proof game), verifier contract, data availability strategy, and exit/forced-inclusion mechanics. Significant audit surface.
- **Assessment**: Not selected for the initial direction. The complexity and operator trust assumptions are not justified given Stellar's existing finality characteristics. Worth revisiting if throughput requirements exceed what channels can provide.

### Alternative 3: Hub-and-spoke channel network

A set of well-capitalized hub nodes open channels with many users, enabling payments between users who do not share a direct channel via multi-hop routing (similar to the Lightning Network model).

- **Finality time**: Comparable to bilateral channels for each hop; multi-hop payments add routing latency and require atomic multi-hop settlement (e.g. hash-time-locked contracts or equivalent).
- **Trust model**: Trust-minimized at the protocol level, but introduces liquidity and routing assumptions; hubs can censor or deplete liquidity, and users must manage channel liquidity with hubs.
- **Implementation complexity**: High — routing protocol, pathfinding, liquidity management, atomic multi-hop settlement, and hub operation.
- **Assessment**: A natural extension of Alternative 1 rather than a replacement. Deferred until bilateral channels are implemented and validated. The channel primitive chosen in Alternative 1 is designed to be reusable for this model.

### Alternative 4 (not pursued): On-chain batching without proofs

Simply batching multiple transfers into a single Stellar transaction to amortize fees.

- **Finality time**: Same as on-chain settlement (one ledger close).
- **Trust model**: Fully on-chain; no additional trust assumptions.
- **Implementation complexity**: Low.
- **Assessment**: Does not provide off-chain interactivity or sub-ledger finality, so it does not address the core problem. Mentioned for completeness; it remains available as a complementary optimization.

## Review and approval

This ADR is in **Proposed** status. Per the ADR process, it requires review and approval by **two maintainers** before being marked **Accepted**. Reviewers should confirm:

- [ ] The problem statement and decision criteria accurately reflect the roadmap intent.
- [ ] The alternatives evaluated are sufficient and fairly represented.
- [ ] The chosen direction and its consequences/risks are acceptable.
- [ ] The ADR is linked from the Layer-2 item in `ROADMAP.md`.

Once two maintainers have approved, update the **Status** field to `Accepted` and record the approving maintainers and date below.

| Reviewer | Decision | Date |
| --- | --- | --- |
| _(pending)_ | | |
| _(pending)_ | | |