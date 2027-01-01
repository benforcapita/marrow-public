# LLD 13: Narrow verification

**Outline.** Optional and last in the build order ([D087](../wiki/decisions.md#d087)): build only if the finished engine shows the need. Needs 09, 12. `narrow-lang` owns the command and the lints. Marrow supplies the original brick and the recording for comparison.

[LLD 09](09-narrow-framework.md) puts the rules in code. This step makes them run
in any game project, not only in this repository ([D088](../wiki/decisions.md#d088)).

## Contract and flow

- One command runs every check on a project that uses Narrow: format, Clippy, the project lints, dependency rules, `eng check` and `eng test`. CI runs the same command.
- Define how a project outside this repository gets the lints and the toolchain they are pinned to, and how a version of Narrow names the engine version it fits.
- A check that is missing, switched off or finds nothing to look at fails. It never counts as a pass.
- Pass the messages of rustc, Clippy and the lints through unchanged. The command adds one JSON line for each check that failed, with a stable code and a hint that says what to run or change.
- Checks and lints are development tools. None of them is in an exported game ([LLD 15](15-build-export.md)).

## Proof

In a clean project outside this repository, break each rule once. The command must fail and show that rule's own message, and pass after the fix that the message names. Switch one check off; the command must fail.

Write one existing brick again with Narrow, in `narrow-lang`, which also holds the comparison, so that no Marrow crate depends on Narrow. Replay the same recording with both and compare state, events and frames, reporting the first differing tick. Verify that the release dependency tree holds no lint or check tool.
