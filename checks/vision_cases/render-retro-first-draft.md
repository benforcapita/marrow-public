# LLD 07: `render-retro`

**Draft for Ben's review.** Ben settled the two questions that shape it on 2026-12-29 ([D068](../../docs/wiki/decisions.md#d068)). No plan and no code yet. Needs
[02](../../docs/lld/02-brick-system.md), [03](../../docs/lld/03-control-api.md), [05](../../docs/lld/05-scenes.md) and
[06](../../docs/lld/06-platform.md). Follows [D004](../../docs/wiki/decisions.md#d004),
[D036](../../docs/wiki/decisions.md#d036), [D042](../../docs/wiki/decisions.md#d042),
[D051](../../docs/wiki/decisions.md#d051), [D055](../../docs/wiki/decisions.md#d055),
[D064](../../docs/wiki/decisions.md#d064) and [D065](../../docs/wiki/decisions.md#d065).

| Part | State |
| --- | --- |
| [Approaches](#approaches) | Settled: option A for both ([D068](../../docs/wiki/decisions.md#d068)) |
| [Content library](#content-library) | Draft |
| [Events](#events) | Draft |
| [One frame](#one-frame) | Draft |
| [GPU additions](#gpu-additions) | Draft |
| [Window scaling](#window-scaling) | Draft |
| [Capture](#capture) | Draft |
| [Failures](#failures) | Draft |
| [Proof](#proof) | Draft |

## Why

An agent must be able to see the game it is building. This step turns what
entities say about themselves into one low-resolution picture, shows it in a
window and writes it to a PNG. The picture covers 2D games, 2.5D side-scrollers
and simple low-poly 3D.

**Goals:** one renderer brick with no memory, one picture that is the same in a
window and in a capture, and events small enough for an agent to write by hand.

**Not in this step:** image and glTF files, hot reload and packing
([step 10](../../docs/lld/10-assets.md)), HUD layout and debug lines
([step 11](../../docs/lld/11-gameplay.md)), golden-image comparison ([step 12](../../docs/lld/12-testing.md)),
running a project's own bricks from `eng` ([step 15](../../docs/lld/15-build-export.md)),
skeletal animation, sprite rotation, shadow maps, post-processing and voxels.

**It fails if** a game must name `wgpu`, the brick remembers something between
ticks, or a capture differs from what the window shows.

## Approaches

### Q1. How images, tilemaps and meshes reach the renderer: option A

An event holds only single values ([D048](../../docs/wiki/decisions.md#d048)) and a
brick holds nothing ([D042](../../docs/wiki/decisions.md#d042)).

| Option | Trade-off |
| --- | --- |
| **A. A read-only content library (chosen)** | The host builds the library before `link()` and passes a fixed `Copy` handle to the constructor, as [D064](../../docs/wiki/decisions.md#d064) does for the GPU. Events name content by ID. The renderer gains a second handle. |
| **B. Everything through events** | No new handle. A 320x180 screen of 16-pixel tiles needs about 240 events each tick, and a mesh needs far more. |

The library is not memory: it never changes while the game runs. A tile that
changes during play belongs to an entity, which draws it over the map.

### Q2. How `eng capture` runs a game before step 15: option A

`eng` cannot link a project's bricks yet. `eng run` runs an empty world, and
`eng serve` returns `serve.unsupported_game`.

| Option | Trade-off |
| --- | --- |
| **A. One command, run by the testing suite (chosen)** | `capture` is built once in `eng-control`. The testing suite links its fixtures and runs it. `eng capture` returns `capture.no_renderer` until step 15 gives it a linked game. |
| **B. Generate a runner per project now** | `eng capture` works on any project, but this step takes on part of step 15. |

## Boundary

| Crate | Change |
| --- | --- |
| `bricks/render-retro` (new) | The brick. Depends on `eng-core`, `eng-brick`, `eng-gpu`, `eng-assets` and `wgpu`. |
| `engine/eng-assets` (new) | The content types and the library, in memory only. No local dependencies. Step 10 adds files, watching and packing to it. |
| `engine/eng-gpu` | The picture target, a keyed store for textures and buffers, and reading the picture back. |
| `tools/eng-control`, `tools/eng-cli` | The `capture` command and the PNG writer. Neither depends on `eng-gpu`. |
| `testing-suite` | Two fixture games, their library, and the runner for `capture` and `play`. Gains normal edges to `eng-assets`, `eng-control` and `render-retro`. |
| `eng-core`, `eng-brick`, `eng-platform` | No change. |

`checks/architecture.py` adds `render-retro` to `GPU_CRATES` and declares both
new crates. `eng-assets` may not name `wgpu`, and no other brick may depend on
`eng-gpu`. There are no new external dependencies.

## Content library

```rust
let mut library = eng_assets::Library::new();
library.image("tiles", Image { width: 128, height: 128, rgba });
library.sprite("hero/run", Sprite { image: "hero".into(), x: 0, y: 0, width: 16, height: 24, frames: 6, pivot_x: 8, pivot_y: 24, units_per_pixel: 0.0625 });
library.map("level1", Map { image: "tiles".into(), tile: 16, columns: 200, rows: 12, cells });
library.mesh("crate", Mesh { vertices, indices, image: Some("crate".into()), snap: true, affine: true });
library.font("small", Font { image: "small".into(), cell_width: 6, cell_height: 8, columns: 16 });
let content: Content = library.finish()?;              // checked once, then fixed

let bricks = [render_retro::brick(&access, &content)?];
```

- **IDs** are plain strings, unique within their type.
- **Image:** RGBA8, sRGB values, from 1x1 to 4096x4096.
- **Sprite:** a rectangle in an image. Its frames run left to right from there. The pivot is the pixel that lands on the entity's position. `units_per_pixel` sets its size in 3D.
- **Map:** `cells` is row by row from the top left. `0` is empty and `n` is tile `n - 1` of the image.
- **Mesh:** each vertex has a position, normal, texture position and color. `snap` and `affine` are the PS1 looks: vertices that jump between pixels, and textures that warp.
- **Font:** equal cells for the characters from space to `~`. Any other character draws as `?`. A new line starts at `\n`.

`finish()` checks every reference, size and index, so the renderer never meets
broken content. The handle has no way to change the library. Access goes through
methods, so step 10 can add revisions without changing the brick's constructor.

## Events

The brick asks with `Refresh`. Entities answer with what they look like now. An
entity that stops answering disappears from the next picture.

Colors are `u64` values written `0xRRGGBBAA`. Angles are in degrees.

| Event | Fields | Meaning |
| --- | --- | --- |
| `Refresh` | none | Sent by the brick: show yourselves |
| `View2d` | `width`, `height`: u64; `x`, `y`: f32; `background`: u64 | The picture's size, and the point at its center |
| `View3d` | `width`, `height`: u64; `x`, `y`, `z`, `yaw`, `pitch`, `fov`: f32; `background`, `ambient`: u64 | The same for a perspective camera. `fov` is vertical |
| `Focus` | `x`, `y`, `z`: f32 | The point that the view follows |
| `Fog` | `near`, `far`: f32; `color`: u64 | 3D only |
| `Light` | `yaw`, `pitch`: f32; `color`: u64 | 3D only. A direction. At most two |
| `DrawSprite` | `sprite`: string; `frame`: u64; `x`, `y`, `z`: f32; `layer`: i64; `flip`: bool; `tint`: u64 | A sprite in the world. Faces the camera in 3D |
| `DrawMap` | `map`: string; `x`, `y`, `z`: f32; `layer`: i64 | A tilemap, placed by its top-left corner |
| `DrawMesh` | `mesh`: string; `x`, `y`, `z`, `yaw`, `pitch`, `roll`, `scale`: f32; `tint`: u64 | 3D only |
| `DrawOverlay` | `sprite`: string; `frame`: u64; `x`, `y`, `layer`: i64; `tint`: u64 | A sprite fixed to the screen |
| `DrawText` | `font`, `text`: string; `x`, `y`, `layer`: i64; `color`: u64 | Text fixed to the screen |
| `SetCamera` | `x`, `y`, `z`: f32 | From the `set-camera` control. The camera entity applies it; the brick ignores it |

**World positions** use one system in 2D and 3D: `x` right, `y` up, `z` towards
the viewer. In 2D one unit is one pixel. **Screen positions** start at the top
left with `y` down. They are whole numbers, so text cannot land between pixels.

### Cameras

A camera is an entity. It answers `Refresh` with `View2d` or `View3d`, so the
resolution and the camera's position are ordinary values in a scene.

| Camera | How a game makes it |
| --- | --- |
| Side | A `View3d` with yaw 0 and pitch 0, which looks along `-z` |
| Follow | The followed entity also sends `Focus`. The view's position is then an offset from it |
| Free | A `View3d` whose entity changes its own position, yaw and pitch |

`Focus` and the entity's `DrawSprite` leave in the same tick, so the camera
never trails what it follows. A camera entity that listened to positions first
would be one tick late. Smoothing and dead zones belong to entities.

### Timing

- The systems are `first-ask` (`startup`), `ask` (`prepare`) and `present` (`draw`). The first two send `Refresh`.
- An answer is drawn one tick after the entity gave it, which is about 17 ms.
- **The first picture is at tick 2.** Tick 0 asks, tick 1 answers. Measured with the step 06 fixture: without the startup ask, it is tick 3.
- Drawing the same tick again gives the same picture ([D051](../../docs/wiki/decisions.md#d051)).
- A tick with no view has no picture. The window turns black instead of keeping an old picture.

One system reads all the drawing events, because one frame is one scope. The
readers are grouped in tuples, which the kernel already accepts (checked with
twelve readers and a `Tick`).

### Swapping the renderer

The capability `renderer` lists these events. A brick may not share event types
with another ([D044](../../docs/wiki/decisions.md#d044)), so a second renderer publishes
its own events with the same names and fields. A game writes
`use render_retro as renderer;` once and changes that line to swap.

## One frame

1. Check the events and resolve every ID ([failures](#failures)).
2. Clear the picture to `background`.
3. Draw the world.
4. Draw `DrawOverlay` and `DrawText` by layer, then overlays before text, then arrival order.
5. Scale the picture into the window.

**World in 2D.** Order by layer, then maps before sprites, then higher `y`
first, then arrival order. Arrival order is fixed by the kernel, so ties never
flicker. Each sprite, map, `Focus` and view position rounds to whole pixels on
its own, with `floor(v + 0.5)`, before they are combined. A still object then
never shimmers, and a followed sprite never shakes, even when the view's offset
has a fraction.

**World in 3D.** Draw meshes, maps and sprites against one depth buffer. Items
at equal depth follow the 2D order. Transparency is a fixed 4x4 dither pattern,
which fits the look and needs no sorting. Vertex light is
`ambient + lights`, times the vertex color and `tint`. Sprites and maps ignore
lights and take fog. The near plane is 0.1 and the far plane is 500.

**Color.** Values are used as written, with no conversion to linear light. All
textures use nearest-neighbour sampling.

**Maps** become fixed vertex buffers of 32x32 tiles, uploaded on first use.
Chunks outside the view are skipped.

## GPU additions

`eng-gpu` still does no drawing.

- **`Frame::picture(width, height)`** returns the color and depth views of one picture target (`Rgba8Unorm`, `Depth32Float`). `eng-gpu` replaces it when the size changes. Each frame starts with no picture, so an old one can never be read.
- **`Frame::texture(key, create)` and `Frame::buffer(key, create)`** work like the existing `Frame::pipeline`. Keys name the content, for example `image/tiles`. Device loss clears them, and the next use uploads again from the library.
- **No eviction.** The library is fixed, so the store cannot outgrow it. This settles the question that [LLD 06](../../docs/lld/06-platform.md#the-runtime-mediated-gpu-handoff) left open. Step 10 revisits it for hot reload.
- **`Session::picture()`** returns the width, height and RGBA bytes of the last picture, in a window or offscreen. `Session::readback()` keeps returning the offscreen target.

## Window scaling

The scale is the largest whole number that fits the window, and at least 1. The
picture is centered, with black bars around it. If the window is smaller than
the picture, the picture is cropped around its center and never shrunk. Sizes
are physical pixels.

The brick runs the same step offscreen, where the offscreen target stands in
for the window. Tests can then check every window size without a display.

## Capture

`capture` follows [LLD 03](../../docs/lld/03-control-api.md): one handler for the CLI, JSON-RPC
and MCP.

```text
eng capture --frames 2,60,120 --out shots/
{"frames":[{"frame":2,"path":"shots/frame-000002.png","width":320,"height":180}, ...]}
```

| | |
| --- | --- |
| Input | `{ frames: [u64], out: string }`. Frames are tick numbers, rising, with no repeats |
| States | `Offline` starts at tick 0. `Paused` starts at the current tick, which may be the first frame, and stays paused |
| Effect | Advances the world to each frame, draws, and writes a PNG. Existing files are replaced |
| Limit | A live session advances at most 10,000 ticks, like `run` |

- **The picture is captured before scaling,** so the window size never changes it.
- **`eng-control` receives a function that returns a picture** from whoever linked the game. It never learns what a GPU is.
- **PNG:** 8-bit RGB with an sRGB marker, written with `std` only and without compression. A 320x180 picture is about 170 KB. A `png` crate would add dependencies only to write smaller files; reconsider it in step 10, which must read PNGs.
- **Until step 15** the working command is `cargo run -p testing-suite -- capture --game flat --frames 2,60,120 --out shots/`. The fixtures are `flat` (2D) and `deep` (3D). `cargo run -p testing-suite -- play --game flat` opens a window.

If the device is lost, `capture` draws that frame once more before it fails.

## Failures

A bad event stops the game with the first error, like any failing system
([D011](../../docs/wiki/decisions.md#d011)). Nothing is replaced with a placeholder,
because an agent would not notice it.

| Code | When |
| --- | --- |
| `asset.duplicate_id` | Two items of one type share an ID |
| `asset.missing_reference` | A sprite, map, mesh or font names an image that is not there |
| `asset.invalid_data` | A size, rectangle, tile, index or byte count does not fit |
| `render.duplicate_event` | More than one view, `Focus` or `Fog`, or more than two lights, in a tick |
| `render.invalid_view` | A picture side outside 1 to 1024, or `fov` outside 1 to 179 |
| `render.unknown_content` | An event names an ID or frame that the library does not have |
| `render.invalid_draw` | A number is not finite, `Fog` has `far` at or below `near`, or a 3D event arrives with a `View2d` |
| `platform.no_picture` | `Session::picture()` finds no picture, for example at tick 1 |
| `capture.invalid_args` | Unknown or missing arguments |
| `capture.invalid_frames` | Frames are empty, not rising, already past or over the limit |
| `capture.no_renderer` | The host was not given a renderer. `eng` always returns this before step 15 |

A file that cannot be written returns `io.failed`. The error names the frame,
and the files already written stay.

## Delivery

| PR | Contents | Ends with |
| --- | --- | --- |
| 1 | `eng-assets`, the GPU additions, 2D, overlays, text and `capture` | PNGs of `flat` at ticks 2, 60 and 120 |
| 2 | Meshes, light, fog, 3D cameras, sprites and maps in 3D | PNGs of `deep` at the same ticks |
| 3 | Window scaling and `play` | The same picture at several window sizes |

`brick.toml` changes from `planned` to `in-progress` in PR 1 and `implemented`
in PR 3. Its events replace the outline from step 04.

## Proof

Each item is a test or scenario that runs in CI on the software adapter.

1. **2D is exact.** `flat` has a map, layered sprites, a followed hero, an overlay and text. Compare every byte with expected pixels at chosen places, and two runs with each other.
2. **Order holds.** Overlapping sprites cover each layer, `y` and arrival rule.
3. **Pixels stay still.** Move the view in steps of 0.1 and check that a still sprite moves only by whole pixels against the map, and a followed one does not move.
4. **3D is right.** In `deep`, check that a near object hides a far one, light changes the lit side, fog reaches its color, and dithering covers the expected share of pixels. Two runs on one adapter match exactly. Different adapters may differ by a few edge pixels; the tolerance belongs to [step 12](../../docs/lld/12-testing.md).
5. **The window does not change the picture.** For targets of 320x180, 1000x700 and 100x100, `Session::picture()` is identical, and the scaled target has the right bars, crop and scale.
6. **Drawing changes nothing.** The entities match in runs with and without drawing.
7. **Device loss is invisible.** The picture after a loss matches the one before.
8. **Each failure code** has a case that returns it and a case that does not.
9. **The PNG is real.** A Python test decodes it with `zlib` and compares it with the picture.
10. **`capture` agrees everywhere.** The CLI handler, JSON-RPC and MCP return the same result for one fixture. Stock `eng capture` returns `capture.no_renderer` and a nonzero exit.

Each PR also records build time, dependency count, binary size and the time to
draw 1,000 sprites, and attaches its captures. Those times set no limit yet.

## Choices to check

These are my calls, not Ben's:

- The resolution comes from the camera entity, not from `game.toml`. Changing it zooms the picture, so there is no zoom field.
- `y` points up in the world and down on the screen.
- Meshes need a `View3d`. A 2D game has no meshes.
- Sprites in one layer sort by `y`, which suits top-down games. A side-scroller that dislikes it uses layers.
- 3D transparency is a dither pattern, not blending.
- Missing content stops the game.
- The PNG writer is ours and does not compress.
