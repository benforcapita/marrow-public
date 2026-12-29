# Settings Are Entities Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove brick settings from Marrow: config leaves the manifests, linking and the control bus, read controls die, and the testing suite shows a settings entity that starts with a value, changes it when an event arrives and answers bricks that ask.

**Architecture:** One atomic migration across `eng-brick` and the testing suite, because the suite is the only consumer of `Settings` and the workspace must compile green at every commit. Brick content tables (targets, shots) move into a `director` entity; bricks ask for them each tick exactly as collision already asks where things are. No new machinery is added: the launch path is the existing write controls.

**Tech Stack:** Rust 1.97.1, serde/toml manifest parsing, bevy_ecs behind the kernel adapter, Dylint project lints.

**Spec:** [docs/lld/02-brick-system.md](../lld/02-brick-system.md), second revision (approved by Ben 2026-12-24, [D055](../wiki/decisions.md#d055)), especially "Bricks have no memory", "Settings are entities", "Manifests and registration" and "Control bus". Build-order item 4.

## Global Constraints

- Run `bash checks/verify.sh` before every commit; every gate must pass. A missing tool is a blocker, not a pass.
- Write the failing test before each behavior change. For deletions, the failing test is the new rejection test.
- No new dependencies. Fewer lines beat elegant boilerplate; delete rather than work around.
- Errors keep a stable code, a message and a hint. Manifest rejections use `brick.invalid_manifest`.
- Events carry only plain values (`bool`, `i64`, `u64`, `f32`, `String`, `Entity`). Names of bricks, systems and controls are lowercase kebab-case.
- Systems and reactions capture only `Copy` values. Entity values are unrestricted (`Send + Sync + 'static`).
- The fight's totals must stay exactly `hits: 24, late: 3, deaths: 3, score: 3` and `TICKS` stays 70. The golden frames change only by the uniform shift explained in Task 3.
- Never merge or push to `main`. This plan ends in a PR.

## Review Focus

1. **TOML shapes of rejected settings.** `[config.x]` tables, an inline `config = { ... }` under a game brick, and dotted keys must all be rejected, not just the table form. Tests cover table and inline forms.
2. **Tailored rejection, not serde's generic error.** A control declared `effect = "read"` and a manifest with `config` must produce `brick.invalid_manifest` with a hint that values belong in entities. If serde's unknown-field or unknown-variant message leaks through, the guardrail teaches nothing.
3. **The golden-frame diff must be a pure shift.** Regenerating `fight.txt` is sanctioned only because the game changes on purpose. The review checks that marks, deaths and score are unchanged and only their ticks moved.
4. **Empty answer batches.** A brick that asks must tolerate zero answers (the director answers nothing before its first reaction). The checker already sees zero `Here` answers in ticks 1-2; the same tolerance applies to `Counted`, `Casted` and `Aimed`.
5. **Exact-tick assertions must not pass vacuously.** The mine scenario asserts the failure happens at the exact tick the first `Fired` arrives. If the pinned tick were wrong in the lenient direction, the test would never explode and would still pass; assert the run actually fails with `faulty.on_purpose` at that tick.

---

### Task 1: Remove read controls from eng-brick

**Files:**
- Modify: `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/control.rs`, `kernel/eng-brick/src/link.rs`
- Test: `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/control.rs`

**Interfaces:**
- Consumes: nothing outside eng-brick.
- Produces: `Control` keeps only `Write { event, params }`. `ControlBus` has no `read` method. `BoundControl` keeps only `Write`. `NativeBrick::bind_controls` loses its `config` parameter. Task 2 builds on all four.

- [x] **Step 1: Write the failing test**

In `kernel/eng-brick/tests/manifests.rs`, add `a_read_control_is_rejected`: parse a brick.toml whose `[controls.enabled]` has `effect = "read"` (with any keys) and assert the error has code `brick.invalid_manifest` and a hint saying a brick holds nothing to read.

- [x] **Step 2: Run it to verify it fails**

Run: `cargo test -p eng-brick --test manifests a_read_control_is_rejected`
Expected: FAIL — the manifest parses cleanly today.

- [x] **Step 3: Remove read controls**

In `manifest.rs`, make deserialization accept the `read` tag but reject it in validation with `brick.invalid_manifest`, message naming the control, hint "A brick holds nothing to read. Remove the control, or declare a write that sends an event." The public `Control` type keeps only `Write`. Delete the read-validation that matched `config`/`returns` against config fields. In `control.rs`, delete `BoundControl::Read`, `ControlBus::read` and the `From<&ConfigValue>` impl. In `link.rs`, delete the `Control::Read` arm of `bind_controls` and drop its now-unused `config` parameter, updating the caller in `link`.

- [x] **Step 4: Update the control tests and verify**

In `tests/control.rs`, delete `reads_merged_config_by_concrete_or_capability_name` and strip read controls from every fixture. In `tests/manifests.rs`, rewrite `controls_must_match_local_events_or_config_and_cannot_be_called_by_bricks` to cover writes only (rename it `controls_must_match_local_events_and_cannot_be_called_by_bricks`). Run: `cargo test -p eng-brick`. Expected: PASS, including the new rejection test.

- [x] **Step 5: Commit**

Run `bash checks/verify.sh`, then commit `kernel/eng-brick` changes:
`git commit -m "Remove read controls from the control bus"`

### Task 2: Remove settings and migrate the testing suite

One commit: `Settings` dies in eng-brick and its only consumers migrate in the same wave. The register closure becomes `impl Fn(&mut Brick) -> Result<(), ManifestError> + 'static`, so a system capturing settings no longer compiles anywhere.

**Files:**
- Delete: `kernel/eng-brick/src/config.rs`
- Modify: `kernel/eng-brick/src/lib.rs`, `kernel/eng-brick/src/manifest.rs`, `kernel/eng-brick/src/resolve.rs`, `kernel/eng-brick/src/link.rs`
- Test: `kernel/eng-brick/tests/manifests.rs`, `kernel/eng-brick/tests/link.rs`, `kernel/eng-brick/tests/resolve.rs`, `kernel/eng-brick/tests/control.rs`
- Modify: `testing-suite/bricks/checker/{src/lib.rs,brick.toml}`, `testing-suite/bricks/spawner/{src/lib.rs,brick.toml}`, `testing-suite/bricks/weapon/{src/lib.rs,brick.toml}`, `testing-suite/bricks/collision/src/lib.rs`, `testing-suite/bricks/screen/src/lib.rs`, `testing-suite/bricks/faulty/src/lib.rs` (closure signatures only), `testing-suite/scenarios/src/lib.rs`, `testing-suite/scenarios/src/entities.rs`
- Regenerate: `testing-suite/scenarios/tests/fight.txt`

**Interfaces:**
- Consumes: Task 1's write-only `Control` and `ControlBus`.
- Produces:
  - `link(game: &GameManifest, bricks: &[NativeBrick]) -> Result<LinkedGame, ManifestError>` — no launch argument.
  - `resolve(game: &GameManifest, available: &[impl Borrow<BrickManifest>]) -> Result<Plan, ManifestError>` — no launch argument.
  - `Plan::bricks()` returns `&BTreeMap<String, Version>`; `PlannedBrick` is deleted.
  - `NativeBrick::new(file: &str, manifest: &str, register: impl Fn(&mut eng_core::Brick) -> Result<(), ManifestError> + 'static)`.
  - `lib.rs` no longer exports `Config`, `ConfigField`, `ConfigType`, `ConfigValue` or `Settings`; `ManifestError::config` and the `brick.invalid_config` code are gone.
  - New exported events in the suite: spawner `Cast {}`, `Casted { place: u64, health: i64 }`; weapon `Aim {}`, `Aimed { bullets: u64 }`; checker `Census {}`, `Counted { souls: u64 }`.

- [x] **Step 1: Write the failing rejection tests**

In `tests/manifests.rs`, add `a_brick_cannot_declare_settings`: (a) a brick.toml with a `[config.enabled]` table is rejected with `brick.invalid_manifest` and a hint that values belong in entities; (b) a game.toml with `[bricks.test-switch.config]` is rejected the same way; (c) a game.toml with inline `config = { enabled = true }` inside a `[bricks.test-switch]` table is rejected the same way.

- [x] **Step 2: Run them to verify they fail**

Run: `cargo test -p eng-brick --test manifests a_brick_cannot_declare_settings`
Expected: FAIL — all three parse cleanly today.

- [x] **Step 3: Remove config from the manifests and resolver**

In `manifest.rs`, keep a private `config` key in `BrickData` and `GameBrick` only so validation can reject it with the tailored error and hint ("A brick holds no values. Put the setting in an entity of the game; the brick asks for it with an event."). Delete `RawConfigField`, `ConfigField` usage, `BrickManifest::config`, `merge_config` and the `GameBrick.config` merge input. In `resolve.rs`, drop the `launch` parameter and the merged config, delete `PlannedBrick`, and switch the startup/draw phase-move error in `adjust` from `ManifestError::config` to `ManifestError::manifest` (code `brick.invalid_manifest`, same message and hint). Delete `config.rs` and the `lib.rs` re-exports listed above.

- [x] **Step 4: Remove Settings from linking**

In `link.rs`, delete the `Settings` struct, the `Register` type's second parameter, the `settings` construction in `link`, and the `launch` parameter of `link`. Rewrite the `link` doctest to the spec's wind example: the brick sends `HowHard`, reads `Blows` answers and sends `Gust`, the game links with no launch argument, and the kite reacts to `Gust`. Rewrite the `NativeBrick::new` doc example signature likewise.

- [x] **Step 5: Update eng-brick tests**

Delete `merges_defaults_game_and_launch_per_field`, `rejects_bad_config_defaults_and_overrides_without_coercion` (tests/manifests.rs), `config_reaches_the_brick_and_launch_beats_the_game`, `every_setting_type_reaches_a_system` (tests/link.rs), `launch_config_beats_the_game_which_beats_the_default` (tests/resolve.rs). Rewrite `parses_full_brick_contract_and_game_overrides` without config. Strip `[config]` and `effect = "read"` entries from every fixture and drop the launch argument from every `resolve`/`link` call. Run: `cargo test -p eng-brick`. Expected: PASS.

- [x] **Step 6: Migrate the checker brick**

`brick.toml`: delete `[config.at_start]`; add `[events.Census]` and `[events.Counted.fields]` with `souls = "u64"`; `systems.roll` sends `["checker/Roll", "checker/Census"]`; `systems.count` receives `["checker/Here", "checker/Counted"]`. In `lib.rs`: publish both new events, drop the `Settings` parameter, and in `count` read this tick's `Counted` answer for `souls` where `at_start` was used (exactly one arrives per tick from tick 3; missing is `checker.rule_broken`). The tick arithmetic and `tick < 3` guard are unchanged.

- [x] **Step 7: Migrate the spawner brick**

`brick.toml`: add `[events.Cast]` and `[events.Casted.fields]` (`place = "u64"`, `health = "i64"`); `systems.call` sends `["spawner/Cast"]`; add `systems.raise` with `phase = "simulate"`, `receives = ["spawner/Casted"]`, `sends = ["spawner/Due"]`. In `lib.rs`: delete `TARGETS`; `call` sends `Cast {}`; new `raise` sends one `Due` per `Casted` answer, logging `What::Sent(Label::Order)` per `Due` exactly as today.

- [x] **Step 8: Migrate the weapon brick**

`brick.toml`: add `[events.Aim]` and `[events.Aimed.fields]` (`bullets = "u64"`); add `systems.aim` with `phase = "prepare"`, `sends = ["weapon/Aim"]`; `systems.fire` and `systems.burst` receive `["weapon/Aimed"]`. In `lib.rs`: delete `SHOTS`; `aim` sends `Aim {}`; for each `Aimed` answer, `fire` sends one `Fired` when `bullets > 0` and `burst` sends `bullets - 1` `Fired`, keeping `burst` after `fire`. Every `Fired` still logs `What::Sent(Label::Order)` exactly as today, or the checker's count of created entities breaks.

- [x] **Step 9: Drop the Settings parameter everywhere else**

In `collision`, `screen` and `faulty` bricks, change the register closure to take only `&mut eng_core::Brick`. Nothing else in them changes.

- [x] **Step 10: Add the director entity**

In `testing-suite/scenarios/src/entities.rs`, add:

```rust
struct Director {
    targets: Vec<(u64, u64, i64)>, // tick, place, health
    shots: Vec<(u64, u64)>,        // tick, bullets
    souls: u64,
    log: Environment,
}
```

The tables are today's values re-keyed one tick later, because the director's first reaction happens at the end of tick 2: targets `(2, 10, 2), (2, 15, 2), (2, 20, 2)`; shots `(3, 2), (4, 1), (5, 1), (8, 2), (9, 1), (10, 1), (13, 2), (14, 1), (15, 1), (31, 1)`. Reactions: on `Cast`, remove and answer one `Casted` per target whose tick is `me.tick()`; on `Aim`, the same per shot as `Aimed { bullets }`; on `Census`, answer `Counted { souls: self.souls }`; plus the shared `answer` reaction for `Roll`. Register with `uses(spawner::NAME).uses(weapon::NAME)` and `at_start(Director { ..., souls: 2, log })` in `define`. `souls` is 2 because the game starts with the board and the director.

- [x] **Step 11: Update the scenarios**

In `testing-suite/scenarios/src/lib.rs`: drop the `[bricks.checker.config]` block from `GAME`, drop the `BTreeMap` import and launch argument in `link_game`, and update `any_phase` to `spawner: ["call", "raise"]` and `weapon: ["fly", "fire", "burst", "aim"]`. In `failing_entity`, the first `Fired` now reaches the mine at the end of tick 6 (aim tick 3, answer end of 4, `Fired` sent 5, delivered 6): change `faulty::fail(me.tick(), 3)` to `6` and the asserted tick from `Some((None, 3))` to `Some((None, 6))`. Confirm by running; adjust only this pair if the trace disagrees.

- [x] **Step 12: Run the suite and regenerate the golden frames**

Run: `cargo test -p testing-suite`. `the_fight_draws_the_same_frames` must FAIL against the old golden. Regenerate `testing-suite/scenarios/tests/fight.txt` with `cargo run -p testing-suite` (per the test's own instructions) and inspect the diff: marks, hits and deaths unchanged, only ticks shifted. Totals stay `24 / 3 / 3 / 3`. If any hit or death count changed, the migration broke timing relationships — fix it, don't accept the new golden.

- [x] **Step 13: Verify and commit**

Run `bash checks/verify.sh`. Expected: all gates pass, including the rejection tests from Step 1 and the regenerated frames. Commit:
`git commit -m "Remove brick settings; settings are entities"`

### Task 3: Record the decision and fix every document

**Files:**
- Modify: `docs/wiki/decisions.md`, `docs/wiki/kernel.md`, `docs/wiki/traceability.md`, `docs/hld/marrow-mvp.md`, `docs/lld/02-brick-system.md`, `docs/lld/08-input-replay.md` (line 9), `docs/lld/11-gameplay.md` (line 19), `docs/lld/15a-build-orchestration.md` (line 9), `docs/TASKS.md`, `docs/rust-guardrails.md` (line 75), `AGENTS.md`
- Modify: doc comments in `kernel/eng-core/src/runtime.rs`, `kernel/eng-core/src/ecs/adapter/system.rs` (including the `on_unimplemented` message), `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/ecs/adapter/entity.rs`

**Interfaces:**
- Consumes: Tasks 1 and 2 merged state.
- Produces: decision D055; no document or example teaches brick settings.

- [x] **Step 1: Record D055 and correct the superseded decisions**

In `docs/wiki/decisions.md`, add exactly this record and a Bricks-table entry:

```markdown
## D055

- **Title:** Bricks have no settings; settings are entities
- **Recorded:** 2026-12-24
- **Status:** Accepted
- **Source:** Ben in chat on 2026-12-24: "Bricks have no settings. A brick can't hold a value, and it can't even recommend a default. Settings are an entity like any other. It holds its own values and changes them itself when an event tells it to. If a brick needs a value, it asks with an event and the entity answers with one, the way collision already asks where things are." First values come from the game's code, and whoever launches the game changes them through write controls. Fixed constants a brick's logic is made of stay in its systems; tables of content move into entities.
- **Decision:** Remove `[config]` from `brick.toml`, `[bricks.<name>.config]` from `game.toml` and the launch values. A manifest that declares settings is rejected with `brick.invalid_manifest` and a hint that values belong in entities. Native bricks no longer receive `Settings`; the register closure takes only `&mut Brick`. Read controls are removed; write controls are unchanged and are how a launcher changes a setting.
- **Why:** Settings were the last state outside entities, which broke the rule that all state lives in entities and would have needed saving for replay. A default inside a brick is content a game cannot tune without rebuilding the brick.
- **Impact:** Corrects [D031](#d031), [D034](#d034) and [D038](#d038) (no config to declare, validate or merge), [D042](#d042) (a brick keeps nothing between ticks; no `&'static str` text settings), the settings comparison of [D044](#d044), the read half of [D045](#d045), the approval of both in [D043](#d043), the note in [D019](#d019) that systems may capture settings (fixed constants only), and the fixed tables of [D052](#d052), which move into entities. The `brick.invalid_config` code is retired. The testing suite's director entity shows the pattern.
```

Append one correcting sentence to each of D019, D031, D034, D038, D042, D043, D044, D045 and D052 naming D055, preserving the original text. Do not rewrite history; correct by reference.

- [x] **Step 2: Fix the teaching documents**

`AGENTS.md`: in the brick contract paragraph, drop "typed config with defaults" and the read-control sentence; keep the write-control sentence; in the rules for brick code change "A system may hold only `Copy` settings" to fixed `Copy` constants. `kernel.md` lines 75-100: rewrite the no-memory, resolution and control paragraphs without settings, merged config or reads. `hld/marrow-mvp.md` lines 251, 286-287, 303, 321 and 394: remove brick config from the examples and command descriptions; game-level settings as scene data stay. `TASKS.md` lines 56 and 70, `rust-guardrails.md` line 75, `lld/08-input-replay.md` line 9 ("project/config identity" becomes project identity), `lld/11-gameplay.md` line 19 (drop "config defaults"), `lld/15a-build-orchestration.md` line 9 (drop "effective config"). Kernel doc comments and the `on_unimplemented` message: "Copy settings" becomes fixed `Copy` constants.

- [x] **Step 3: Flip LLD 02 to built**

In `docs/lld/02-brick-system.md`: mark the second revision approved by Ben on 24 December 2026 ([D055](../wiki/decisions.md#d055)) (drop "awaiting Ben's approval"), set the settings rows in the state and failures tables and build-order item 4 to Done/Built.

- [x] **Step 4: Update the traceability log**

Add today's section to `docs/wiki/traceability.md` recording this session faithfully: Ben's rule, the two questions and their answers, the LLD approval, and what the implementation changed. Follow the existing day-entry format.

- [x] **Step 5: Verify and commit**

Run `bash checks/verify.sh` (the wiki checks validate record structure and links). Commit:
`git commit -m "Record D055 and stop teaching brick settings"`

---

## Self-review notes

- Spec coverage: item 1 (rejection) in Task 2 Steps 1-3; item 2 (no Settings) in Task 2 Step 4; item 3 (no read controls) in Task 1; item 4 (settings entity in the suite) in Task 2 Steps 6-12; item 5 (rejection tests) in Task 2 Steps 1-2; item 6 (decision and docs) in Task 3.
- Type consistency: `Casted`/`Aimed`/`Counted` field types match `publish!`'s plain-value rule; `Counted.souls` is `u64` because TOML-era `u64` quoting died with config and events never carry TOML.
- Proportion: bodies are left to the implementer except the `Director` data shape, the re-keyed tables and the decision text, which the spec does not pin.
