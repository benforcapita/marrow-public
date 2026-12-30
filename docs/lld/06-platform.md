# LLD 06: Platform and GPU

**Approved by Ben on 2026-12-28 with Q1=B ([D065](../wiki/decisions.md#d065)); [plan 06](../plans/06-platform.md) approved by Ben on 2026-12-28.** His words in chat: "Yes, I approved it". Needs
[00](00-architecture.md) and [01](01-kernel-runtime.md). Follows
[D021](../wiki/decisions.md#d021), [D028](../wiki/decisions.md#d028),
[D036](../wiki/decisions.md#d036) to [D043](../wiki/decisions.md#d043),
[D045](../wiki/decisions.md#d045), [D050](../wiki/decisions.md#d050) and
[D055](../wiki/decisions.md#d055).

Scope settled with Ben on 2026-12-28: audio is define-only (implementation in
step 11); input is capture-as-data (production injection in step 08); the proof
shows device input controlling events and drawn frames through harness-level
injection, preserving the runtime-mediated GPU handoff.

| Part | State |
| --- | --- |
| [Open decisions for Ben](#open-decisions-for-ben) | Settled — Q1=B ([D065](../wiki/decisions.md#d065)) |
| [Boundary and scope](#boundary-and-scope) | Implemented |
| [Run modes](#run-modes) | Implemented |
| [Window lifecycle and pacing](#window-lifecycle-and-pacing) | Implemented |
| [The runtime-mediated GPU handoff](#the-runtime-mediated-gpu-handoff) | Implemented |
| [Raw input capture](#raw-input-capture) | Implemented |
| [Audio device boundary](#audio-device-boundary-define-only) | Approved — define only |
| [Software adapter and unsupported-host diagnostics](#software-adapter-and-unsupported-host-diagnostics) | Implemented |
| [Failure cases and diagnostic codes](#failure-cases-and-diagnostic-codes) | Implemented |
| [Proof](#proof) | Implemented — proofs committed in the testing suite |

## Open decisions for Ben

### Q1. GPU provider packaging — settled: Option B ([D065](../wiki/decisions.md#d065))

The runtime-mediated handoff needs a crate holding the GPU access types and
creation expertise. Both options keep those types in an engine crate
(`eng-gpu`): a renderer brick naming types from a GPU brick crate would be a
brick-to-brick dependency, which [D036](../wiki/decisions.md#d036) and the
architecture checks forbid. The options differ only in whether a brick wrapper
adds `game.toml` selection and graph visibility.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Brick crate `bricks/gpu-wgpu` providing capability `gpu`** | The GPU provider is a brick: a `brick.toml`, one provider per game through capability resolution, visible in `eng graph`, reusable by name through the step-14 library. The crate additionally exports the composition-time factory the runner calls. | GPU becomes selectable and inspectable per game, matching the brick-everything direction. **Cost:** in the settled step-06 scope the brick carries no systems and no events, which stretches the definition of a brick as a set of systems that read and send events. It would be packaging around an empty kernel-side core. |
| **B. Engine crate `engine/eng-gpu` (recommended)** | The GPU layer ships as engine infrastructure, like `eng-scene`: no manifest, no graph node, no capability slot. Renderer bricks depend on it directly. | Lightest possible and respects the brick definition. GPU backend swapping happens at build/runner level, and promoting the factory into a brick crate later is cheap and contract-legal the moment a second backend or per-game selection becomes real. **Cost:** no GPU node in the graph and no capability selection in `game.toml`. |

**Recommendation, accepted:** **Option B** — engine crate now, brick promotion
when it earns its systems.

## Boundary and scope

Both new crates live outside the kernel at `engine/`. The kernel is unchanged:
`run_with_input` and `Runtime::draw` are the only seams step 06 uses, and both
already exist. `eng-brick`, `eng-control` and `eng-cli` are unchanged. Windowed
and offscreen runs are exercised through the testing-suite runner; CLI wiring
waits for step 15, when `eng` can link a game ([D068](../wiki/decisions.md#d068)).

- **`engine/eng-platform`** owns host lifecycle: the winit event loop and
  window, focus, resize, suspension and shutdown, fixed-tick pacing (the one
  place wall-clock reads are legal; the wall-clock lint already exempts host
  crates), raw input capture as data, custody of the GPU session value, and
  unsupported-host diagnostics. It issues no drawing calls and no wgpu calls
  at all.
- **`engine/eng-gpu`** owns GPU knowledge: adapter and device creation, the
  access handle types, surface management, the keyed resource store,
  bookkeeping calls (configure, submit, present, readback mapping) and
  device-loss recovery. Drawing calls never live here; renderer bricks issue
  them.
- **The kernel never names wgpu or winit.** Renderer bricks never touch
  entities. Nothing outside renderer bricks issues drawing calls
  ([LLD 00](00-architecture.md)).

New external dependencies: `winit` and `wgpu` only, pinned exactly in the
workspace manifest with minimized features, each with a written reason in the
PR. No audio crate lands in step 06. Dependency count, clean build time and
binary size are recorded in the PR per LLD 00's verification section.

Architecture rules (`checks/architecture.py`):

- `ALLOWED_LOCAL["eng-platform"] = {"eng-gpu"}`.
- `ALLOWED_LOCAL["eng-gpu"] = {}`: the GPU layer is kernel-free.
- `testing-suite` gains edges to `eng-platform` and `eng-gpu`; the new
  `testing-renderer` fixture brick gets its own `ALLOWED_LOCAL` entry including
  `eng-gpu`, so the renderer-scoped edge is visible in the check. Production
  renderer rules land with step 07.

**Out of scope for step 06:** the `render-retro` pipeline, PNG capture and the
`eng capture` command (step 07), production input injection, action mapping and
record/replay (step 08), audio device implementation (step 11), the GPU
facts/entity lane (not selected), live-session commands inside windowed runs,
and windowed `eng serve`.

## Run modes

Selected before brick construction, because construction is where access
changes hands:

1. **Simulation-only** — today's `--headless`. Never initializes a display or
   a graphics adapter. Renderer constructors receive a dormant access value
   whose frame scopes are always no-ops, so constructors stay uniform across
   modes. A missing adapter must not break these runs.
2. **Offscreen** — a headless GPU session: instance, adapter (software
   fallback allowed), device, offscreen target texture and readback buffer,
   no window. This is the CI-provable rendering mode. Readback yields raw
   pixels; PNG encoding is step 07.
3. **Windowed** — the winit event loop owns the main thread, as macOS
   requires; a window plus surface; pacing, input capture and lifecycle.
   Exercised through the testing-suite runner in step 06.

## Window lifecycle and pacing

- Fixed timestep: 60 ticks per game second. An accumulator paces ticks, and
  every wall-clock read lives in `eng-platform`. Each loop turn pumps the due
  ticks through `run_with_input` and draws once per redraw request.
- Focus and resize reconfigure the surface. Zero-size and minimized windows
  suspend presentation: frame scopes become no-ops and nothing crashes.
- A close request finishes the in-flight tick, drops the surface and window
  (`Session::close()` releases the GPU surface, window handle, device and
  pipelines while the leaked mutex cell stays safe as dormant), emits the
  final JSON run report and exits 0.
- A failed runtime stops the loop the way headless failure stops a run: the
  first error wins and there is no resume.

## The runtime-mediated GPU handoff

Composition happens once, before `link()`:

```rust
let session = eng_gpu::Session::create(&mode, adapter)?;      // creation expertise (or create_windowed for a window)
let access = session.access();                                // the answer: live GPU access, a fixed Copy handle
let bricks = [testing_renderer::brick(&access)? /*, ...*/];   // the answer passed into the renderer constructor
let linked = eng_brick::link(&game, &bricks)?;                // the kernel never sees the GPU
```

The renderer's draw systems capture their copy of `access` in their closures:
the same channel `testing-screen` already uses for the test log. System
signatures stay `Tick`/`Reader`/`Writer`, and bricks hold nothing but that
fixed constant ([D042](../wiki/decisions.md#d042)).

Ownership and operation:

| Objects | Custody | Created by | Operated by |
| --- | --- | --- | --- |
| device, queue | `eng-platform` holds the session value | `eng-gpu` factory | renderer bricks draw; `eng-gpu` does bookkeeping |
| window surface, offscreen target, readback buffer | same | `eng-gpu` | `eng-gpu` configure/readback; renderer draws into the target |
| renderer resources (pipelines, uploaded textures) | keyed store inside the session | renderer requests them through access functions | renderer |

Who issues wgpu calls, the pin LLD 00 requires:

- **Renderer bricks issue every drawing call:** pipeline creation, texture
  upload, pass encoding, draw commands.
- **`eng-gpu` issues bookkeeping only:** adapter/device creation, surface
  configure, submit, present and buffer mapping.
- **`eng-platform` issues none:** it drives lifecycle and pacing.
- The kernel, `eng-control` and non-renderer bricks never name wgpu.

Frame access is scoped: `access.frame(|frame| …)`. The scope is a no-op when
suspended, zero-size or dormant, and its borrow cannot escape. Renderer-created
resources persist in the session's keyed store under stable keys the renderer
supplies; [LLD 07](07-render-retro.md#what-is-added) designs content keys.

Device loss: `eng-gpu` detects it, recreates the device and clears stored
pipelines, textures and buffers so the renderer's creation closures rebuild
them lazily on their next use. Up to two recoveries without 60 clean frames in between recover silently;
a third loss within that window returns `platform.device_lost` so a persistently
failing shader or GPU does not reset silently forever ([D066](../wiki/decisions.md#d066)).
Renderer code never branches on device health. Readback completion:
`eng-gpu` maps the buffer asynchronously, polls the device and hands CPU bytes
to the caller; tests use a synchronous helper.

## Raw input capture

- `eng-platform` translates winit keyboard and pointer events into documented
  raw data types (key code with pressed/released; pointer position and
  buttons). Keyboard and pointer only; no gamepad in the MVP.
- The host drains captured input strictly between ticks. Nothing is injected
  automatically. Production injection — the input brick's raw event types,
  action mapping and record/replay — is step 08.
- The proof injects at harness level only: the testing-suite runner translates
  scripted or captured input into events declared by a fixture brick and
  supplies them through the kernel's existing `run_with_input` seam.

## Audio device boundary (define only)

Lifecycle defined now, implemented in step 11 with the audio brick: the output
device is owned host-side, opened lazily when a game links an audio brick and
closed on shutdown. Access reaches the audio brick exactly the way GPU access
reaches renderers: composition-time factory, captured `Copy` handle, used by
the brick's systems in their declared phase. A missing or failed device is a
diagnostic, never fatal to simulation-only runs. No audio crate or code lands
in step 06. The kernel wiki's audio row is corrected accordingly: the audio
device arrives in step 11, not step 06.

## Software adapter and unsupported-host diagnostics

Adapter selection order: explicit environment override first, then hardware,
then software fallback (Mesa lavapipe on Linux CI). Offscreen and windowed
modes fail closed with `platform.no_adapter` when no adapter exists;
simulation-only runs never query an adapter. Every diagnostic is a JSON line
with a stable code, a message and a hint.

## Failure cases and diagnostic codes

One stable namespace, `platform.*`:

- `platform.no_adapter` — no adapter satisfies the request. Hint: install
  software Vulkan drivers or run simulation-only.
- `platform.window_failed` — window or surface creation failed, or
  healthy-device surface configuration or surface-loss recovery failed
  repeatedly ([D066](../wiki/decisions.md#d066)).
- `platform.device_lost` — unrecoverable device loss, or three losses without
  60 clean frames in between ([D066](../wiki/decisions.md#d066)). One or two
  recoverable losses within that window recover silently without failing the
  runtime.
- `platform.readback_failed` — readback copy or mapping failed, or there is
  no live target to read (a dormant session or a zero-sized target).
- `platform.invalid_target` — an offscreen target smaller than 1x1 or larger
  than the device's `max_texture_dimension_2d` limit was requested.
- `platform.reentrant_frame` — a GPU session operation (`frame`, `resize`,
  `readback`, `recreate`, or `close`) was called from inside an active
  `GpuAccess::frame` closure.
- `platform.invalid_adapter_override` — `ENG_GPU_ADAPTER` was neither `auto`,
  `software` nor `none` (or was not valid UTF-8). Raised by the host crate
  that parses the variable.
- `platform.run_failed` — the event loop exited without closing cleanly, or a
  caller hook chose this code (caller hooks `compose`, `turn`, and `draw`
  return a structured `PlatformError` and preserve their underlying code, such
  as `platform.device_lost`).
- `platform.unsupported_host` — the host cannot support the requested mode.

## Proof

Committed in the testing suite and run in CI — in the build, not a spike:

1. **Offscreen readback on a software adapter.** The suite's runner composes
   the runtime-mediated handoff for a fixture game: a `testing-renderer`
   fixture brick draws a known pattern (fixed colored cells plus one marker
   cell) into the offscreen target, and a `testing-keys` fixture brick declares
   key events. Scripted ticks run; the harness injects key events at chosen
   ticks through `run_with_input`; the marker entity reacts and moves. Readback
   asserts the exact expected pixels before and after injection, and that two
   identical runs produce byte-identical frames. This is the end-to-end proof:
   device input controls events, events change entities, entities change what
   the renderer draws, and pixels prove it.
2. **Simulation-only immunity.** The same fixture game run simulation-only
   with the adapter forced absent completes cleanly; no GPU is initialized and
   dormant access no-ops.
3. **Missing-adapter diagnostics.** Offscreen mode with the adapter forced
   absent fails closed with `platform.no_adapter`, a nonzero exit and no
   success payload (exercised via `testing-suite --offscreen-check` under
   `ENG_GPU_ADAPTER=none`, and `ENG_GPU_ADAPTER=""` is rejected with
   `platform.invalid_adapter_override`).
4. **Device-loss recovery.** Forced session recreation mid-run; the next frame
   is byte-identical to the pre-loss frame.
5. **Windowed lifecycle on a windowed host.** Open, resize, zero-size
   suspension, re-show, close-request clean shutdown, final JSON report, exit 0.
   Gated by `ENG_WINDOWED_PROOF=1` (unset or `0` skips cleanly); Linux CI runs
   it under `xvfb-run` (requiring `xvfb` and `libxkbcommon-x11-0` for winit's
   X11 backend) with `ENG_GPU_ADAPTER=software` for the lifecycle proof (which
   also invokes `testing-suite --windowed-fail-check` in a subprocess to prove
   mid-run hook failure propagates `platform.device_lost` and releases the GPU
   session) and `ENG_GPU_ADAPTER=none` to verify `platform.no_adapter`
   fail-closed behavior. Real keyboard capture is verified on macOS: the
   manual pass (`cargo run -p testing-suite -- --manual-keyboard`, 2026-12-29)
   moved the marker exactly and closed cleanly, exit 0. The agent's
   computer-control tool injected the key events at the macOS level; nobody
   typed on a physical keyboard. It sent right, right, down, from (1,1) to
   (3,2); left and up were not tried. Ben accepts this as the manual pass
   ([D074](../wiki/decisions.md#d074)).
6. **Input capture as data.** Scripted input translates into the documented
   raw types exactly.

Verification: `cargo test -p eng-platform -p eng-gpu`, the testing-suite
scenario proofs, `bash checks/verify.sh`, and the windowed proof in CI. Build
time, dependency count and binary size are recorded in the PR per LLD 00.
