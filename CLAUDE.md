# CLAUDE.md: Marrow engine

@AGENTS.md
@docs/rust-guardrails.md

AGENTS.md is the source of truth. These notes are for Claude Code on top of it.

- Start every task by restating, in one line, which kernel area or brick it touches and which LLD it follows. If it would put game-specific logic in the kernel, stop and ask.
- Follow the [wiki workflow](docs/wiki/contributing.md). Record decisions in the repository, not only in chat.
- Before you open a PR, run the full Definition of done from AGENTS.md and paste the results in the PR description, with captured frames for visual changes.
- Open PRs only; never merge, push to `main`, publish or deploy. Ben approves in writing.
- Apply the guardrail workflow throughout the task, including instruction changes. Fix missing protection with the change, not just a proposal in the PR. Run `bash checks/verify.sh` before committing.
- Keep this file short. Project rules go in AGENTS.md so every agent sees them.
