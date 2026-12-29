# The development process

This file is the tracked source of the portable development process. Running
`bash tools/process/sync.sh` vendors the two pinned plugins into `.process/`
(gitignored) and copies this file and the script there, so `.process/` is
self-contained: copying it into any other project carries the whole process.

## Layout

Tracked in the repository:

- `tools/process/PROCESS.md` — this file: the workflow, end to end.
- `tools/process/sync.sh` — the bootstrap and re-sync command.

Generated under `.process/` (gitignored, never committed):

- `plugins/superpowers/` — the [Superpowers](https://github.com/obra/superpowers)
  plugin, whole, at the pinned commit. Skills are in `plugins/superpowers/skills/`.
- `plugins/pstack/` — the [pstack](https://github.com/cursor/plugins/tree/main/pstack)
  plugin, whole, at the pinned commit. Skills are in `plugins/pstack/skills/`.
- Top-level foreign instruction files (`AGENTS.md`, `GEMINI.md`, `CLAUDE.md`)
  are deleted from every vendored plugin directory before swapping it into place.
- `pins.json` — the exact commits the bundle carries, written at creation and
  refreshed only from this repository's `.devin/config.json`.
- `vendored.json` — the pin set the last sync actually installed, including any
  overrides a receiving project added. `--check` compares the effective pins
  against this file.

## Using it in marrow-engine

The repo's `AGENTS.md` is the source of truth for what the project is and for
the rules of working here. This file mirrors its workflow sections so the
process stands alone; **if the two ever disagree, `AGENTS.md` wins — and
because both files are tracked, a workflow change must update both in the
same change.**

Run `bash tools/process/sync.sh` in each fresh checkout or worktree. Prefer
the vendored skills over a harness plugin cache only when they are current:
`bash tools/process/sync.sh --check` exits 0 when `.process/` matches the pins
in `.devin/config.json` and exits 1 with an explanation otherwise. If it
fails, re-sync before following anything in `.process/`.

In Devin, `.devin/config.json` pins both plugins and they load automatically —
same content, same pins, so either source is fine when `--check` passes; the
vendored copy is what makes the process portable. In any other harness, there
is no plugin loader: when the workflow below names a skill, open its
`SKILL.md` at the path under `plugins/` and follow it as a strict checklist.

## Carrying it to another project

Copy the whole `.process/` folder into the other project's root and add
`/.process` to that project's `.gitignore`. Done — the plugins, pins, process
document and sync script travel with it. To refresh there, run
`bash .process/sync.sh`: entries the receiving project's `.devin/config.json`
names override the carried `pins.json` for that project only, entries it does
not name are kept, and removing an override restores the carried pin — the
bundle never loses what it carries. To change a carried pin in a project with
no `.devin/config.json`, edit `.process/pins.json` directly and re-run the
sync. Plugins come from the local Devin plugin cache when the pin is already
on the machine; otherwise the pinned commit is fetched from GitHub.

## The stages

Superpowers runs the stages; pstack sets the engineering standard inside them.
The project's own rules file wins over both. The Superpowers plugin copy no
longer carries its contributor `AGENTS.md` (sync deletes it); if you read the
upstream repository instead, ignore that file — it is for contributors there.

| Stage | Skill to use | Result |
| --- | --- | --- |
| 1. Design | `using-git-worktrees`, `brainstorming`, pstack `architect` | The design doc (in marrow: the LLD in `docs/lld/`), which answers each rule of the project's vision check and passes its independent review against the architecture and earlier decisions (in marrow: `checks/vision`). **The human approves it.** |
| 2. Plan | `writing-plans` | Small, testable tasks (in marrow: `docs/plans/NN-topic.md`). **The human approves it.** |
| 3. Build | `executing-plans`, `test-driven-development`, pstack principles | A failing test before each behavior change, and the project's verification entry point before each commit |
| 4. Fix bugs | `systematic-debugging` | The root cause, and a guardrail if one was missing |
| 5. Review | `requesting-code-review` with one fresh reviewer | Findings backed by evidence, fixed or answered |
| 6. Finish | `verification-before-completion`, then the verification entry point | A PR with evidence. **The human approves the merge.** |

Skill paths:

- Superpowers: `plugins/superpowers/skills/<name>/SKILL.md` for each name above,
  plus `receiving-code-review`, `finishing-a-development-branch`,
  `subagent-driven-development`, `dispatching-parallel-agents`,
  `using-superpowers`, `writing-skills`.
- pstack: `plugins/pstack/skills/poteto-mode/SKILL.md` (read it at the start of
  every task; use its principles — `plugins/pstack/skills/principle-*/SKILL.md` —
  not its playbooks or PR format), `architect`, `tdd`, `interrogate`.

Rules that apply throughout:

- Start each task by reading pstack's `poteto-mode/SKILL.md`.
- A change small enough to show whole in one message needs no design doc or
  plan. Show it to the human and get their yes.
- Create the branch before writing the design doc. The doc and plan merge with
  the step's first PR. In marrow, designs go in `docs/lld/` and plans in
  `docs/plans/NN-topic.md`, numbered like the LLD — never `docs/superpowers/`.
- No skill removes an approval above. If a choice made while building would
  change the approved design, the plan, or an open decision, stop and ask the
  human. Log other lasting choices in the project's decision log. Never offer
  or run a local merge into `main`; finish with a PR.
- Write the failing test first, even where pstack's `tdd` would skip it.
- Build in the main session. Use subagents only for the review, unless the
  human asks for more. For a change that adds `unsafe` or alters a public API,
  suggest pstack's `interrogate`, which runs several.
- Skip steps that need Cursor, such as per-role models, Bugbot and `/deslop`,
  and say so.
- Upgrade the plugins in their own PR: bump the sha in `.devin/config.json`,
  then re-run `bash tools/process/sync.sh` (in tracked mode) or
  `bash .process/sync.sh` (in a carried bundle).

## Guardrails, not reviews

Trust comes from constraints, not from humans reading every diff.

- Before editing, read the project's guardrail docs (in marrow:
  `docs/rust-guardrails.md`) and the relevant design doc. Identify the
  invariant at risk and the check that protects it. This applies to changes to
  the development workflow and agent instructions too.
- During each change, run the narrowest relevant check. In Rust, start with
  `cargo check -p <package> --all-targets` and the affected test or lint.
  For instructions, exercise the documented commands and check that local and
  CI guidance agree.
- On failure, reproduce the cause, fix it and rerun the original command. If
  an existing check caught the mistake early, reuse it. If protection is
  missing, add it with the fix and demonstrate both the rejected and allowed
  cases. Never weaken a gate just to pass.
- When an agent makes the same mistake twice, fix it with API design, a type
  or a lint, in that order of preference. A note in a rules file is the last
  resort.
- Design wrong options out: if something should never happen, make it
  unrepresentable in the types or unreachable through the API.
- Do not leave workaround comments or dead code; agents copy patterns they
  see. Delete instead.
- When a workflow changes, update the instructions and the verification entry
  point in the same change.

## Definition of done

In marrow, run `bash checks/bootstrap.sh` in each new checkout or worktree,
and after toolchain changes. Run `bash checks/verify.sh` before committing and
after any subsequent edits. CI runs the same entry point. Report failed,
unavailable and pending CI checks separately from passes. A change is done
only when all required checks pass locally and in CI:

- `cargo fmt --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo dylint --all` (project lints)
- `cargo test`
- `eng check` on every sample game
- `eng test` (assertions and golden frames) on every sample game, headless
- For anything visual, attach captured frames (`eng capture`) to the PR.

In another project, substitute that project's verification entry point and
checklist.

## Standing rules

- Nothing is merged, deployed, published or released without the human's
  written approval. Open a PR and stop. Never push to `main`. Never publish
  crates, binaries or the web build.
- Work on a branch per change. Keep PRs small and focused on one step.
- No `unsafe` without a comment explaining why and a test that covers it.
- Errors and logs are JSON lines with a stable code, a message, file and line
  where relevant, and a `hint` that says what to change.
