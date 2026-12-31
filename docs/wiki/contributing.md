# Making a change

[Wiki home](../README.md) | [Decision log](decisions.md) | [Project rules](../../AGENTS.md)

## Before editing

Follow the [build phases](../../AGENTS.md#how-we-build): brainstorming, blueprint, build, break, merge, learn ([D085](decisions.md#d085)).

1. Read the project rules, [Rust guardrails](../rust-guardrails.md) and relevant [low-level design](../TASKS.md). Check the current branch and preserve unrelated changes.
2. Search the log for earlier decisions. If a proposal conflicts with an accepted decision or an [open question](../README.md#decisions-for-ben), ask Ben before implementing it.
3. Identify the invariant and the smallest check that will prove it. Work on a feature branch. An LLD outline is not implementation approval.

## Record every decision

Record each decision in the [log](decisions.md) when it is made, in the
same change as the affected design, implementation or instructions. Include
product scope, architecture, dependencies, API behavior, tests, guardrails
and workflow choices. A chat response, checked task or commit alone is not
a decision record. Reference existing IDs when following a decision unchanged.

Append the next unused ID in order and link it in the log's topic table.
Keep the heading stable so links survive
title edits. The date is the recording date; include the original decision
date in the source when known. Use an actual source, not an inferred approval.

```markdown
## DNNN

- **Title:** Short, searchable name
- **Recorded:** YYYY-MM-DD
- **Status:** Accepted
- **Source:** Who decided, with a link to the relevant design, rule, code or merged PR
- **Decision:** What changes and which part of the engine it affects
- **Why:** Problem, alternatives and reason for the choice
- **Impact:** Trade-off, affected contracts and how to verify the result
```

- **Proposed:** unresolved. Keep the question in the wiki's open list. Do not implement a choice reserved for Ben.
- **Accepted:** agreed direction or established project rule. Identify the authority. Approval of a direction does not imply that the feature ships.
- **Implemented:** a choice observed in the code, not a claim that Ben separately approved it.
- **Superseded** or **Rejected:** retain the original reasoning. Add the date and reason for the change. For replacements, link the old and new IDs in both directions. Never recycle IDs.

For example, [D006](decisions.md#d006) records the adapter boundary; the
exact public API belongs in a later record once chosen. Do not turn
an illustrative signature into a requirement.

## Link for outsiders

These documents are copied to the public `marrow-public`, whose readers cannot
open this repository ([D078](decisions.md#d078)). Name a PR, issue, commit or
CI run in plain text, with its number or short hash, such as "PR 62". To link a
merged PR, use its commit in `marrow-public`: the one whose message says
`Synced from` with the PR's number. Never link a gitignored path such as
`.process/`.

## Record the conversation

Add Ben's questions and directions to the current day's section of the
[trace](traceability.md), with the outcome of each ([D035](decisions.md#d035)).
Link the decision, open question or task instead of repeating it. Mark
suggestions Ben has not answered as open, never as approved.

## Before handoff

- Update the affected wiki page, LLD, checklist and any changed agent instructions. Keep implementation details in the LLD and the rationale in the log.
- Run `PYTHONPATH=checks python3 -m unittest test_wiki` from the root for a quick check of records and local links.
- Run `bash checks/verify.sh` and the [remaining required checks](../../AGENTS.md#definition-of-done). Treat missing coverage as a gap, not a pass.
- Link the decision IDs and evidence in the PR description. If no decision changed, say why. Do not merge, publish or deploy without Ben's written approval.
