# LLD 07: `render-retro`

**Approved by Ben on 2026-12-29 ([D073](../wiki/decisions.md#d073)), with [plan 07](../plans/07-render-retro.md). PRs 1, 2 and 3 are built.** Written after a restart with the independent reviewer ([D072](../wiki/decisions.md#d072)). Needs
[02](02-brick-system.md), [03](03-control-api.md), [05](05-scenes.md) and
[06](06-platform.md). Follows [D068](../wiki/decisions.md#d068) and
[D069](../wiki/decisions.md#d069).

## Result

An agent can see the game it is building. Entities ask to be drawn, a renderer
brick draws them into one low-resolution picture, and `capture` writes that
picture to a PNG. The same picture fills a window. It covers 2D games, 2.5D
side-scrollers and simple low-poly 3D.

**Not in this step:** image and glTF files ([step 10](10-assets.md)), images
fixed to the screen, HUD layout and debug lines ([step 11](11-gameplay.md)),
golden images ([step 12](12-testing.md)), a project's own bricks in `eng`
([step 15](15-build-export.md)), rotated sprites, warped PS1 textures, shadows
and post-processing.

## Vision check

Answers to the [rules in AGENTS.md](../../AGENTS.md#vision-check) ([D070](../wiki/decisions.md#d070)).

| Rule | Answer |
| --- | --- |
| V1 | The entity speaks first. It asks to be drawn on each tick it wants to be seen, and the brick sends nothing ([who does what](#who-does-what)). |
| V2 | No request says who sent it or what it is. The brick draws it for any game ([requests](#requests)). |
| V3 | Entities hold every position, frame and camera. Content is read-only for the brick and only the host replaces it, so every GPU object can be rebuilt from it ([content](#content)). |
| V4 | `every_tick` reads an entity's values and cannot change them. Changes still come only from events ([one kernel addition](#one-kernel-addition)). |
| V5 | One addition, `every_tick`. It says nothing about drawing, and any entity can use it ([one kernel addition](#one-kernel-addition)). |
| V6 | A game changes one `use` line and the brick in `game.toml`. Its entities stay the same ([swapping the renderer](#swapping-the-renderer)). |
| V7 | Two crates, one command and no new dependencies, each with its reason. Four parts of the first design are gone ([what is added](#what-is-added)). |
| V8 | Drawing cannot change the game. The same run gives the same pixels on one graphics adapter. Between adapters, 2D pixels are the same unless they blend, which may differ by about one step in 255 for each blend; 3D edges may differ too ([proof](#proof)). |
| V9 | `capture` writes PNGs and prints JSON. Until step 15 it runs the fixture games only, as D068 accepts ([capture](#capture)). |
| V10 | The handle passed at start follows D064 and was checked against V3. The "brick asks" pattern of two test bricks is rejected, and PR 1 removes it from them ([delivery](#delivery)). |

## Approaches

The reviewer compared four short drafts before this design was written. The
drafts had the same result and proof, and differed only in how a thing gets drawn.

| Approach | Reviewer | Trade-off |
| --- | --- | --- |
| **Entities ask each tick, through `every_tick` (chosen)** | No conflict | One small kernel addition |
| A clock brick sends `Ticked`, and entities react to it | Conflict with V1 (0.86) | No kernel change, but entities again wait for a brick. An entity that lists the reaction too early shows old values |
| Entities report changes, and the renderer keeps a list | Conflicts with "a brick has no memory" (0.92) and D051 (1.00) | Still things cost nothing, but the brick remembers |
| Entities send every pixel, tile and triangle | Conflict with D068 (1.00) | No library, but about 240 events a tick for one screen of tiles |

## Who does what

| | Does |
| --- | --- |
| **Entity** | Decides on each tick whether to be seen. If so, it sends a request such as `DrawSprite` |
| **Renderer brick** | In `draw`, reads the requests of the latest tick and draws them. Sends nothing, remembers nothing |
| **Host** | Builds the content library, opens the graphics device, and calls `draw` when it wants a picture |

An entity that sends no request is not in the picture. There is nothing to
register, hide or remove.

`draw` after tick 5 shows the requests that were sent in tick 5, so a picture shows
what each entity just became. Drawing tick 5 again reads the same requests and gives
the same picture. The first picture is at tick 1. Until
[step 08](08-input-replay.md#pictures-without-a-wait) each picture came one tick later
([D080](../wiki/decisions.md#d080)).

## One kernel addition

An entity acts today only when an event reaches it, so one that stands still
could not ask to be drawn.

```rust
game.entity("hero", |kind| {
    kind.on(Hero::walk)                      // an event changes its values
        .every_tick(|hero: &Hero, me| {      // then it may speak
            if hero.visible {
                me.send(DrawSprite { sprite: "hero/run".into(), frame: hero.step, x: hero.x, y: hero.y, z: 0.0, layer: 1, flip: hero.left, tint: 0xFFFF_FFFF });
            }
            Ok(())
        });
});
```

- It runs once per tick for each living entity, after all its reactions, in whatever order they are written. The request therefore holds the newest values.
- It gets `&Hero`, so changing a value does not compile.
- It can hold only fixed `Copy` constants, like a reaction ([D042](../wiki/decisions.md#d042)).
- An entity that left during the tick does not run it. A new entity runs it from the tick after it appears.

## Content

Events hold single values, and a brick holds nothing, so tiles, triangles and
pixels live in a library ([D068](../wiki/decisions.md#d068)). The host builds it
before the game starts. Requests name its items by ID.

```rust
let mut library = eng_assets::Library::new();
library.image("tiles", Image { width: 128, height: 128, rgba });   // and "hero", "crate" and "small"
library.sprite("hero/run", Sprite { image: "hero".into(), x: 0, y: 0, width: 16, height: 24, frames: 6, pivot_x: 8, pivot_y: 24, units_per_pixel: 0.0625 });
library.map("level1", Map { image: "tiles".into(), tile: 16, columns: 200, rows: 12, cells, units_per_pixel: 0.0625 });
library.mesh("crate", Mesh { image: Some("crate".into()), vertices, indices });
library.font("small", Font { image: "small".into(), cell_width: 6, cell_height: 8, columns: 16 });
let items: Items = library.finish()?;            // checked once
let (content, publisher) = eng_assets::share(items);

let bricks = [render_retro::brick(&access, &content)?];
```

- **Image:** RGBA8, from 1x1 to 4096x4096.
- **Sprite:** a rectangle in an image, with its frames to the right of it. The pivot is the point that lands on the entity's position, counted from the frame's top left corner. It lies between pixels, so 8 is the middle of a frame 16 wide, and `flip` mirrors the sprite around it. `units_per_pixel` sets its size in 3D, up to 1,000.
- **Map:** row by row from the top left. `0` is empty, and `n` is tile `n - 1` of the image. `units_per_pixel` sets its size in 3D, where it stands upright. At most 1,000,000 cells. In 3D all of them are drawn on each frame, at about 220 bytes of graphics memory each, so split a big world into several maps ([D075](../wiki/decisions.md#d075)).
- **Mesh:** each vertex has a position, normal, image position and color. The image repeats beyond its edges, so a floor is one flat mesh. At most 1,000,000 triangles, no vertex farther than 1,000,000 units on any axis, and normals of length 1.
- **Font:** equal cells from space to `~`. Any other character draws as `?`, and `\n` or `\r\n` starts a new line.

`finish()` checks every size, index and reference. `Content` is `Copy` and can only
be read. In each `draw` the brick reads it once, so one picture never mixes two
revisions. The `Publisher` stays with the host, which alone can replace the items,
between ticks. It refuses items that lack one of the published ones or give a
sprite fewer frames, so a request that was good stays good
([LLD 10](10-assets.md#revisions-and-the-tick-boundary)). A tile that changes during
play is an entity that asks to be drawn over the map.

## Requests

Colors are `u64` values written `0xRRGGBBAA`. Angles are in degrees.

| Event | Fields | Asks for |
| --- | --- | --- |
| `View2d` | `width`, `height`: u64; `x`, `y`: f32; `background`: u64 | A picture of this size, centered on this point |
| `View3d` | `width`, `height`: u64; `x`, `y`, `z`, `yaw`, `pitch`, `fov`: f32; `background`, `ambient`: u64 | The same, seen by a perspective camera |
| `Focus` | `x`, `y`, `z`: f32 | The view to follow this point |
| `Light` | `yaw`, `pitch`: f32; `color`: u64 | A light from this direction, at most two |
| `Fog` | `near`, `far`: f32; `color`: u64 | Distance to fade into this color |
| `DrawSprite` | `sprite`: string; `frame`: u64; `x`, `y`, `z`: f32; `layer`: i64; `flip`: bool; `tint`: u64 | A sprite. It faces the camera in 3D |
| `DrawMap` | `map`: string; `x`, `y`, `z`: f32; `layer`: i64 | A tilemap, by its top-left corner |
| `DrawMesh` | `mesh`: string; `x`, `y`, `z`, `yaw`, `pitch`, `roll`, `scale`: f32; `tint`: u64 | A mesh, in 3D only |
| `DrawText` | `font`, `text`: string; `x`, `y`, `layer`: i64; `color`: u64 | Text fixed to the screen |

In the world, `x` points right, `y` up and `z` towards the viewer. In 2D one unit
is one pixel. Text counts whole pixels from the top left of the screen, with `y`
down, so it cannot land between pixels.

**The camera is an entity** that asks for a view on each tick. Its resolution and
position are ordinary values in a scene.

| Camera | How |
| --- | --- |
| Side | `View3d` with yaw 0 and pitch 0 looks along `-z` |
| Follow | The followed entity also sends `Focus`. The view's position is then an offset from it |
| Free | The camera entity changes its own position and angles |

A camera's `yaw` turns it to its left and `pitch` up, and `fov` is the angle from the
top of the picture to the bottom. A mesh rolls, then pitches, then yaws. A light
comes from the viewer's side: its `yaw` moves the source right and its `pitch` up.

`Focus` leaves in the same tick as the entity's `DrawSprite`, so the camera never
trails it.

## One picture

1. Clear to `background`.
2. Draw the world.
3. Draw text by layer, then in the order it arrived.

**2D order:** layer, then maps before sprites, then higher `y` first, then the
order of arrival, which the kernel fixes. Each position rounds to a whole pixel
on its own, with `floor(v + 0.5)`, before they are combined. Still things never
shimmer, and a followed sprite never shakes.

**3D order:** one depth buffer for meshes, maps and sprites. At equal depth the 2D
order decides. A sprite faces the camera, so it leans when the camera looks up or
down, and a map in its plane then cuts it: keep the sprite a little in front
([D077](../wiki/decisions.md#d077)). Transparent parts use a fixed 4x4 dot pattern, so nothing needs
sorting. A mesh vertex is lit by `ambient` plus the lights, times its color and
`tint`. The near plane is 0.1 and the far plane is 500.

Colors are used as written, and images are sampled without smoothing.

**In a window,** the picture is enlarged by the largest whole number that fits, at
least 1, and centered on black. A window smaller than the picture shows its
center. The brick does the same into an offscreen target, so tests need no window.

A tick in which nobody asks for a view has no picture. The window is black, and
`capture` reports an error.

## Capture

```text
eng capture --frames 2,60,120 --out shots/
{"frames":[{"frame":2,"path":"shots/frame-000002.png","width":320,"height":180}, ...]}
```

- One command in `eng-control` for the CLI, JSON-RPC and MCP. Input: `{ frames: [u64], out: string }`, with rising tick numbers.
- It advances the game to each tick, draws, and writes the picture before any enlarging. Existing files are replaced.
- Offline it starts at tick 0. In a paused session it starts at the current tick, advances at most 10,000 ticks and stays paused.
- `eng-control` gets a function that returns a picture from whoever linked the game, so it never names the GPU.
- The PNG writer uses `std` only and does not compress. A 320x180 picture is about 170 KB. Step 10 needs a PNG reader and can revisit this.
- Until step 15 the testing suite runs it: `cargo run -p testing-suite -- capture --game flat --frames 2,60,120 --out shots/`. `flat` is 2D and `deep` is 3D. `-- play --game flat` opens a window until it is closed; `--resize 500x300`, for the proof, changes its size after half a second and closes it after one. Stock `eng capture` returns `capture.no_renderer`.

If the graphics device is lost, `capture` draws that tick once more before it fails. A failure names its frame.
Where wgpu panics because of the loss, Rust prints that panic to stderr as plain
text, also when the second try works. The JSON error, if any, comes after it.

## What is added

| Part | Why it is needed |
| --- | --- |
| `bricks/render-retro` | The renderer. Uses `eng-core`, `eng-brick`, `eng-gpu` and `eng-assets`, which are engine libraries, and `wgpu`. It uses no other brick |
| `engine/eng-assets` | A home for content that both the host and any renderer can use. In memory only; step 10 adds files |
| `eng-gpu`: `Frame::picture(width, height)` | One color and depth target of the picture's size. Each frame starts without one, so an old picture is never read |
| `eng-gpu`: `Frame::texture(key, create)`, `Frame::buffer(key, create)` | Uploads content once. Like the existing `Frame::pipeline`: a lost device clears them and the next use uploads again. A key names one item of the content, and published items never disappear, so they cannot pile up. After publishing, the host forgets them ([LLD 10](10-assets.md#the-host)) |
| `eng-gpu`: `Session::picture()` | The bytes that `capture` writes |
| `eng-control`, `eng-cli`: `capture` | The agent's eyes |
| `eng-core`: `every_tick` | [Above](#one-kernel-addition) |

`eng-brick` and `eng-platform` do not change. There are no new external
dependencies. `checks/architecture.py` lets `render-retro` name `wgpu`, and keeps
`eng-assets` free of every other crate.

**Removed from the first design:** the `set-camera` control and its event, which
the brick ignored; screen images, which belong to the HUD in step 11; and vertex
snapping and warped textures, which a later change can add to `Mesh`.

### Swapping the renderer

A second renderer provides the capability `renderer` with the same event names and
fields. A game imports the crate once with `use render_retro as renderer;`. To
swap, it changes that line and the brick in `game.toml`.

## Failures

A bad request stops the game with the first error ([D011](../wiki/decisions.md#d011)).
Nothing is replaced with a placeholder, because an agent would not notice.

| Code | When |
| --- | --- |
| `asset.duplicate_id` | Two items of one type share an ID |
| `asset.missing_reference` | An item names an image that is not there |
| `asset.invalid_data` | A size, rectangle, tile, index or byte count does not fit |
| `render.duplicate_event` | More than one view, `Focus` or `Fog`, or more than two lights, in a tick |
| `render.invalid_view` | A side outside 1 to 1024, or `fov` outside 1 to 179 |
| `render.unknown_content` | A request names an ID or frame that the library does not have |
| `render.invalid_draw` | A number is not finite, a color is longer than `0xRRGGBBAA`, `far` is not beyond `near`, a 3D request comes with `View2d`, or a tick asks for more than the graphics device holds in one buffer. That is often 256 MiB: about 2,200,000 sprites or tiles in view in 2D, and in 3D 1,240,000 sprites or 1,048,576 meshes, maps and changes of image. Only a run with a graphics device finds this one |
| `platform.no_picture` | There is no picture to read, for example when no entity asked for a view or while the window is minimized, or the host returned one with the wrong number of bytes |
| `capture.invalid_args`, `play.invalid_args` | Arguments are unknown or missing |
| `capture.invalid_frames` | Frames are empty, not rising, already past or over the limit |
| `capture.no_renderer` | Nobody gave the host a way to take pictures |

A file that cannot be written returns `io.failed` with the frame. Files already
written stay.

## Delivery

| PR | Contents | Ends with |
| --- | --- | --- |
| 1 | `every_tick`; the `screen` and `renderer` test bricks stop asking; `eng-assets`; the picture target; 2D and text; `capture` | PNGs of `flat` at ticks 2, 60 and 120 |
| 2 | 3D views, meshes, lights, fog, sprites and maps in 3D | PNGs of `deep` at the same ticks |
| 3 | Enlarging, `play` and the closing documents | One picture at several window sizes |

## Proof

Everything runs in CI on the software adapter.

1. `every_tick` runs once per tick, after all reactions, with no event, and not after leaving. Changing a value in it does not compile.
2. The pixels of `flat` match expected values at chosen places. Each ordering rule has overlapping sprites.
3. Moving the view by 0.1 moves a still sprite only by whole pixels, and a followed one not at all.
4. In `deep`, the near object hides the far one, light changes the lit side, fog reaches its color and the dot pattern covers its share.
5. Two runs give identical pictures. The adapter's tolerance for 3D belongs to step 12.
6. The picture is identical at window sizes 320x180, 1000x700 and 100x100, and each window has the right scale, bars or crop.
7. Entities end with the same values with and without drawing, and after a lost device.
8. Each failure code has a case that returns it and one that does not.
9. A Python test decodes a captured PNG with `zlib` and compares it with the picture.
10. `capture` gives the same result through the CLI, JSON-RPC and MCP.

Each PR records build time, dependency count, binary size and the time to draw
1,000 sprites, and attaches its PNGs.
