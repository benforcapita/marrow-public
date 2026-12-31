# Input and Replay Implementation Plan

> **For agentic workers:** Implement this plan task-by-task in the main session, following [How we build](../../AGENTS.md#how-we-build): aba-b phase 3 (Build), test first, with a fresh agent trying to break the work (phase 4) at the end of each PR. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Keys and the mouse move a game through a separate input brick, a picture shows the newest state, and everything sent to a game can be saved and played again exactly.

**Architecture:** `draw` reads the events sent in the latest tick. The host reports each key that is down through controls, an entity sends its bindings, and the `input` brick answers with actions. `eng-control` wraps the running game in `Recorded`, which every control call passes through, so it can write the calls to a file and feed them back.

**Tech Stack:** Rust 2024, the pinned `winit`, `serde` and `serde_json`. No new external dependencies.

**Spec:** [LLD 08](../lld/08-input-replay.md). Ben approved both on 2026-12-30 ([D082](../wiki/decisions.md#d082)).

## Global Constraints

- **Tests first.** In each task, write the test, run it and see it fail for the reason given, then write the code. Commit the two together, because `verify.sh` must pass on every commit.
- The kernel changes are what `draw` reads, and the check of manifests of [D083](../wiki/decisions.md#d083). If another seems needed, stop and ask Ben.
- The brick remembers nothing, and names no action, entity or game. It uses `eng-core` and `eng-brick` only.
- `eng-control` never depends on `eng-platform`, `eng-gpu` or a brick.
- Device input reaches a game only through controls, never through `run_with_input`.
- Nothing runs before the whole recording is checked. A refused replay leaves the game at tick 0.
- Run `bash checks/verify.sh` before each commit. If the LLD changes, run `checks/vision review 08` again and show Ben.
- Each PR stops for Ben's written approval.

## Review Focus

1. **A `draw` that fails** loses its error behind a later one. Pinned in Task 1. The state of the lists after it cannot be seen, because a failed game refuses every call.
2. **A quick double tap** loses its second press, or two keys that change in one tick swap places. Pinned in Task 3.
3. **A window that fails or closes** loses the recording, because the game is dropped before the file is written. Pinned in Task 9.
4. **A hand-written file with a huge `to` or `end`** fills the memory before the first tick. Pinned in Task 7.
5. **A `ctl` for a future tick,** queued before the replay reaches it, is saved in another order than it was played. Pinned in Task 6.

## File Structure

- **PR 1**
  - Modify: `kernel/eng-core/src/events.rs`, `kernel/eng-core/src/ecs/adapter.rs`, `kernel/eng-core/src/ecs/adapter/system.rs`, `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/src/runtime.rs`, and the tests, texts and documents that name the old tick
- **PR 2**
  - Create: `bricks/input/Cargo.toml`, `bricks/input/src/lib.rs`, `bricks/input/src/keys.rs`, `bricks/input/tests/actions.rs`, `testing-suite/scenarios/src/walk.rs`, `testing-suite/scenarios/tests/walk.rs`
  - Modify: `bricks/input/brick.toml`, `engine/eng-platform/src/input.rs`, `engine/eng-platform/src/windowed.rs`, `testing-suite/scenarios/src/gpu.rs`, `testing-suite/scenarios/src/retro.rs`, `Cargo.toml`, `checks/architecture.py`, `checks/mutants.sh`
  - Remove: `testing-suite/bricks/keys/`
- **PR 3**
  - Create: `tools/eng-control/src/recording.rs` (the wrapper and the file), `tools/eng-control/src/replay.rs` (the command), `tools/eng-control/tests/recording.rs`, `tools/eng-control/tests/replay.rs`, `testing-suite/scenarios/tests/replay.rs`
  - Modify: `tools/eng-control/src/capture.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-cli/src/lib.rs`, `testing-suite/scenarios/src/main.rs`, `docs/lld/03-control-api.md`

---

## PR 1: pictures without a wait

### Task 1: `draw` reads the newest events

**Files:** the kernel files above, `kernel/eng-core/tests/every_tick.rs`, `kernel/eng-core/tests/kernel.rs`

**Interfaces:**
- Produces: no new name. `Reader<T>` in a `draw` system holds what was sent during the latest tick. `Writer<T>` holds `&mut Vec<T>`, and the type `Stamped` is gone.

- [x] **Step 1: Change the four tests that pin the old tick.** In `every_tick.rs`, the draws after ticks 1 to 5 are `[1], [1], [2], [2], [2]` when `Move` arrives in tick 3; a still hero is drawn as `[1]` after each of four ticks; one that leaves in tick 3 gives `[1], [1], [], [], []`; one born in tick 3 gives `[], [], [], [9], [9], [9]`. `drawing_reads_the_latest_tick_however_often_it_runs` becomes `drawing_reads_what_the_latest_tick_sent_however_often_it_runs`. With a startup event of 9, its draws are `[9], [1], [1], [4], [5]`.
- [x] **Step 2: Add three tests.**
  - `drawing_does_not_wait_for_the_next_tick_and_everyone_else_does`: a brick sends `Number { value: tick }` in `react`. After tick 3 `draw` reads 3, while the phases and an entity read 2 in tick 3 and 3 in tick 4.
  - `what_the_host_sends_reaches_the_tick_and_not_the_drawing`: a `Number` sent through `run_with_input` in tick 3 reaches the phases in tick 3, and no draw.
  - `a_failed_drawing_keeps_its_own_error`: a draw system fails with `fixture.failure`. The error has that cause, and the next `run` returns `runtime.failed`.
- [x] **Step 3:** `cargo test -p eng-core` fails in the four changed tests and in the first two new ones, each with a value from one tick earlier. `a_failed_drawing_keeps_its_own_error` already passes and guards Step 4.
- [x] **Step 4: Implement.** `Sent<T>` becomes `Vec<T>`, so both lists have one type. `Runner::draw` exchanges `Sent<T>` and `Arrived<T>` of every channel with `std::mem::swap`, runs the schedule, and exchanges them again before it returns the result. Update the documentation of `Reader`, `Runtime::draw` and `Me::send`.
- [x] **Step 5:** `cargo test -p eng-core -p eng-brick` and the nightly documentation tests pass. Commit with Task 2.

### Task 2: everything that names the old tick

**Files:** `bricks/render-retro/tests/flat.rs`, `bricks/render-retro/tests/enlarge.rs`, `bricks/render-retro/tests/maps_and_text.rs`, `testing-suite/bricks/checker/src/lib.rs`, `testing-suite/scenarios/tests/fight.txt`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/tests/retro.rs`, `tools/eng-control/src/capture.rs`, `tools/eng-control/tests/capture.rs`, `engine/eng-gpu/src/picture.rs`, `docs/wiki/kernel.md`, `docs/lld/01-kernel-runtime.md`, `docs/lld/07-render-retro.md`

- [x] **Step 1:** Before the change, capture `flat` and `deep` at 2, 60 and 120 on `main` into `target/before/`.
- [x] **Step 2: Change the expectations first.** `TICKS` in `retro.rs` becomes `[1, 59, 63, 119, 123]` with the same pixels. The checker expects marks in the picture of the tick that sent them. `fight.txt` shows each picture one line sooner. The three renderer tests expect their pictures one tick sooner. The text for frame 0 says "The first one is usually at tick 1". Remove the case of `flat` at frame 1 from `a_wrong_call_of_the_suite_fails_with_a_code`: that frame now has a picture, and `a_tick_without_a_view_has_no_picture` covers the error.
- [x] **Step 3:** With Task 1 in place, `cargo run -p testing-suite` passes every scenario. Regenerate nothing by hand but `fight.txt`, and read its difference: only the drawn tick may move.
- [x] **Step 4:** Capture at 1, 59 and 119. `cmp` finds each file equal to that of 2, 60 and 120 in `target/before/`. Put the result in the PR.
- [x] **Step 5:** Update the documents, and remove the note in [D051](../wiki/decisions.md#d051) that the code still follows it. `bash checks/verify.sh`, `checks/mutants.sh`. Commit and open the PR. **Stop for Ben.**

---

## PR 2: the input brick

### Task 3: input for one tick

**Files:** `engine/eng-platform/src/input.rs`, `engine/eng-platform/src/windowed.rs`, `engine/eng-platform/tests/input.rs`

**Interfaces:**
- Produces:
  - `enum DeviceInput { Pointer { x: f32, y: f32, width: u32, height: u32 }, Key { key: &'static str, pressed: bool, changed: bool } }`
  - `InputCapture::tick(&mut self) -> Vec<DeviceInput>`, which replaces `drain`; `InputCapture::resized(&mut self, width: u32, height: u32)`
  - `key_names() -> impl Iterator<Item = &'static str>`: every `RawKeyCode` but `Unidentified`, then `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack`, `MouseForward`
  - `turn: impl FnMut(&mut R, &[DeviceInput]) -> Result<(), PlatformError>`, called once for each due tick

- [x] **Step 1: Write the failing tests.** Below, `D+` is `KeyD` pressed and changed, `D=` pressed and not changed, `D-` released and changed.

  | Test | Captured, with `tick()` at each bar | Ticks |
  | --- | --- | --- |
  | `a_held_key_is_reported_on_every_tick` | D down, bar, bar, bar, D up, bar, bar | `[D+] [D=] [D=] [D-] []` |
  | `a_tap_between_two_ticks_is_not_lost` | D down, D up, bar, bar, bar | `[D+] [D-] []` |
  | `a_double_tap_keeps_both_presses` | D down, up, down, up, four bars | `[D+] [D-] [D+] [D-]` |
  | `held_keys_come_before_changes_in_their_order` | D down, A down, bar, S down, D up, bar | `[D+ A+] [A= S+ D-]` |
  | `a_waiting_change_does_not_hold_back_another_key` | D down, D up, A down, bar, bar | `[D+ A+] [A= D-]` |
  | `losing_the_focus_releases_every_key_once` | D and `MouseLeft` down, bar, `release_all` twice, bar, bar | `[D+ MouseLeft+] [D- MouseLeft-] []` |
  | `only_the_last_place_of_the_pointer_counts` | resized to 640x360, D down, moved to (1, 1), moved to (7, 9), bar, bar | `[Pointer 7 9 640 360, D+] [D=]` |
  | `a_click_keeps_its_place_and_later_movement_waits`, added for [D084](../wiki/decisions.md#d084) | moved to (10, 10), `MouseLeft` down, moved to (50, 10), D down, moved to (90, 10), bar, bar | `[Pointer 10 10, MouseLeft+ D+] [Pointer 90 10, MouseLeft= D=]` |
  | `a_key_without_a_name_is_left_out` | `Unidentified` down, mouse button `Other(9)` down, bar | `[]` |

  Key repeats and synthetic presses stay filtered. Move the present tests from `drain` to `tick`. Added while building: another window size reports the pointer again, because the same place in it is another place in the picture.
- [x] **Step 2:** `cargo test -p eng-platform --test input` fails to compile: no method `tick`.
- [x] **Step 3: Implement.** Keep one list of keys that were reported as down, in the order of their press, beside the waiting facts. In a tick, take the first waiting change of each key and leave its others.
- [x] **Step 4:** The window calls `resized` with its real size, and `turn` once per due tick. Adapt the callers in `gpu.rs` and `retro.rs`. `cargo test -p eng-platform` passes. Commit.

### Task 4: `bricks/input`

**Files:** `bricks/input/`, `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `checks/mutants.sh`, `tools/eng-control/tests/graph_model.rs`

**Interfaces:**
- Produces: `input::brick() -> Result<NativeBrick, ManifestError>`, `input::NAME`, `input::KEYS: &[&str]`, and the events `Key { key: String, pressed: bool, changed: bool }`, `Pointer { x: f32, y: f32, width: u64, height: u64 }`, `Bind { key: String, action: String }`, `Action { action: String, pressed: bool, changed: bool }`. Controls `key`, `pointer` and `press-action`, all exported by the capability `input`.

- [x] **Step 1: Write the failing tests** in `actions.rs`. One entity sends the bindings of the case on every tick, another keeps each `Action` with its tick. Keys go in through `cap:input/key`. `right` is bound to `KeyD` and `ArrowRight`, `jump` to `Space`.

  | Keys in tick 5 | Actions in tick 6 |
  | --- | --- |
  | `D+` | `right+` |
  | `D=` | `right=` |
  | `D-` | `right-` |
  | `D= ArrowRight+`, `D= ArrowRight-`, and `D- ArrowRight+` | `right=` |
  | `D- ArrowRight-` | `right-` |
  | `Space+ D+` | `right+ jump+`, in the order of the bindings |
  | `KeyQ+` | None |

  More cases: `D+` with the binding sent by two entities gives one `right+`. When the binding of `right` moves to `KeyF` while `KeyD` is down, no action follows, and `F=` then gives `right=`. `press-action` in tick 5 reaches the entity in tick 5. A `Pointer` reaches an entity unchanged. A `Bind` of `Spacebar` stops the game with the cause `input.unknown_key`, whose message names it. A tick without a `Bind` sends nothing.
- [x] **Step 2:** `cargo test -p input` fails: there is no such package.
- [x] **Step 3: Implement** `map` as the LLD describes, with the names in `keys.rs`. Replace `ActionState` and `poll` in `brick.toml` and set `status = "in-progress"`. `architecture.py` allows `input` only `eng-core` and `eng-brick`, and its test rejects `input -> eng-platform`.
- [x] **Step 4:** The tests pass, and `graph_model.rs` expects a crate for `input`. Commit.

### Task 5: `walk`, `play` with keys, and the proof of PR 2

**Files:** `testing-suite/scenarios/src/walk.rs`, `testing-suite/scenarios/tests/walk.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/gpu.rs`, `testing-suite/bricks/keys/`, `docs/lld/06-platform.md`, `docs/wiki/kernel.md`

**Interfaces:**
- Consumes: `DeviceInput`, `input::brick`
- Produces: the game `walk` in `GAMES`, and `retro::press(runtime: &mut LinkedRuntime, inputs: &[DeviceInput]) -> Result<(), EngineError>`, which sends them for the next tick

`walk` uses the content of `flat`. Its entities are `controls` (the bindings), `hero` (`x`, `y`, `rise`), `mark` (a block of text where the player clicked, because only text is placed in the picture and not in the world), the level and the camera. `KeyD` and `KeyA` walk one pixel per tick, `Space` jumps once per press, `KeyR` moves `right` from `KeyD` to `KeyF`, and `MouseLeft` places the mark. Her walking frame follows `x`, so her place alone decides the picture.

- [x] **Step 1: Write the failing tests.**
  - `a_key_moves_the_hero_and_the_picture_of_that_tick_shows_it`: `KeyD` is down from tick 5. The hero is at her first place after tick 5 and one pixel to the right after tick 6. The picture after tick 6 differs from that after tick 5, and stays the same one tick later, when she stands still.
  - `holding_walks_and_releasing_stops`: down from tick 5 to 14 and released in 15 moves her exactly 10 pixels.
  - `a_jump_needs_a_new_press`: `Space` held for 100 ticks gives one jump.
  - `a_key_can_change_its_meaning_while_it_is_down`: after `KeyR`, the held `KeyD` stops moving her within two ticks, and `KeyF` walks.
  - `a_click_finds_its_place_in_the_picture`: a click at window pixel (500, 350) puts the mark at picture pixel (160, 90) in windows of 1000x700 and at the matching pixel in 320x180.
  - `a_click_counts_where_it_happened_while_the_mouse_moves_on`: added after the review. The pointer of the next tick must not move the click.
  - `a_click_beside_the_picture_leaves_the_mark_where_it_is`: added after the review. A click on the black border changes nothing.
  - `the_brick_knows_every_key_of_the_platform`: `input::KEYS` and `key_names()` hold the same names.
- [x] **Step 2:** They fail: there is no game `walk`.
- [x] **Step 3: Implement.** `play` sends each tick's input with `press`. The GPU fixture uses the `input` brick with the arrow keys bound, and moves on `pressed` with `changed`. Remove `testing-keys` and every mention of it in code and present-day documents.
- [x] **Step 4:** Under `ENG_WINDOWED_PROOF=1` the windowed proof moves the marker with the scripted key. On macOS, open `play --game walk`, send keys through the system, and look at the window.
- [x] **Step 5:** Capture `walk` before and after a walk. `bash checks/verify.sh`, `checks/mutants.sh`. Open the PR with the pictures, build time, dependencies and binary size. **Stop for Ben.**

---

## PR 3: record and replay

### Task 6: `Recorded` and `record`

**Files:** `tools/eng-control/src/recording.rs`, `tools/eng-control/src/lib.rs`, `tools/eng-control/src/capture.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/tests/recording.rs`, `testing-suite/scenarios/src/retro.rs`

**Interfaces:**
- Produces:
  - `Recorded::new(runtime: LinkedRuntime) -> Self`; `runtime(&self) -> &LinkedRuntime`
  - `call(&mut self, address: &str, tick: Tick, params: &Value) -> Result<(), EngineError>`
  - `step(&mut self) -> Result<(), EngineError>`; `draw(&mut self) -> Result<(), EngineError>`
  - `record(&self, out: &Path) -> Result<Value, EngineError>`
  - `fingerprint(entities: &[EntitySnapshot]) -> String`
  - `capture`, `camera` hosts and `retro::press` take `&mut Recorded` instead of `&mut LinkedRuntime`

- [ ] **Step 1: Write the failing tests** with a small game whose brick has one control `push { amount: i64 }`.
  - `a_recording_has_these_lines`: pushes of 2 in ticks 3, 4 and 5 and of 7 in tick 5, ended at tick 8, give exactly the header, a line from 3 to 4, a line from 5 to 5 with both calls in order, and `{"end":8,"state":...}`.
  - `calls_are_saved_in_the_order_they_were_played`: a call for tick 9 made at tick 0, then one for tick 9 made at tick 8, stand in that order. A call for a tick after the end is not in the file. A refused call is not either.
  - `a_failed_game_is_recorded_with_its_tick_and_code`: `{"end":4,"failed":"runtime.entity_failed"}` when tick 4 fails.
  - `the_fingerprint_sees_every_change`: another value, kind, field name, field type, `-0.0` instead of `0.0`, `NaN`, and one entity more each change it. Moving text from a kind into its first field name does too. The same entities give the same text.
  - `a_file_is_whole_or_absent`: a folder that does not exist returns `io.failed`, and an older file stays when the write fails.
  - `a_game_that_already_ran_cannot_be_recorded`: `record.late_start`.
- [ ] **Step 2:** `cargo test -p eng-control --test recording` fails to compile.
- [ ] **Step 3: Implement.** `step` closes a tick: it takes the calls of that tick and either makes the last line longer or adds one. Serialize lines from structs, so the fields keep their order. The fingerprint writes the length before each text, a tag before each value, and the bits of each `f32`. Share the write-then-rename of `capture.rs`. The session holds a `Recorded`, so `ctl` cannot bypass it.
- [ ] **Step 4:** `cargo test -p eng-control` passes with the present session and capture tests unchanged but for the type. Commit.

### Task 7: `replay`

**Files:** `tools/eng-control/src/replay.rs`, `tools/eng-control/src/recording.rs`, `tools/eng-control/tests/replay.rs`

**Interfaces:**
- Consumes: `Recorded`, `TakePicture`
- Produces: `Order::parse(params: &Value) -> Result<Order, EngineError>` for `{ file, until?, frames?, out? }`; `replay(game: &mut Recorded, take: Option<&mut TakePicture>, order: &Order, stop: impl FnMut() -> bool) -> Result<Value, EngineError>`

- [ ] **Step 1: Write the failing tests.**
  - `a_replay_ends_the_same`: `{"tick":8,"same_end":true}`, and entities equal on every tick to those noted while recording.
  - `recording_a_replay_gives_the_same_bytes`.
  - `a_different_end_is_a_result`: with another number in `state`, `same_end` is `false`.
  - `a_file_written_by_hand_plays`: without `start` and `state` it runs, and `same_end` is `null`.
  - `a_failure_comes_back`: the recorded failure returns `same_end: true` with the error in `failed`. The game without the fault gives `same_end: false`. A failure that was not recorded is the error of the command.
  - `until_leaves_the_rest_waiting`: `until: 4`, then steps to 8, gives the same entities as the recorded game. `same_end` is `null`.
  - `every_broken_line_is_named`: an empty file; no header; `"recording": 2`; text that is not JSON; an unknown field; `from` 0; `from` after `to`; a line that overlaps the one before; `to` after `end`; nothing after the last call; a line after the end; both `state` and `failed`; an unknown control; a wrong type; a missing parameter. Each returns `replay.invalid_file` with its line, and the tick stays 0.
  - `another_start_is_refused`: `replay.different_start`. `a_game_that_ran_is_refused`: `replay.already_started`, also with a queued call at tick 0.
  - `arguments_must_fit_together`: `frames` without `out`, `out` without `frames`, a frame after `until`, `until` after the end, an unknown name.
  - `a_huge_file_costs_no_memory_before_it_runs`: a line up to `u64::MAX` with `until: 3` returns at once.
- [ ] **Step 2:** They fail to compile.
- [ ] **Step 3: Implement.** Check the file in one pass. Then `Recorded` keeps the lines and sends the calls of one tick in `step`, after those already queued for it. `stop` is asked before each tick; when it says yes, the result has the tick reached and `same_end: null`.
- [ ] **Step 4:** `cargo test -p eng-control --test replay` passes. Commit.

### Task 8: the two commands

**Files:** `tools/eng-control/src/session.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-cli/src/lib.rs`, `tools/eng-cli/tests/cli.rs`, `tools/eng-control/tests/session.rs`, `docs/lld/03-control-api.md`

**Interfaces:**
- Produces: `record { out }`, valid when paused or failed; `replay { file, until?, frames?, out? }`, valid when paused, and offline only through a host with a game. `eng record --out FILE` and `eng replay --file FILE [--until N] [--frames N,N --out DIR]`, each with `[--connect HOST:PORT]`.

- [ ] **Step 1: Write the failing tests.** A session records after a failed tick and returns the path and tick. `record` while running returns `session.invalid_state`, and offline `session.not_running`. Stock `eng replay` returns `replay.no_game`. A `pause` sent during a long replay stops it, and the session is paused at the tick it reached. A replay longer than 10,000 ticks finishes. Repeated and missing flags return the codes of the LLD. The schema and the MCP tools list both commands.
- [ ] **Step 2: Implement.** `stop` looks for a waiting `pause` or `shutdown`, as `step` does.
- [ ] **Step 3:** `cargo test -p eng-control -p eng-cli`. Add both rows and the flags to LLD 03. Commit.

### Task 9: the whole proof, and closing the step

**Files:** `testing-suite/scenarios/src/main.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/tests/replay.rs`, `bricks/input/brick.toml`, `docs/TASKS.md`, `docs/README.md`, `docs/wiki/kernel.md`, `docs/wiki/traceability.md`

- [ ] **Step 1: Write the failing tests** in `replay.rs`.
  - `a_played_game_replays_without_a_window`: `walk` with walking, a jump, a changed binding and a click for 120 ticks. The replay has equal entities on every tick, and equal pictures at 1, 59 and 119.
  - `every_way_to_ask_replays_the_same`: the suite, JSON-RPC and MCP return the same JSON and write the same files.
  - `a_fixed_fault_ends_differently`: `walk` with the test brick `faulty` is recorded as it fails, fails again in its replay, and gives `same_end: false` without the brick.
  - `a_wrong_call_of_replay_fails_with_a_code`: each code of the LLD for the suite.
  - Under `ENG_WINDOWED_PROOF=1`, `play --game walk --record FILE` writes a file when it closes and when `turn` fails.
- [ ] **Step 2: Implement** `replay` and `play --record`. The window drops the game after a failure, so write the file inside the hook that failed.
- [ ] **Step 3:** On macOS, play `walk` in a window with keys sent through the system, close it, and replay the file: `same_end` is `true`.
- [ ] **Step 4:** Set `status = "implemented"` and update the documents. `bash checks/verify.sh`, `checks/mutants.sh`. Open the PR with a recording, its replay, build time, dependencies and binary size. **Stop for Ben.**

## Verification

- `bash checks/verify.sh` before each commit, and `checks/mutants.sh` before each PR
- `cargo run -p testing-suite`, and the windowed proof in CI
- `checks/vision status` says that LLD 07 and LLD 08 are reviewed
