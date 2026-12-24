# LumenFlow Governance

This document describes how the LumenFlow project is governed: who maintains it, how decisions are made, and how to get involved.

---

## Project Maintainers

Maintainers are responsible for:

- Reviewing and merging pull requests
- Triaging issues and setting priorities
- Cutting releases and maintaining the changelog
- Enforcing the Code of Conduct
- Guiding the technical direction of the project

Current maintainers are listed in [CODEOWNERS](.github/CODEOWNERS).

---

## Decision Making

### Day-to-day changes

Bug fixes, documentation updates, and small improvements are decided by **consensus** among active maintainers. A single maintainer approval is sufficient to merge a PR that has no objections within 48 hours.

### Significant changes

Changes that affect the public contract API, storage layout, security model, or project structure require:

1. An RFC (see below) or a detailed issue describing the proposal.
2. At least **two maintainer approvals**.
3. A minimum **72-hour review window** with no unresolved objections.

### Disagreements

If maintainers cannot reach consensus, the decision is put to a **vote** among all active maintainers. A simple majority decides. In the event of a tie, the project lead (listed in CODEOWNERS) has the casting vote.

---

## RFC Process

An RFC (Request for Comments) is required for:

- New contract entry points or breaking changes to existing ones
- Changes to the storage schema
- New dependencies or toolchain upgrades
- Significant changes to CI/CD or release processes

**Steps:**

1. Open a GitHub Issue with the title prefix `RFC:` and describe the motivation, design, and trade-offs.
2. Allow at least **7 days** for community and maintainer feedback.
3. Address feedback and update the issue.
4. A maintainer closes the RFC as **accepted** or **rejected** with a summary comment.
5. Accepted RFCs are implemented via a normal PR that references the RFC issue.

---

## Becoming a Maintainer

Anyone who has made consistent, high-quality contributions over time may be nominated as a maintainer.

**Criteria:**

- Multiple merged PRs demonstrating code quality and project understanding
- Active participation in issue triage and code review
- Demonstrated alignment with project values and Code of Conduct

**Process:**

1. Any existing maintainer opens an issue proposing the nomination.
2. Existing maintainers discuss and vote (simple majority, 7-day window).
3. If accepted, the new maintainer is added to CODEOWNERS and given repository write access.

Maintainers who are inactive for more than 6 months may be moved to emeritus status after a courtesy notice.

---

## Code of Conduct Enforcement

LumenFlow follows the [Contributor Covenant](https://www.contributor-covenant.org/). Reports of unacceptable behaviour should be sent privately to the maintainers via the contact listed in [SECURITY.md](SECURITY.md).

**Process:**

1. Report received → acknowledged within 48 hours.
2. Maintainers investigate privately and reach a decision.
3. Response may include: warning, temporary ban, or permanent ban depending on severity.
4. The reporter is informed of the outcome.

All reports are handled confidentially.

---

## DAO Governance Proposal Process

> **Status:** Proposed. DAO governance is on the roadmap and is not yet implemented. This section documents the intended process so the community can give feedback and help shape the technical design before implementation.

Once implemented, LumenFlow governance will move to a token-holder DAO. The process below describes how proposals are submitted, debated, voted on, and executed.

### 1. Proposal Submission

Proposals are submitted as a GitHub Issue using the `DAO Proposal:` title prefix, and must be discussed in [GitHub Discussions](https://github.com/lumenflow/lumenflow/discussions) (or the project Discord) before voting begins.

Every proposal **must** include the following sections:

| Section | Description |
| --- | --- |
| **Title** | Short, descriptive name prefixed with `DAO Proposal:` |
| **Summary / Motivation** | What problem is being solved and why it matters now |
| **Specification** | The concrete change: parameters, contract entry points, storage changes, or treasury actions |
| **Rationale** | Why this approach was chosen and what alternatives were considered |
| **Implementation Plan** | Who implements it, estimated effort, dependencies, and rollout steps |
| **Voting Options** | The exact options voters will choose between (e.g. `For`, `Against`, `Abstain`) |
| **Discussion Link** | Link to the GitHub Discussions thread (or Discord thread) for community feedback |

Proposals that omit any of these sections are returned to the author for completion before they can be scheduled for a vote.

### 2. Voting Period

- The **default voting period is 7 days**.
- The voting period begins once the proposal is scheduled on-chain (or, pre-implementation, once a maintainer opens the corresponding poll).
- Proposals may request a shorter or longer period in the *Implementation Plan*, but any deviation from the 7-day default requires maintainer approval and must be stated explicitly in the proposal.
- Voting is open for the entire period; votes cannot be changed after the period closes.

### 3. Quorum Threshold

A vote is only valid if it meets **quorum**:

- **Quorum:** at least **20% of the total eligible voting power** must participate (votes of `For`, `Against`, and `Abstain` all count toward quorum).
- **Approval:** of the participating voting power, a **simple majority (> 50%)** must vote `For`.
- If quorum is not reached, the proposal is **rejected** and may be resubmitted after a 7-day cooling-off period.
- Quorum and approval thresholds are governance parameters and may themselves be changed only through a successful governance proposal.

### 4. Execution Timelock

After a proposal passes, it does **not** take effect immediately:

- A **timelock of 48 hours** (the default) applies between the close of voting and execution.
- During the timelock, anyone may review the queued action; maintainers or token holders may cancel it if a critical flaw is found.
- After the timelock expires, the proposal can be executed by anyone (permissionless execution) via the governance contract.
- If a proposal is not executed within **14 days** after the timelock expires, it expires and must be resubmitted.

### 5. Example Proposal

```markdown
# DAO Proposal: Reduce the Default Proposal Quorum to 15%

## Summary / Motivation
The current 20% quorum threshold has caused several well-supported proposals to
fail for lack of participation rather than lack of support. Lowering quorum to
15% keeps decisions legitimate while reducing governance gridlock.

## Specification
- Change the `quorum_bps` governance parameter from `2000` (20%) to `1500` (15%).
- No contract interface or storage layout changes.
- Applies to all proposals created after execution of this proposal.

## Rationale
Participation has averaged ~17% over the last 10 proposals. A 15% threshold
matches observed participation while still requiring broad engagement.
Alternatives considered: (a) keeping 20% and extending voting to 14 days —
rejected as it slows governance further; (b) removing quorum entirely —
rejected as it risks low-turnout decisions.

## Implementation Plan
- Author: @example-contributor
- Effort: Small (single parameter update via governance contract)
- Dependencies: None
- Rollout: Execute the parameter update, then announce in the changelog.

## Voting Options
- `For` — lower quorum to 15%
- `Against` — keep quorum at 20%
- `Abstain`

## Discussion Link
https://github.com/lumenflow/lumenflow/discussions/1234
```

### 6. Community Feedback

Proposals are discussed **before and during voting** in:

- [GitHub Discussions](https://github.com/lumenflow/lumenflow/discussions) — the primary channel for proposal threads and feedback
- The project Discord — for real-time discussion (invite link in the README)

Feedback gathered during discussion should be incorporated into the proposal before it is scheduled for a vote.

---

## Related Documents

- [CONTRIBUTING.md](CONTRIBUTING.md) — how to submit code and documentation
- [SECURITY.md](SECURITY.md) — responsible disclosure
- [CODE_OF_CONDUCT](https://www.contributor-covenant.org/version/2/1/code_of_conduct/) — community standards
- [GitHub Discussions](https://github.com/lumenflow/lumenflow/discussions) — community feedback and DAO proposal discussion
