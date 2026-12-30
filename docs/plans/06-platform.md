# Platform and GPU Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the main session, with one fresh reviewer at the end ([D046](../wiki/decisions.md#d046)). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build `engine/eng-gpu` (GPU session creation, the `GpuAccess` runtime-mediated handoff, offscreen target and readback, the keyed resource store, device-loss recovery, adapter selection and diagnostics) and `engine/eng-platform` (winit window lifecycle, fixed-tick pacing, raw input capture as data), plus the `testing-renderer` and `testing-keys` fixture bricks and the committed scenario proofs — with `eng-core`, `eng-brick`, `eng-control` and `eng-cli` code unchanged.

**Architecture:** `eng-gpu` and `eng-platform` live outside the kernel at `engine/` per [LLD 06](../lld/06-platform.md). GPU access changes hands once, at composition time, before `link()`: the runner calls `eng_gpu::Session::create(...)`, receives the `GpuAccess` answer and passes it into the renderer brick's constructor; draw systems capture it in closures. `GpuAccess` mirrors `testing-environment`'s `Environment`: a leaked `&'static` inner behind a `Mutex`, shared by `Copy` reference — the only shape that compiles under the brick no-memory rules, using the leak blind spot [D042](../wiki/decisions.md#d042) already documents. Renderer bricks issue every drawing call (naming pinned `wgpu` types inside the frame scope); `eng-gpu` issues bookkeeping only; `eng-platform` issues none. The kernel's only seams are `run_with_input` and `Runtime::draw`, both already shipped.

**Tech Stack:** Rust 2024 (workspace toolchain), `wgpu` and `winit` pinned exactly in the workspace manifest (selection rule: newest stable published at least 7 days before implementation, exact pins and written reasons in PR 1 — the project's first heavy dependencies, per principle 1), otherwise `std` only. Mesa lavapipe (`mesa-vulkan-drivers`) and xvfb on the Linux CI runner. Dylint project lints, Python 3.11+ verification scripts.

**Spec:** [docs/lld/06-platform.md](../lld/06-platform.md) (approved by Ben on 2026-12-28 with Q1=B; [D064](../wiki/decisions.md#d064), [D065](../wiki/decisions.md#d065)).

## Global Constraints

- Follow a two-PR stack: **PR 1** (`engine/eng-gpu`, the fixture bricks, the offscreen scenario proofs, architecture guardrails, and the lavapipe CI setup — no `winit`; fully headless-provable) and **PR 2** (`engine/eng-platform`, windowed lifecycle, pacing, raw input capture, the xvfb windowed proof, and step 06 doc closeout). Each PR is green on its own. PR 1 lands on the existing branch `platform/06-pr1`; PR 2 opens as `platform/06-pr2`.
- Write the failing test first for every behavior change. Per Ben's standing rule, every behavior, edge case, and QA finding gets a real committed regression test or guardrail in the repo. Run `bash checks/verify.sh` before every commit; never weaken a gate.
- No code changes in `eng-core`, `eng-brick`, `eng-control` or `eng-cli` in either PR. If implementation exposes a kernel seam the design missed, stop and ask Ben — that changes the approved LLD.
- Workspace lints apply everywhere, including both new crates: `unsafe_code = "forbid"`, `HashMap`/`HashSet`/`RandomState` forbidden (`BTreeMap`/`BTreeSet` only — the keyed store uses `BTreeMap`), `unwrap`/`expect`/`panic` denied. `eng-platform` is already in the lint `HOST` list; `eng-gpu` is **not**, so `eng-gpu` must never read a wall clock — pacing lives in `eng-platform` alone. No new lint exceptions.
- `wgpu` is the portable backend axis ([HLD](../hld/marrow-mvp.md)): no second backend, no GPU brick wrapper, no GPU facts/entity lane (not selected). No PNG encoding and no `eng capture` command — step 07.
- Adapter override environment variable, pinned name: `ENG_GPU_ADAPTER` — unset means auto (hardware preferred, software fallback allowed); `software` forces the software adapter; `none` behaves exactly as if no adapter exists. `none` is the test seam for the missing-adapter and simulation-immunity proofs, and the supported way to diagnose unsupported hosts.
- Never merge or push to `main`. Each PR stops for Ben's written approval.

## Review Focus

1. **The handoff seam:** GPU access types live only in `eng-gpu`. `testing-renderer` depends on `eng-gpu` and pinned `wgpu`, never on `eng-platform`; no other brick crate gains an `eng-gpu` edge; non-renderer crates never name `wgpu`. Enforced by `checks/architecture.py` entries plus `checks/test_architecture.py` fixtures (accepted and rejected cases). Pinned in Task 1.
2. **Frame scoping correctness:** `GpuAccess::frame(|frame| …)` is a no-op when dormant, suspended or zero-size; the frame's borrow cannot escape the scope (compile-fail doctest); the scope's end submits the encoder and, in windowed mode, presents. Drawing always reads the latest tick ([D028](../wiki/decisions.md#d028), [D051](../wiki/decisions.md#d051)). Pinned in Task 3.
3. **Pixel determinism:** offscreen target 64x36 RGBA8; readback strips `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT` row padding; two identical runs produce byte-identical frames; assertions compare exact bytes at exact coordinates, never fuzzy matches. Pinned in Task 4 and Task 6.
4. **Loss recovery:** the session retains CPU-side sources for every keyed resource; `Session::recreate()` (the real API `eng-platform` calls on suspension or device loss) drops all GPU objects and rebuilds lazily on next use; the frame after forced recreation is byte-identical to the frame before. Renderer brick code never branches on device health. Pinned in Task 4.
5. **Simulation-only immunity:** with `ENG_GPU_ADAPTER=none`, any adapter request fails — so a dormant `Session::create` plus a full scripted run succeeding under that override *proves* no adapter was ever requested. The missing-adapter offscreen case fails closed with `platform.no_adapter`, nonzero exit and no success payload. Pinned in Task 2 and Task 6.

## File Structure

- **PR 1 (`engine/eng-gpu`, fixture bricks, offscreen proofs, CI lavapipe):**
  - Modify: `Cargo.toml` (workspace members + pinned `wgpu`), `checks/architecture.py`, `checks/test_architecture.py`, `testing-suite/scenarios/Cargo.toml`, `testing-suite/scenarios/src/lib.rs` (register scenarios), `.github/workflows/guardrails.yml` (install `mesa-vulkan-drivers`; set the Vulkan ICD override for the scenario step)
  - Create: `engine/eng-gpu/Cargo.toml`, `engine/eng-gpu/src/lib.rs`, `engine/eng-gpu/src/error.rs`, `engine/eng-gpu/src/session.rs`, `engine/eng-gpu/src/access.rs`, `engine/eng-gpu/src/store.rs`, `engine/eng-gpu/tests/session.rs`, `engine/eng-gpu/tests/readback.rs`, `testing-suite/bricks/renderer/Cargo.toml`, `testing-suite/bricks/renderer/brick.toml`, `testing-suite/bricks/renderer/src/lib.rs`, `testing-suite/bricks/keys/Cargo.toml`, `testing-suite/bricks/keys/brick.toml`, `testing-suite/bricks/keys/src/lib.rs`, `testing-suite/scenarios/src/gpu.rs`
- **PR 2 (`engine/eng-platform`, windowed lifecycle, input capture, xvfb proof, doc closeout):**
  - Modify: `Cargo.toml` (workspace member + pinned `winit`), `checks/architecture.py`, `checks/test_architecture.py`, `.github/workflows/guardrails.yml` (xvfb for the windowed proof), `docs/lld/06-platform.md` (state flips), `docs/TASKS.md` (step 06 checkboxes), `docs/wiki/kernel.md` (audio device correction: step 11, not step 06), `docs/wiki/traceability.md` (merge rows), `docs/README.md` ("Next" line)
  - Create: `engine/eng-platform/Cargo.toml`, `engine/eng-platform/src/lib.rs`, `engine/eng-platform/src/error.rs`, `engine/eng-platform/src/lifecycle.rs`, `engine/eng-platform/src/pacing.rs`, `engine/eng-platform/src/input.rs`, `engine/eng-platform/src/windowed.rs`, `engine/eng-platform/tests/lifecycle.rs`, `engine/eng-platform/tests/pacing.rs`, `engine/eng-platform/tests/input.rs`, `testing-suite/scenarios/tests/windowed.rs`

---

## PR 1: `engine/eng-gpu`, fixture bricks and the offscreen proof

### Task 1: Workspace wiring, pinned `wgpu`, architecture guardrails, CI lavapipe

**Files:**
- Modify: `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `.github/workflows/guardrails.yml`
- Create: `engine/eng-gpu/Cargo.toml`, `engine/eng-gpu/src/lib.rs` (stub)

**Interfaces:**
- `ALLOWED_LOCAL` additions: `"eng-gpu": set()`; `"testing-renderer": {"eng-core", "eng-brick", "testing-environment", "eng-gpu"}` (its own explicit entry, listed after the uniform test-brick splat so it wins); `"testing-keys"` joins the uniform `TEST_BRICKS` set; `"testing-suite"` gains `"eng-gpu"`.
- CI installs `mesa-vulkan-drivers` and points `VK_DRIVER_FILES` at the lavapipe ICD for the testing-suite step, so the software adapter is always present in CI.

- [x] **Step 1: Write the failing architecture tests** — in `checks/test_architecture.py`, fixture tests proving: `eng-gpu -> eng-core` (and any local edge) is rejected; `testing-renderer -> eng-gpu` is accepted; `testing-spawner -> eng-gpu` (and every other uniform test brick) is rejected; `testing-suite -> eng-gpu` is accepted; `wgpu` appearing as a normal dependency of any non-renderer brick fixture is rejected.
- [x] **Step 2: Add the workspace member and pin `wgpu`** — exact version, default features minimized, reason written in the commit message and PR (project principle 1). Stub `engine/eng-gpu` compiles empty. Update `checks/architecture.py` so the new entries pass.
- [x] **Step 3: CI lavapipe** — install and wire the ICD override. *(Ruling recorded in `e3ce353`: the standalone adapter-listing probe could not exist while `eng-gpu` was a stub; `eng-gpu`'s own tests are the loud failure from task 2 on.)*
- [x] **Step 4: `cargo check -p eng-gpu --all-targets`, the architecture tests, then `bash checks/verify.sh`; commit.**

### Task 2: `Session::create` — modes, adapter selection, diagnostics

**Files:**
- Create: `engine/eng-gpu/src/error.rs`, `engine/eng-gpu/src/session.rs`, `engine/eng-gpu/tests/session.rs`

**Interfaces:**
- `GpuError { code: &'static str, message: String, hint: String }` carrying the `platform.*` codes from the LLD.
- `Mode`: `Dormant`, `Offscreen { width: u32, height: u32 }`.
- `Session::create(mode: &Mode) -> Result<Session, GpuError>`; dormant creation performs no adapter request and holds no GPU state beyond the mode.
- `ENG_GPU_ADAPTER` override honored first; then hardware preferred, software fallback allowed.

- [x] **Step 1: Write failing tests** — `Session::create(Offscreen)` with `ENG_GPU_ADAPTER=none` fails with `platform.no_adapter`, a hint naming software drivers or simulation-only runs, and no partial session; `Session::create(Dormant)` succeeds under the same override (this is the immunity mechanism); `Session::create(Offscreen)` with `ENG_GPU_ADAPTER=software` succeeds in CI and reports a software adapter.
- [x] **Step 2: Implement the minimum that passes** — instance/adapter/device/queue creation, offscreen target texture and readback buffer sized to the mode.
- [x] **Step 3: `cargo test -p eng-gpu`, then `bash checks/verify.sh`; commit.**

### Task 3: `GpuAccess`, frame scoping and the keyed store

**Files:**
- Create: `engine/eng-gpu/src/access.rs` (the planned `store.rs` was folded into it)
- Modify: `engine/eng-gpu/src/session.rs`, `engine/eng-gpu/tests/session.rs`

**Interfaces:**
- `Session::access(&self) -> GpuAccess` — a `Copy` handle (leaked inner behind a `Mutex`, mirroring `Environment`); multiple copies are equivalent.
- `GpuAccess::frame(&self, draw: impl FnMut(&mut Frame))` — no-op when dormant or zero-size; `Frame` exposes the pieces renderer code needs to issue drawing calls: the pinned-`wgpu` device/queue handles, the target view, the per-frame command encoder, and the keyed store. Scope end submits the encoder.
- `Frame::store` — keyed by stable `&'static str` keys the renderer supplies; lookup-or-create semantics; CPU-side sources retained for rebuild.
- Compile-fail doctest: the `Frame` borrow cannot escape the closure.

- [x] **Step 1: Write failing tests** — frame is a no-op in dormant mode (the closure never runs); frame is a no-op after resize to zero; the store returns the same resource across two frames; the compile-fail doctest fails compilation as written.
- [x] **Step 2: Implement the minimum that passes.**
- [x] **Step 3: `cargo test -p eng-gpu` including doctests, then `bash checks/verify.sh`; commit.**

### Task 4: Drawing, readback and loss recovery

**Files:**
- Modify: `engine/eng-gpu/src/session.rs`, `engine/eng-gpu/src/access.rs`
- Create: `engine/eng-gpu/tests/readback.rs`

**Interfaces:**
- `Session::readback(&self) -> Result<Vec<u8>, GpuError>` — synchronous helper: copies the offscreen target into the readback buffer, maps it, polls the device until complete, strips row padding, returns tightly packed RGBA8 bytes (`width * height * 4`).
- `Session::recreate(&self) -> Result<(), GpuError>` — the real loss/suspension recovery API: drops GPU objects, re-creates the device, invalidates keyed GPU resources; rebuild is lazy from retained CPU-side sources on next frame use.
- `platform.device_lost` only for unrecoverable loss; `platform.readback_failed` for copy/map failure.

- [x] **Step 1: Write failing tests** — a known solid-color write into the target reads back as exactly the written bytes; a patterned write at a known coordinate reads back exactly there and nowhere else (padding stripped); `recreate()` mid-sequence leaves the next frame byte-identical to the pre-loss frame; zero-size resize makes `frame` a no-op and `readback` fail closed rather than panic.
- [x] **Step 2: Implement the minimum that passes.**
- [x] **Step 3: `cargo test -p eng-gpu`, then `bash checks/verify.sh`; commit.**

### Task 5: The `testing-renderer` and `testing-keys` fixture bricks

**Files:**
- Create: `testing-suite/bricks/renderer/Cargo.toml`, `brick.toml`, `src/lib.rs`
- Created, then removed in [step 08](08-input-replay.md), whose `input` brick replaces it: the same three files in `testing-suite/bricks/keys/`
- Modify: `Cargo.toml` (members), `testing-suite/scenarios/Cargo.toml`

**Interfaces:**
- `testing-keys` declares one event and no systems: `Key { code: u64, pressed: bool }` — the vocabulary a harness injects through `run_with_input`. **Decision point:** if `link()` or the manifest validator rejects an events-only brick, stop and ask Ben before adding any system-shaped workaround; the intended answer is that vocabulary-only bricks are legal (the step-08 input brick is the same shape).
- `testing-renderer` mirrors `testing-screen`'s shape: `Refresh {}` sent from a `prepare` system; entities answer with `Paint { x: i64, y: i64, color: u64 }` (RGBA8 packed in the `u64`); the `draw` system `present` reads `Paint` answers, clears the target and draws one solid-color pixel-quad per answer through the frame scope, creating its one pipeline through the keyed store. Constructor: `renderer::brick(access: &GpuAccess) -> Result<NativeBrick, ManifestError>` — uniform across modes because dormant access no-ops.
- Fixture world, pinned: virtual target 64x36, one pixel per cell; static cells red at (8,8), green at (32,18), blue at (56,28); the white marker starts at (1,1); key codes 0/1/2/3 = left/right/up/down move the marker one cell per press.

- [x] **Step 1: Write failing tests** — `testing_keys::brick()` links in a minimal `game.toml` and `TickInput::send(Key { … })` is accepted by `run_with_input` (no `input.unknown_event`); `testing_renderer::brick(&access)` matches its manifest under linking ([D044](../wiki/decisions.md#d044)); a dormant-access draw is a clean no-op.
- [x] **Step 2: Implement the bricks.**
- [x] **Step 3: `cargo test` for the fixture crates, then `bash checks/verify.sh`; commit.**

### Task 6: The scenario proofs

**Files:**
- Modify: `testing-suite/scenarios/src/lib.rs` (register in `ALL`)
- Create: `testing-suite/scenarios/src/gpu.rs`, plus the fixture entity definitions the scenario composes (exercised by `testing-suite/scenarios/tests/kernel.rs` and `cargo run -p testing-suite`)

**Interfaces:**
- Four scenarios registered in `ALL`:
  1. **`input moves what the frame shows`** — compose the runtime-mediated handoff (create `Offscreen` session, pass access into the renderer constructor, `link`, `initialize`), inject `Key` presses at chosen ticks through `run_with_input` (right at tick 5; down at tick 8), draw after tick 10, readback; assert: red/green/blue pixels exact at their cells; the white pixel sits exactly at (2,2) — start (1,1) + right (visible after tick 6) + down (visible after tick 9) — and nowhere else; a second identical run is byte-identical.
  2. **`a simulation-only run never touches the GPU`** — dormant session, `ENG_GPU_ADAPTER=none`, full scripted run plus `draw()` calls succeed; since any adapter request fails under the override, success proves none happened.
  3. **`a missing adapter fails closed offscreen`** — `Offscreen` + override `none` fails with `platform.no_adapter` and no partial state.
  4. **`the frame survives device loss`** — draw frame A, `recreate()`, draw frame B, byte-identical.
- The scenario runner maps errors with the existing `text` helper; scenarios run inside `cargo run -p testing-suite` and inside `cargo test` as today.

- [x] **Step 1: Write the failing scenario tests** in `testing-suite/scenarios/src/gpu.rs`.
- [x] **Step 2: Implement the scenarios and entities the minimum way that passes.**
- [x] **Step 3: `cargo run -p testing-suite` green locally and in CI under lavapipe; `bash checks/verify.sh`; commit. PR 1 stops for Ben's written approval.**

---

## PR 2: `engine/eng-platform`, windowed lifecycle and input capture

### Task 1: `engine/eng-platform` scaffold, pinned `winit`, architecture entries

**Files:**
- Modify: `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`
- Create: `engine/eng-platform/Cargo.toml`, `engine/eng-platform/src/lib.rs`, `engine/eng-platform/src/error.rs`

**Interfaces:**
- `ALLOWED_LOCAL["eng-platform"] = {"eng-gpu"}`; `testing-suite` gains `"eng-platform"`; no other crate gains an `eng-platform` edge. `eng-cli`/`eng-control` do **not** depend on `eng-platform` in step 06 (CLI wiring is step 07).
- Exact `winit` pin with minimized features and a written reason in the PR.

- [x] **Step 1: Write the failing architecture tests** — `eng-platform -> eng-gpu` accepted; `eng-platform -> eng-core`, `eng-platform -> eng-brick`, `eng-platform -> eng-control`, `testing-renderer -> eng-platform` rejected; `testing-suite -> eng-platform` accepted.
- [x] **Step 2: Add the member and pin `winit`; stub compiles; verify and commit.**

### Task 2: Window lifecycle state machine

**Files:**
- Create: `engine/eng-platform/src/lifecycle.rs`, `engine/eng-platform/tests/lifecycle.rs`

**Interfaces:**
- `Lifecycle`: a pure state machine fed host window facts — resize (with zero-size meaning suspended), focus, close request — producing `Present`, `Suspended` or `Closing` decisions plus the surface actions `eng-gpu` must perform. Presentation is suppressed exactly while zero-size; close means finish the in-flight tick, drop surface and window, emit the final JSON run report, exit 0.

- [x] **Step 1: Write failing unit tests** — every transition pair, including resize-to-zero during a resize storm, close requested mid-tick, and re-show after suspend.
- [x] **Step 2: Implement the minimum; verify; commit.**

### Task 3: Fixed-tick pacing

**Files:**
- Create: `engine/eng-platform/src/pacing.rs`, `engine/eng-platform/tests/pacing.rs`

**Interfaces:**
- `Pacer`: accumulator pattern at 60 ticks per game second, fed a clock **as a parameter** so tests inject fake time; each loop turn reports how many ticks are due and whether a redraw should happen. Every wall-clock read lives here and only here (the lint's `HOST` exemption exists for exactly this).

- [x] **Step 1: Write failing unit tests** — zero elapsed means zero ticks; exactly one tick at 1/60 s; burst catch-up caps per turn (bounded so a stall cannot starve the loop); no drift accumulation across turns.
- [x] **Step 2: Implement the minimum; verify; commit.**

### Task 4: Raw input capture as data

**Files:**
- Create: `engine/eng-platform/src/input.rs`, `engine/eng-platform/tests/input.rs`

**Interfaces:**
- Documented raw data types: `RawKey { code: RawKeyCode, pressed: bool }` and `RawPointer { x: f32, y: f32, button: Option<PointerButton>, pressed: Option<bool> }` (keyboard and pointer only). A pure translation function from constructed `winit` event values into these types, plus `InputCapture::drain() -> Vec<RawInput>` drained strictly between ticks. Nothing is injected automatically; production injection is step 08.

- [x] **Step 1: Write failing unit tests** — keyboard press/release translate exactly; pointer motion and buttons translate exactly; drain order is capture order; draining twice yields the input once.
- [x] **Step 2: Implement the minimum; verify; commit.**

### Task 5: The windowed loop and the xvfb proof

**Files:**
- Create: `engine/eng-platform/src/windowed.rs`, `testing-suite/scenarios/tests/windowed.rs`
- Modify: `.github/workflows/guardrails.yml` (xvfb), `testing-suite/scenarios/src/lib.rs`

**Interfaces:**
- `run_windowed(...)`: creates the window on the main thread, hands its handle to `eng-gpu` for surface creation, builds the runtime-mediated composition the caller supplies, then runs the loop: pace ticks through `run_with_input` (translating drained raw input through the caller's injection hook — the harness-only seam), draw once per redraw request, obey `Lifecycle`. A caller-supplied **pilot** closure receives each frame number and may inject input, request resize or request close — the general control API the scripted proof uses; the default pilot only drains real input.
- The windowed proof scenario **`a window survives resize, suspension and a clean close`** runs only under `ENG_WINDOWED_PROOF=1` (set by CI under xvfb; printed as skipped otherwise — the proof is CI-only by nature, and the lifecycle logic it rests on is unit-tested everywhere): open, scripted resize, scripted zero-size suspension and re-show, scripted key presses whose effect is asserted through `Runtime::inspect()` on the marker entity, scripted close, final JSON report, exit 0.
- Real keyboard capture verified manually on macOS and noted in the PR; the unit-tested translation layer plus the scripted proof cover CI.

- [x] **Step 1: Write the failing tests** — scenario test file plus any loop-logic unit tests separable from a real window.
- [x] **Step 2: Implement the minimum that passes.**
- [x] **Step 3a: CI green under xvfb; `bash checks/verify.sh`; commit.**
- [x] **Step 3b: Local macOS manual keyboard pass recorded in the PR (or Ben's sign-off to drop it from LLD 06).** Done in [PR #56](https://github.com/benforcapita/marrow-public/commit/9c132eb38c3c575884b60f1c22242310ff8a9ff4). A tool sent the key events at the macOS level and nobody typed them; Ben accepts that as the pass ([D074](../wiki/decisions.md#d074)).

### Task 6: Step 06 doc closeout

**Files:**
- Modify: `docs/lld/06-platform.md` (state table rows to Implemented), `docs/TASKS.md` (tick the step 06 checkboxes), `docs/wiki/kernel.md` (audio row correction: the audio device arrives in step 11, not step 06), `docs/wiki/traceability.md` (merge rows with CI evidence), `docs/README.md` ("Next" line)

- [x] **Step 1: Apply the closeout edits; `PYTHONPATH=checks python3 -m unittest test_wiki`; `bash checks/verify.sh`; commit. PR 2 stops for Ben's written approval.**

---

## Verification

- `cargo test -p eng-gpu` and `cargo test -p eng-platform`, including doctests
- `cargo run -p testing-suite` — all scenarios, including the GPU proofs, green locally and in CI under lavapipe
- The windowed proof green in CI under xvfb (`ENG_WINDOWED_PROOF=1`), plus a recorded manual macOS pass
- `PYTHONPATH=checks python3 -m unittest test_wiki` and `bash checks/verify.sh` before every commit
- PR 1 records: exact `wgpu` pin + reason, dependency count delta, clean build time and binary size delta (LLD 00's verification section); PR 2 records the same for `winit`

## Progress

- **PR 1 (`platform/06-pr1`, PR #48)**: Merged (`eng-gpu`, `testing-keys`, `testing-renderer`, four offscreen GPU proofs, minimized `wgpu` features, architecture pin enforcement).
- **PR 2 (`platform/06-pr2`, PR #49)**: Merged (`eng-platform`, windowed lifecycle proof under xvfb, step 06 doc closeout); the manual macOS keyboard pass followed in [PR #56](https://github.com/benforcapita/marrow-public/commit/9c132eb38c3c575884b60f1c22242310ff8a9ff4): right, right, down moved the marker from (1,1) to (3,2), and the window closed cleanly, exit 0.
