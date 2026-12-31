# The development process

This file is the tracked source of the portable development process. Running
`bash tools/process/sync.sh` vendors the pinned aba-b stack into `.process/`
(gitignored) and copies this file and the script there, so `.process/` is
self-contained: copying it into any other project carries the whole process.

## Layout

Tracked in the repository:

- `tools/process/PROCESS.md` — this file: the workflow, end to end.
- `tools/process/sync.sh` — the bootstrap and re-sync command.

Generated under `.process/` (gitignored, never committed):

- `plugins/aba-b-stack/` — Ben's aba-b stack, whole, at the pinned commit.
  Skills are in `plugins/aba-b-stack/skills/`; the mode is
  `plugins/aba-b-stack/skills/aba-b-mode/SKILL.md`, and its per-phase files
  are in `plugins/aba-b-stack/skills/aba-b-mode/playbook/`.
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

In Devin, `.devin/config.json` pins the aba-b stack and it loads automatically —
same content, same pin, so either source is fine when `--check` passes; the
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
on the machine. A pin whose exact commit is already installed is reused as it
is, without a fetch. Otherwise the pinned commit is fetched from GitHub: the
aba-b stack is a private repository, so the fetch needs GitHub access to it —
without access, follow the table in this file by hand instead. A refresh that
fails before any copy leaves the last valid bundle and its pin record intact,
and a pin record that cannot be read counts as nothing verified-installed, so
re-running the sync repairs it (`--check` stays strict and still fails on it).

## The phases

Ben's aba-b stack runs the work in six phases: `aba-b-mode` picks the phase
and opens the skills that fit. The project's own rules file wins over the
stack.

| Phase | Skill to use | Result |
| --- | --- | --- |
| 1. Brainstorming | `aba-b-mode` playbook 1, `keep-us-honest` | Direction only. In marrow the vision is `AGENTS.md` and the HLD; there is no VISION.md, story map or roadmap. An idea that conflicts with the mission or principles stops |
| 2. Blueprint | `aba-b-mode` playbook 2, `blueprint` | The design doc (in marrow: the LLD in `docs/lld/`), which answers each rule of the project's vision check and passes its independent review against the architecture and earlier decisions (in marrow: `checks/vision`), then small, testable tasks (in marrow: `docs/plans/NN-topic.md`). **The human approves both together.** |
| 3. Build | `aba-b-mode` playbook 3, `test-driven-development`, `executing-plans` | A failing test before each behavior change, and the project's verification entry point before each commit |
| 4. Break | `aba-b-mode` playbook 4, `break-it`, `blast-radius` | A fresh agent tries to break the work — for risky work, an impact check runs first. Every problem it reports is one it can show, and each one is fixed or answered before the merge |
| 5. Merge | `aba-b-mode` playbook 5, `merge-page` | One page of evidence in the sections of the project's PR template. **The human approves the merge.** |
| 6. Learn | `aba-b-mode` playbook 6 | The root cause, the same mistake hunted elsewhere, and a guardrail if one was missing. For a bug found before the merge, this happens in the same PR |

Skill paths:

- Every skill lives at `plugins/aba-b-stack/skills/<name>/SKILL.md`; the mode's
  per-phase files are in `plugins/aba-b-stack/skills/aba-b-mode/playbook/`.
- Worth opening alongside the table: `receiving-code-review`,
  `using-git-worktrees`, `verification-before-completion`,
  `systematic-debugging`, `writing-skills`.

Rules that apply throughout:

- A change small enough to show whole in one message needs no design doc or
  plan. Show it to the human and get their yes.
- Create the branch before writing the design doc. The doc and plan merge with
  the step's first PR. In marrow, designs go in `docs/lld/` and plans in
  `docs/plans/NN-topic.md`, numbered like the LLD.
- No skill removes an approval above. If a choice made while building would
  change the approved design, the plan, or an open decision, stop and ask the
  human. Log other lasting choices in the project's decision log. Never offer
  or run a local merge into `main`; finish with a PR.
- Write the failing test first, even where a skill would skip it.
- Build in the main session. Break uses a fresh agent; use other subagents only
  when the human asks. For a change that adds `unsafe` or alters a public API,
  suggest `interrogate`, which runs several.
- Upgrade the pinned stack in its own PR: bump the sha in `.devin/config.json`,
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
