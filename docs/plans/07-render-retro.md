# `render-retro` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task in the main session, with one fresh reviewer at the end of each PR ([D046](../wiki/decisions.md#d046)). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Entities ask to be drawn, `render-retro` draws them into one low-resolution picture, and `capture` writes that picture to a PNG.

**Architecture:** Entities speak on each tick through a new kernel call, `every_tick`. The renderer brick reads their requests in `draw`, sends nothing and remembers nothing. The host passes it two fixed `Copy` handles at start: `GpuAccess` and `Content`. `capture` lives in `eng-control` and gets pictures from a function that the host supplies.

**Tech Stack:** Rust 2024, the pinned `wgpu`, `std`. No new external dependencies.

**Spec:** [LLD 07](../lld/07-render-retro.md). Ben approved both on 2026-12-29 ([D073](../wiki/decisions.md#d073)).

## Global Constraints

- The brick sends no events and has one system, `present`, in `draw`. No `Refresh`, no question to entities ([D069](../wiki/decisions.md#d069)).
- The only kernel change is `Kind::every_tick`. If another seems needed, stop and ask Ben.
- `eng-assets` has no dependencies. `eng-control` never depends on `eng-gpu` or `eng-assets`. Only `eng-gpu`, `render-retro` and `testing-renderer` name `wgpu`.
- A bad request returns an error with its code from the LLD. Never draw a placeholder or skip it.
- Write the failing test first. Run `bash checks/verify.sh` before each commit. If the LLD changes, run `checks/vision review 07` again and show Ben.
- Each PR stops for Ben's written approval and attaches its PNGs.

## Review Focus

1. **An entity speaks before its last reaction:** its picture is one tick old. Pinned in Task 1.
2. **A still tick, a second draw or a lost device changes the picture.** Pinned in Tasks 4 and 8.
3. **Negative and fractional positions:** `floor(v + 0.5)` must round -0.5 and 0.5 the same way, or things shake near zero. Pinned in Task 5.
4. **Text or sprites partly or fully outside the picture** are cut off and never fail. Pinned in Tasks 5 and 6.
5. **A capture that fails halfway** names its frame, keeps earlier files and leaves a session usable. Pinned in Task 7.

## File Structure

- **PR 1**
  - Create: `kernel/eng-core/tests/every_tick.rs`, `engine/eng-assets/Cargo.toml`, `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/library.rs`, `engine/eng-gpu/src/picture.rs`, `engine/eng-gpu/tests/picture.rs`, `bricks/render-retro/Cargo.toml`, `bricks/render-retro/src/lib.rs`, `bricks/render-retro/src/requests.rs`, `bricks/render-retro/src/flat.rs`, `bricks/render-retro/src/quads.rs`, `bricks/render-retro/src/text.rs`, `bricks/render-retro/tests/flat.rs`, `bricks/render-retro/tests/maps_and_text.rs`, `tools/eng-control/src/capture.rs`, `tools/eng-control/src/png.rs`, `tools/eng-control/tests/capture.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/tests/retro.rs`, `checks/decode_png.py`
  - Modify: `kernel/eng-core/src/ecs/adapter/entity.rs`, `engine/eng-gpu/src/access.rs`, `engine/eng-gpu/src/session.rs`, `bricks/render-retro/brick.toml`, the `screen` and `renderer` test bricks, `testing-suite/scenarios/src/entities.rs`, `testing-suite/scenarios/src/gpu.rs`, `testing-suite/scenarios/src/main.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/session.rs`, `tools/eng-cli/src/lib.rs`, `docs/lld/03-control-api.md`, `docs/wiki/kernel.md`, `Cargo.toml`, `checks/architecture.py`, `checks/mutants.sh`, `checks/verify.sh`
- **PR 2**
  - Create: `bricks/render-retro/src/deep.rs`, `bricks/render-retro/src/present.rs`, `bricks/render-retro/src/solids.rs`, `bricks/render-retro/tests/deep.rs`, `testing-suite/scenarios/src/deep.rs`
- **PR 3**
  - Create: `bricks/render-retro/src/enlarge.rs`, `bricks/render-retro/tests/enlarge.rs`

---

## PR 1: speak, draw in 2D, capture

### Task 1: `every_tick`

**Files:** `kernel/eng-core/src/ecs/adapter/entity.rs`, `kernel/eng-core/tests/every_tick.rs`, `docs/wiki/kernel.md`

**Interfaces:**
- Produces: `Kind<V>::every_tick(&mut self, tell: impl Fn(&V, &mut Me) -> Result<(), SystemError> + Copy + Send + Sync + 'static) -> &mut Self`

- [x] **Step 1: Write the failing tests.** A hero at `x = 1` with `every_tick` listed before `.on(Move)`; a draw system records `Draw { x }`. With `Move` as input for tick 3, the draws after ticks 1 to 5 are `[]`, `[1]`, `[1]`, `[2]`, `[2]`. More cases: no events at all; two entities speak in creation order; an entity that leaves in tick 3 does not speak in tick 3; one created in tick 3 speaks from tick 4; an error returned from it stops the game with `runtime.entity_failed`.
- [x] **Step 2:** `cargo test -p eng-core --test every_tick` fails to compile: no method `every_tick`.
- [x] **Step 3: Implement.** Keep the calls in their own list and run them after all reactions of the kind. Add a `compile_fail,E0594` example that assigns to a value, and an `E0277` one that captures an `AtomicU64`.
- [x] **Step 4:** The test and `cargo +nightly test --doc -p eng-core` pass. Add the row for `every_tick` to the table in `kernel.md`.
- [x] **Step 5: Commit.**

### Task 2: the test bricks stop asking

**Files:** `testing-suite/bricks/screen/`, `testing-suite/bricks/renderer/` (`src/lib.rs`, `brick.toml`, tests), `testing-suite/scenarios/src/entities.rs`, `testing-suite/scenarios/src/gpu.rs`, `checks/consistency.py`, `docs/wiki/kernel.md`

- [x] **Step 1: Write the failing check.** `asking_renderers` also reads `testing-suite/bricks/*/brick.toml`. It names `screen/Refresh` and `renderer/Refresh`.
- [x] **Step 2: Implement.** Remove `Refresh` and its system from both bricks. `Enemy`, `Bullet` and `Fixture` send `Show` or `Paint` from `every_tick`.
- [x] **Step 3:** `cargo run -p testing-suite` passes every scenario. Pictures may start one tick earlier; no other expected value changes. If one does, stop and find out why.
- [x] **Step 4:** Update the two rows in `kernel.md`. Commit.

### Task 3: `eng-assets`

**Files:** `engine/eng-assets/`, `Cargo.toml`, `checks/architecture.py`, `checks/test_architecture.py`, `checks/mutants.sh`

**Interfaces:**
- Produces: `Library::new()`; `image`, `sprite`, `map`, `mesh`, `font`, each `(&mut self, id: &str, item) -> &mut Self`; `Library::finish(self) -> Result<Content, AssetError>`; `Content: Copy + Send + Sync` with `image`, `sprite`, `map`, `mesh`, `font`, each `(&self, id: &str) -> Option<&'static _>`; `AssetError { code, message, hint }`; the item structs of the LLD; `Vertex { position: [f32; 3], normal: [f32; 3], uv: [f32; 2], color: u32 }`

- [x] **Step 1: Write the failing tests.** One complete library finishes and returns each item. One case for each way to fail: a repeated ID; a missing image for each item type; an image with a wrong byte count, side 0 and side 4097; a sprite whose last frame leaves its image; a map with a wrong cell count and with a tile past the end; an index past the vertices and a count that is not a multiple of 3; a number that is not finite; a font with too few cells. `architecture.py` rejects `eng-assets -> eng-core`.
- [x] **Step 2: Implement,** then run `cargo test -p eng-assets` and the architecture tests.
- [x] **Step 3: Commit.**

### Task 4: the picture target

**Files:** `engine/eng-gpu/src/picture.rs`, `engine/eng-gpu/src/access.rs`, `engine/eng-gpu/src/session.rs`, `engine/eng-gpu/tests/picture.rs`

**Interfaces:**
- Produces: `Frame::picture(&mut self, width: u32, height: u32) -> PictureTarget { color: wgpu::TextureView, depth: wgpu::TextureView }`; `Frame::texture(&mut self, key: &str, create: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> wgpu::Texture) -> Arc<wgpu::Texture>`; `Frame::buffer`, the same for `wgpu::Buffer`; `Session::picture(&self) -> Result<Picture, GpuError>`; `Picture { width: u32, height: u32, rgba: Vec<u8> }`

- [x] **Step 1: Write the failing tests.** A picture cleared to a color reads back exactly, at 64x36 and at 65x37 for row padding, while the offscreen target has another size. A frame that never calls `picture` makes `Session::picture()` return `platform.no_picture`, also right after a frame that did. A new size replaces the target. `create` runs once over two frames and again after `Session::recreate()`. A dormant session returns `platform.no_picture`.
- [x] **Step 2: Implement.** Share the padded copy between `readback` and `picture`.
- [x] **Step 3:** `cargo test -p eng-gpu`. Commit.

### Task 5: views and sprites in 2D

**Files:** `bricks/render-retro/`, `Cargo.toml`, `checks/architecture.py`, `checks/mutants.sh`, `checks/verify.sh`

**Interfaces:**
- Consumes: `GpuAccess`, `Content`, `Frame::picture`, `Frame::texture`
- Produces: `render_retro::brick(access: &GpuAccess, content: &Content) -> Result<NativeBrick, ManifestError>`, `NAME`, the five 2D events of the LLD (the 3D ones arrive in PR 2 with the code that draws them); `requests::check(...) -> Result<Requests, SystemError>`, which resolves every ID before any drawing; `flat::pixel(v: f32) -> i64`

- [x] **Step 1: Write the failing tests.** `brick.toml` matches, provides `renderer`, has only `present` and sends nothing. In a 32x18 picture: background; one sprite by its pivot; `flip`; `tint`; frame 2; layer over `y` over arrival; a sprite cut by each edge and one fully outside. `pixel` maps -1.5, -0.5, -0.4, 0.5 and 1.5 to -1, 0, 0, 1 and 2. Moving the view through ten steps of 0.1 moves a still sprite by whole pixels only; with `Focus` and an offset of 0.3 the followed sprite stays put. Each `render.*` code for 2D, with a case that passes. A tick with no view gives `platform.no_picture`.
- [x] **Step 2: Implement.** Compute places as whole numbers on the CPU, sort, and draw quads that read the image with `textureLoad`. A dormant session draws nothing and still reports bad requests.
- [x] **Step 3:** `cargo test -p render-retro`. Set `status = "in-progress"`, and update the graph tests that expect seven planned bricks. Commit.

### Task 6: maps and text

**Files:** `bricks/render-retro/src/flat.rs`, `bricks/render-retro/src/text.rs`, `bricks/render-retro/tests/maps_and_text.rs`

- [x] **Step 1: Write the failing tests.** A 3x2 map with an empty cell lands by its top-left corner. A 700x400 map has no gap at four view positions, and only its tiles in view are visited. A map is under a sprite of the same layer and over one of a lower layer. Text: exact pixels for `Hi`, a new line, `?` for `é`, a color, text over every sprite, and text cut by the right edge.
- [x] **Step 2: Implement.** Draw only the tiles in view, as quads of the same pass. (Changed while building: stored 32x32 chunks would add a second path for the same picture.)
- [x] **Step 3:** `cargo test -p render-retro`. Commit.

### Task 7: `capture` and the PNG writer

**Files:** `tools/eng-control/src/capture.rs`, `tools/eng-control/src/png.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/tests/capture.rs`, `tools/eng-cli/src/lib.rs`, `docs/lld/03-control-api.md`

**Interfaces:**
- Produces: `Picture { width: u32, height: u32, rgba: Vec<u8> }`; `type TakePicture = Box<dyn FnMut() -> Result<Picture, EngineError> + Send>`; `capture(runtime: &mut LinkedRuntime, take: &mut TakePicture, frames: &[u64], out: &Path) -> Result<Value, EngineError>`; `SessionHandle::start_with_pictures(runtime: LinkedRuntime, take: TakePicture) -> Self`; `png::encode(picture: &Picture) -> Vec<u8>`

- [x] **Step 1: Write the failing tests** with a `take` that returns a made-up 3x2 picture. The JSON and file names match the LLD. Frames `[]`, `[0]`, `[5, 5]`, `[9, 2]`, one already past, and one 10,001 ticks ahead in a session return `capture.invalid_frames` and advance nothing. An unwritable folder returns `io.failed` with the frame; the earlier file stays and the session still steps. A lost device is tried once more. A session without `take`, and stock `eng capture`, return `capture.no_renderer`. The CLI, JSON-RPC and MCP return the same JSON.
- [x] **Step 2: Implement.** PNG: signature, `IHDR` (8-bit RGB), `sRGB`, one `IDAT` of stored blocks of at most 65,535 bytes, `IEND`.
- [x] **Step 3:** `cargo test -p eng-control -p eng-cli`. Add the command and its flags to LLD 03. Commit.

### Task 8: `flat`, and the proof of PR 1

**Files:** `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/main.rs`, `testing-suite/scenarios/tests/retro.rs`, `testing-suite/scenarios/Cargo.toml`, `checks/decode_png.py`, `checks/verify.sh`, `checks/architecture.py`

- [x] **Step 1: Write the failing scenarios.** `flat` is 320x180: a map, a walking hero with `Focus`, two crates that overlap it, and a line of text. Expected pixels at chosen places at ticks 2, 60 and 120. Two runs are identical. Entities end the same with and without drawing, and after a lost device, whose picture also matches. The capture test has `decode_png.py` decode a frame with `zlib` and compare it with the picture.
- [x] **Step 2: Implement** `capture --game flat --frames N,N --out DIR` in the suite.
- [x] **Step 3:** `bash checks/verify.sh`. Time 1,000 sprites and record it with build time, dependencies and binary size. Look at the three PNGs, attach them and open the PR. **Stop for Ben.**

---

## PR 2: 3D

### Task 9: 3D views, meshes and light

**Files:** `bricks/render-retro/src/deep.rs`, `bricks/render-retro/src/requests.rs`, `bricks/render-retro/tests/deep.rs`

**Interfaces:**
- Produces: `deep::arrange(scene: &Scene, view: &View3d) -> World` and `solids::draw(...)` (changed while building: positions are taken relative to the camera, so there is no single view matrix)

- [x] **Step 1: Write the failing tests.** With yaw 0, a point to the right lands on the right half and one above on the upper half. A near cube hides a far one in both sending orders. A cube lit from the left is brighter on its left side; `ambient` alone lights all sides the same; a third light fails. A point behind the camera is not drawn. `DrawMesh` with `View2d` returns `render.invalid_draw`.
- [x] **Step 2: Implement** with a small matrix function in the brick, and no math crate.
- [x] **Step 3:** `cargo test -p render-retro`. Commit.

### Task 10: fog, and sprites and maps in 3D

**Files:** `bricks/render-retro/src/deep.rs`, `bricks/render-retro/tests/deep.rs`

- [x] **Step 1: Write the failing tests.** At `far` a mesh, a sprite and a map have exactly the fog color, and at `near` none of it. A sprite faces the camera from two yaws and has the size that `units_per_pixel` gives. Half transparency covers half of the pixels, within one dot row. At equal depth the 2D order decides. Text stays over everything.
- [x] **Step 2: Implement.** Commit.

### Task 11: `deep`, and the proof of PR 2

**Files:** `testing-suite/scenarios/src/deep.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/tests/retro.rs`

- [x] **Step 1: Write the failing scenario.** `deep` is 320x240: a floor mesh with a repeating image, a map as the wall behind it, three crates, a light, fog, a sprite hero with `Focus`, a camera that turns, and text. Repeat the checks of Task 8.
- [x] **Step 2:** `bash checks/verify.sh`, attach the PNGs, open the PR. **Stop for Ben.**

---

## PR 3: windows

### Task 12: enlarging

**Files:** `bricks/render-retro/src/enlarge.rs`, `bricks/render-retro/tests/enlarge.rs`

**Interfaces:**
- Produces: `enlarge::place(picture: (u32, u32), window: (u32, u32)) -> Place { left: i32, top: i32, scale: i32 }`

- [x] **Step 1: Write the failing tests.** For a 320x180 picture: 320x180 gives scale 1 at (0, 0); 1000x700 gives 3 at (20, 80); 100x100 gives 1 at (-110, -40). Offscreen targets of these sizes have black bars, whole blocks of 3x3, and the center. `Session::picture()` is identical in all three. With no view the target is black.
- [x] **Step 2: Implement.** Commit.

### Task 13: `play`, and closing the step

**Files:** `testing-suite/scenarios/src/main.rs`, `testing-suite/scenarios/src/retro.rs`, `.github/workflows/guardrails.yml`, `bricks/render-retro/brick.toml`, `docs/TASKS.md`, `docs/README.md`, `docs/wiki/kernel.md`, `docs/wiki/traceability.md`

- [x] **Step 1: Write the failing proof.** Under `ENG_WINDOWED_PROOF=1`, `play --game flat` opens, shows a picture at two sizes and closes. A second run under xvfb covers it in CI.
- [x] **Step 2: Implement** with `run_windowed`.
- [x] **Step 3:** Set `status = "implemented"`, update the documents and run `bash checks/verify.sh`. Attach a picture of the window and open the PR. **Stop for Ben.** (The picture came after PR 3 was merged, with PR 62: [first size](../wiki/captures/window-deep.png), [wide](../wiki/captures/window-deep-wide.png), [small](../wiki/captures/window-deep-small.png) and [2D](../wiki/captures/window-flat.png).)

## Verification

- `bash checks/verify.sh` before each commit, and `checks/mutants.sh` before each PR
- `cargo run -p testing-suite`, and the windowed proof in CI
- `checks/vision status` says that LLD 07 is reviewed
