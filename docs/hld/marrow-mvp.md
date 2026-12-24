# Marrow engine: research and MVP HLD

Dec 20, 2026 · @Ben

**Marrow** is an agent-first Rust game engine. Ben’s mission statement, in his words from the call:

> The lightest engine possible, that can be infinitely extendable. You can build the bones of the game on top of the Marrow, and then you let people build systems on top of that.

**Two projects (Ben’s decision on 20 Dec 2026):**

1. **Marrow engine:** the light Rust kernel with swappable, reusable systems on top.
2. **Narrow language:** a light, hot-reloaded language that is the guardrail layer for agents. Anything that could be mishandled is either caught with a clear error or can’t be written at all, so game-development bugs are stopped before they run. It compiles to Rust for shipped games. What this doc calls the brick language is the Narrow language.

## Viability of the core ideas

All five ideas are viable; the agent language that compiles to Rust is the only one that is a real research risk, and the rest have working prior art.

| Idea | Verdict | Why | Prior art | Main risk |
| --- | --- | --- | --- | --- |
| Agent language: interpreted in dev, pure Rust when shipped | Viable if kept narrow | Code limited to components, systems, controls and events needs no lifetimes, so generating Rust from it is straightforward | [Windjammer](https://docs.rs/crate/windjammer/0.48.0), [Aver](https://docs.rs/aver-lang/0.2.0/aver/) (young); [Mun](https://raw.githubusercontent.com/mun-lang/mun/main/README.md) (LLVM, not Rust) | Interpreter and Rust output behaving differently; building a compiler is real work |
| Tiny kernel with swappable systems above it | Viable, proven | ECS engines already work this way: every feature is a plug-in | [Bevy 0.20](https://bevy.org/news/bevy-0-20/), [Fyrox 1.0](https://fyrox.rs/blog/post/fyrox-game-engine-1-0-0/) | Keeping the contract between systems stable, and their run order predictable |
| Systems exported and added to new games by name | Viable | Packaged plug-ins with manifests and versions are a known pattern | Bevy plug-in crates; [Wasvy](https://docs.rs/crate/wasvy/latest) for WASM mods (experimental) | Systems quietly depending on each other; needs isolation tests and versioning |
| Light retro renderer (2D, 2.5D, PS1/PS2-style 3D) as one swappable piece | Viable and cheap | Rendering at 320×240 keeps 3D about as cheap as 2D; one GPU API covers every platform | [wgpu](https://raw.githubusercontent.com/gfx-rs/wgpu/trunk/README.md); [binary-greedy-meshing](https://docs.rs/crate/binary-greedy-meshing/0.5.2/source/README.md) for voxels | Swapping only works if games describe what to draw and never call the GPU directly |
| No editor, CLI only, with a graph view of the systems | Viable | Agents need text and images, not windows: headless runs, frame capture, JSON queries | [Godot headless CLI](https://docs.godotengine.org/en/stable/tutorials/editor/command_line_tutorial.html), [Bevy Remote Protocol](https://docs.rs/bevy_remote), [bevy\_brp\_mcp](https://docs.rs/bevy_brp_mcp) | Agents must still see results, so frame capture and headless GPU on CI have to work from day one |

**Is the brick language worth it for agents?** Mostly as a guardrail and for instant reload, not because agents struggle to write Rust. [Lauren Tan (@poteto)](https://ai.engineer/code/2026/talks/lauren-tan), a Principal Engineer at SpaceXSI, lets agents ship most changes without deep review by turning every repeated mistake into API design, types or a lint rule whose error names the fix ([pstack summary](https://wanghao-sunsky.github.io/posts/pstack-poteto-guide/)); her team reports about 11,000 PRs a month with a revert rate near 0.5%. Most of that is reachable in plain Rust: a locked brick API, custom lints with [Dylint](https://docs.rs/crate/dylint/6.0.1/source/README.md), `eng check` and headless tests. A brick language goes one step further, because dangerous code can’t be written at all and there is no compile wait in the dev loop. Recommendation: start with Rust plus lints and engine checks, and build the language when agents keep making mistakes that lints can’t stop, or when compile waits become the bottleneck.

## Summary

Treat the engine like an operating system: build a small Rust kernel around `bevy_ecs`, `wgpu` and `winit`, and put every feature, including rendering, into packaged “bricks” that a game turns on in a manifest and an agent drives through one control API. The kernel never knows about pixel art, voxels or physics; it only knows how to load bricks, schedule their systems, expose their controls, and run headless.

Key recommendations for the MVP:

- **Core:** own engine shell on standalone `bevy_ecs` (mature, fast, has reflection), not full Bevy, so Bevy’s release churn stays out of the engine’s public surface.
- **Bricks:** Rust crates or script packages that implement one contract plus a `brick.toml` manifest; compiled in for the MVP, WASM components later for sandboxed third-party bricks.
- **Reuse:** any system built for one game can be exported as a versioned brick (`eng brick export`) into a shared library and added to the next game by name, so later games are mostly story, art and config.
- **Agent surface:** a CLI and a JSON-RPC server that share one command set: run headless for N frames, capture frames, query and edit the world, call brick controls, dump schemas, record and replay input.
- **Rendering:** one swappable renderer brick. The MVP renderer, `render-retro`, draws low-res 2D sprites and low-poly PS1/PS2-style 3D in one pipeline, which covers 2D games, 2.5D side-scrollers and simple 3D platformers. A higher-end renderer can replace it later in the same slot; voxels are a later brick.
- **Brick language:** a small agent-friendly language with one compiler front end and two back ends: an interpreter with hot reload while developing, and Rust code generation for release, so the shipped game is pure Rust with no interpreter. Anything it can’t express stays a native Rust brick.
- **Light MVP:** few crates, few dependencies, no editor, one renderer, simple built-in collision; everything heavier waits for its own brick.
- **Export:** the CLI builds a per-game runner binary with the chosen bricks and packed assets; Windows, macOS, Linux and web (wasm32 + WebGPU/WebGL2) via native CI runners.

There is no editor. Instead, `eng graph` draws a read-only graph of the kernel, the bricks a game uses, how they connect, and each one’s status, so you can see what is inside a game before and during development.

## Modern engine feature set

Every current engine ships the same core set; they differ mainly in how much is editor-bound. The engine here needs the same set, minus the editor, exposed as bricks.

| Engine | Model | What stands out for this design |
| --- | --- | --- |
| [Bevy 0.20](https://bevy.org/news/bevy-0-20/) (Oct 2026) | Rust, ECS, plugins, no stable editor | Everything is a plugin; text scenes (BSN); schedule randomization to test ordering; hot-reloadable `.bsn` and a remote inspector are still future work |
| [Fyrox 1.0](https://fyrox.rs/blog/post/fyrox-game-engine-1-0-0/) | Rust, scene graph, Unity-style editor | Game code runs as plugins; new export CLI for PC, WebAssembly and Android |
| [Macroquad](https://raw.githubusercontent.com/not-fl3/macroquad/master/README.md) | Rust, immediate mode, minimal deps | Same code on desktop, HTML5, Android, iOS; auto-batched 2D; fast builds |
| [Godot 4](https://docs.godotengine.org/en/stable/tutorials/editor/command_line_tutorial.html) | C++, nodes, GDScript, editor | Full command line: headless runs, running a script, exporting, movie capture |
| Unity / Unreal | C# / C++, editor-first | Reference for breadth (animation, audio mixing, UI, networking, profiler, asset pipeline), but automation goes through the editor |

The feature checklist an engine like this eventually needs:

- **Runtime core:** app loop, fixed and variable timesteps, ECS, events, scheduling, time, seeded RNG, error handling.
- **Assets:** loading, hot reload, packing for export, image and audio formats, texture atlases.
- **Scenes:** a text format, prefabs, spawning, save and load.
- **Rendering:** cameras, sprites, tilemaps, meshes, materials and shaders, lighting, post-processing, text.
- **Input:** keyboard, mouse, gamepad, touch, action mapping.
- **Audio:** playback, mixing, spatial sound.
- **Physics and collision:** 2D and 3D, queries, character controllers.
- **Animation:** sprite sheets, tweens, skeletal (later).
- **UI:** in-game HUD and menus (not an editor).
- **Gameplay helpers:** state machines, timers, pathfinding, tile and voxel worlds.
- **Tooling:** logging, profiling, debug draw, inspector, tests.
- **Shipping:** builds per platform, packaging, signing, web builds.
- **Later:** networking, localization, accessibility, mod support.

## What an agent-first engine needs instead of an editor

An agent can’t look at an editor, so everything an editor shows a human must be a command that returns text or an image. These are the features that replace the editor:

| Need | What it means here | Prior art |
| --- | --- | --- |
| Headless runs | Run the game with no window for N frames or until a condition, at a fixed timestep, then exit with a code | Godot’s headless and script runs |
| Frame capture | Render offscreen and write PNGs at chosen frames, so the agent can look at the result | Godot movie capture |
| Determinism | Fixed timestep, seeded RNG, ordered iteration, so a run repeats exactly | [Rapier `enhanced-determinism`](https://rapier.rs/docs/user_guides/rust/determinism/) |
| Record and replay | Save input streams and replay them to reproduce a bug or check a fix | Common in fighting and RTS games |
| Introspection | Query entities, components and resources as JSON; get type schemas | [Bevy Remote Protocol](https://docs.rs/bevy_remote) (JSON-RPC 2.0, `world.query`, `registry.schema`, `rpc.discover`) |
| Live control | Change values and call commands on a running game | BRP mutate and trigger methods; [bevy\_brp\_mcp](https://docs.rs/bevy_brp_mcp) exposes BRP to agents over MCP |
| Text scenes and config | Every scene, prefab and setting is a diffable text file with a schema | Bevy BSN, Godot `.tscn` |
| Hot reload | Assets, scenes and scripts reload without a restart; Rust code reloads in dev only | [Subsecond hot patching for Bevy](https://docs.rs/crate/bevy_simple_subsecond_system/0.1.9) |
| Structured output | Logs, errors and test results as JSON lines with stable codes |  |
| Tests | Scripted assertions on world state plus golden-image checks on captured frames |  |
| Self-description | One command dumps every brick, control, component and config schema, so an agent can plan without reading source | `rpc.discover` |

Two things matter more than any single feature. First, the CLI and the live server must share one command set, so whatever an agent learns works in both. Second, every error must say what to change, because the agent’s next move depends on it.

## Rendering for low-res 2D, PS1/PS2-style 3D and voxels

Use `wgpu` directly: it gives one API over Vulkan, Metal, DX12 and WebGPU, with WebGL2 and OpenGL as best-effort fallbacks, and WGSL shaders translated per platform by Naga ([wgpu README](https://raw.githubusercontent.com/gfx-rs/wgpu/trunk/README.md)). Low resolution is what keeps it cheap.

**Pixel art (MVP):**

- Render the whole game into a small offscreen target at a fixed virtual resolution (for example 320×180), then scale it up to the window by a whole number with nearest-neighbour sampling. Fill rate stays tiny whatever the screen size.
- One batched sprite pass from texture atlases, a tilemap pass drawn in chunks, and an optional palette pass.
- Snap the camera to whole virtual pixels to avoid shimmer.
- The same offscreen target is what headless runs read back for PNG capture, so capture costs nothing extra.

**PS1/PS2-style low-poly 3D (MVP, same renderer):**

- Low-poly meshes (a few hundred to a few thousand triangles each) imported from glTF, with vertex colours or small textures (64 to 256 px) sampled nearest-neighbour.
- Per-vertex lighting from one or two lights plus ambient, and distance fog to hide the draw distance. No shadow maps, no post-processing in the MVP.
- Render at a low virtual resolution (for example 320×240 or 640×480) into the same offscreen target and upscale with the same pass as 2D. That keeps 3D as cheap as 2D and gives the era’s look.
- Optional PS1 touches as material flags: vertex snapping to a coarse grid and affine (warping) textures.
- 2D and 3D share one frame: sprites can be drawn as camera-facing quads in a 3D scene, and a 3D scene can sit behind a 2D HUD.

**2.5D side-scrollers:** a 3D scene seen by a side camera that follows the player, with movement locked to one plane by the character controller. Moving the camera off that plane later turns the same level into a 3D platformer, so one renderer covers 2D, 2.5D and simple 3D.

**Voxels (later brick):**

- Store the world in chunks and turn each chunk into quads with greedy meshing. [binary-greedy-meshing](https://docs.rs/crate/binary-greedy-meshing/0.5.2/source/README.md) meshes a 62³ chunk in about 65 to 340 µs and is used in a Bevy voxel game; [block-mesh](https://docs.rs/crate/block-mesh/latest/source/README.md) is more flexible but about 30 times slower.
- Flat colours per voxel, simple directional light and ambient occlusion baked into vertices; render at low resolution with the same upscale path for a consistent look.
- Ray-marching a 3D texture is an alternative for very small, detailed models; keep it out of the MVP.

**Headless rendering:** `wgpu` can render without a window into a texture. CI machines without a GPU need a software adapter (for example Mesa’s lavapipe on Linux); plan for it in the LLD.

## Scripting language options

Pick the language agents write best and the engine can sandbox; keep Rust for bricks. Comparison from [a Nov 2026 survey of Rhai, Rune and mlua](https://www.pistack.xyz/posts/2026-11-05-rust-embedded-scripting-rhai-rune-mlua/) and [Rhai’s benchmarks](https://rhai.rs/book/about/benchmarks.html):

| Option | Speed | Safety | Agent fit | Notes |
| --- | --- | --- | --- | --- |
| Luau via `mlua` (fastest) | Fastest of the embedded options on raw loops | Sandboxable; strip the standard library, set memory and instruction limits | Lua is well known to models; Luau’s gradual types give a checker agents can run | Has a C FFI boundary |
| Rhai | About 2 to 3 times slower than Python on typical work | Pure Rust, no unsafe; sandbox is what you register, with hard limits | Rust-like syntax, less common in training data | Works in `no_std` and WASM; zero C in the build |
| Rune | Middle | Bytecode VM with instruction budget | Rust-flavoured, best diagnostics | Pre-1.0, APIs change between releases |
| WASM components | Near native | Strong isolation | Any language that compiles to WASM | Best for third-party bricks, heavy for game scripts; see the next section |
| Rust with hot patching | Native | Full trust | Agents write Rust well | Dev only; Subsecond patches only the top binary and runs patched systems one at a time |
| A DSL transpiled to Rust | Native when shipped | Compiler-checked | You design the language | Matches “interpreted in dev, Rust in release”, but it is a compiler project; a later LLD |

None of these compile to Rust, so none fits the goal of shipping a pure Rust game. They stay as the fallback if the brick language in the next section slips: Luau if speed matters most, Rhai if a pure-Rust build does.

## Brick language: agent-written code compiled to Rust

This is doable and fits the brick design: a small statically typed language that runs in an interpreter while developing and compiles to Rust source for release. Development stays fast, rustc does the heavy work at ship time, and the shipped game is pure Rust. No existing language is mature enough to adopt as is, so the recommendation is a small language of your own, shaped around bricks.

| Option | What it is | Fit |
| --- | --- | --- |
| [Windjammer](https://docs.rs/crate/windjammer/0.48.0) | Transpiles to Rust, JavaScript and WASM; infers ownership so no lifetimes are written; aims for “80% of Rust’s power with 20% of the complexity” | Closest general-purpose match, but young and fast-moving, and no interpreter for hot reload |
| [Aver](https://docs.rs/aver-lang/0.2.0/aver/) | Statically typed language “designed for AI-assisted development”, with an interpreter and a Rust transpiler | Same two-back-end shape as this design; version 0.2 with little track record |
| [Mun](https://raw.githubusercontent.com/mun-lang/mun/main/README.md) | Ahead-of-time compiled, statically typed, hot reloading, aimed at games | Compiles through LLVM, not to Rust; only unsupported milestone releases |
| [dyon\_to\_rust](https://lib.rs/crates/dyon_to_rust) | Dyon to Rust transpiler | Abandoned; one release in 2017 |
| Plain Rust with a faster dev loop | Cranelift debug backend (a funded 2026 [Rust goal](https://goals.rust-lang.org/2026/roadmap-fast-builds.html)) plus Subsecond hot patching | No new language and agents write Rust well, but borrow-checker fights and compile waits slow agents, and hot patching can’t change component types |

**Why a brick-shaped language is tractable.** General transpilers to Rust are hard because of ownership and lifetimes, and because rustc errors are hard to map back to the source ([Will Crichton](https://willcrichton.net/notes/rust-the-new-llvm)). Brick code has a narrow shape: components are plain data, systems are functions over queries, plus controls, events and math. In that shape the kernel decides ownership, so the author never writes a borrow and the generator emits plain `bevy_ecs` code.

```text
component Jumper { speed: f32 = 6.0, jump: f32 = 12.0, grounded: bool }

system jump(q: Query<(Jumper, mut Velocity, Input)>) after input {
  for (j, v, i) in q {
    if i.pressed("jump") and j.grounded { v.y = j.jump }
  }
}

control set_jump(e: Entity, height: f32) write { e.Jumper.jump = height }
```

```rust
// generated for release builds
#[derive(Component, Reflect)]
pub struct Jumper { pub speed: f32, pub jump: f32, pub grounded: bool }

pub fn jump(mut q: Query<(&Jumper, &mut Velocity, &Input)>) {
    for (j, mut v, i) in &mut q {
        if i.pressed("jump") && j.grounded { v.y = j.jump; }
    }
}
```

**Pipeline.** One front end parses and type-checks against the brick schemas and produces a typed IR. `eng run` executes that IR in a bytecode interpreter with hot reload in milliseconds. `eng build` turns the same IR into Rust that rustc compiles together with the native bricks. Errors come from the front end with brick-language file and line numbers; an error from rustc on generated code is an engine bug, not the agent’s problem.

**Rules that keep it fast for agents:** Rust-like syntax without references, lifetimes, traits or user generics; value semantics; every effect goes through queries, controls and events; deterministic (no wall clock, seeded random only); one file per brick module.

**Risks and how to handle them:**

- The two back ends could behave differently. Every brick’s tests run in both modes on the deterministic kernel, and world state and captured frames must match.
- A compiler is real work. Keep version 0 tiny and grow it only from what real bricks need.
- Some systems won’t fit the language. They stay native Rust bricks behind the same contract.

## ECS and plug-in (brick) architectures

An ECS gives the “Lego” property for free at the data level: a brick adds component types and systems, and any other brick or script can read them without the two knowing each other. What an ECS doesn’t give is the contract an agent needs: names, schemas and controls. That contract is the engine’s real product.

**ECS choice.** Standalone `bevy_ecs` is the strongest option: parallel scheduling, change detection, observers, reflection for schemas, and the same model as the Bevy Remote Protocol. Bevy 0.20 also added schedule randomization to catch ordering bugs ([release notes](https://bevy.org/news/bevy-0-20/)). Alternatives (`hecs`, `flecs` bindings) are lighter but would mean building reflection and scheduling yourself.

**How bricks can be packaged, in order of effort:**

1. **Static Rust crates** (MVP). Each brick is a crate with a `Brick` trait; the game’s manifest picks them; the CLI generates a small runner that links them. Zero runtime cost, full speed, simple debugging. Adding a brick means a rebuild, which the CLI hides.
2. **Dynamic Rust libraries.** Load `.so`/`.dll`/`.dylib` at runtime. Rust has no stable ABI, so every brick must be built with the exact same compiler and engine version. Not worth it.
3. **WASM components** (later). A brick ships as a WebAssembly component with a WIT interface; the host runs it in `wasmtime` with strong isolation and can hot-swap it. [Wasvy](https://docs.rs/crate/wasvy/latest) already runs WASM components as Bevy systems with hot reload, but calls itself experimental with breaking changes likely. Good for untrusted or third-party bricks; slower at the boundary for per-entity work.

Recommendation: design the `Brick` contract so it can be satisfied by either a Rust crate or a WASM component, ship only the Rust path in the MVP, and keep all brick-to-engine data in reflected, serializable types so the WASM path is mechanical later.

## Cross-platform export

The cheapest reliable path is to build each platform on its own CI runner and let the engine CLI drive it. Cross-compiling from one machine works for Linux, but macOS needs Apple’s SDK and signing, and Windows is simplest on Windows.

| Target | Build | Graphics backend | Notes |
| --- | --- | --- | --- |
| Windows | Native `x86_64-pc-windows-msvc` on a Windows runner | DX12 or Vulkan | Code signing optional for the MVP |
| macOS | Native on a macOS runner, `universal2` for Intel and Apple silicon | Metal | Signing and notarization need an Apple account and a Mac; [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild/) can cross-compile but needs `SDKROOT` set to a macOS SDK |
| Linux | Native or cargo-zigbuild | Vulkan, GL fallback | Easiest; also the headless CI target |
| Web | `wasm32-unknown-unknown` plus `wasm-bindgen` | WebGPU, WebGL2 fallback | Threads and file access are limited; release builds contain no interpreter, so nothing extra to port |

What the export does: read `game.toml`, generate a runner crate that links exactly the listed bricks, pack assets and scripts into one archive (or embed them), build for the target, and write a folder ready to zip. Because games are data plus scripts plus a brick list, the same game exports to every target without code changes.

## MVP high-level design

The MVP is done when an agent, starting from an empty folder and using only the `eng` CLI, can create a 2D, 2.5D or low-poly 3D game, add bricks, write scripts, run it headless, look at captured frames, fix what’s wrong, and export it for Windows, macOS, Linux and web.

*Diagram: Every feature is a brick; the core only loads, schedules and exposes them (MVP architecture · 5 layers, 8 bricks)*

The agent only ever talks to one command set; the core loads bricks and wires their controls to it; bricks are the only place game features live.

### Modules

The engine is a Cargo workspace laid out like an operating system. The kernel is every crate below except `eng-cli`: it knows no game feature, the way the Linux kernel knows no applications. Bricks are the programs above it, and `eng` is the shell.

| Crate | Owns |
| --- | --- |
| `eng-core` | App loop, schedules (Startup, FixedUpdate at 60 Hz, Update, Render), time, seeded RNG, events, error model |
| `eng-brick` | `Brick` trait, `brick.toml` parsing, registry, dependency and capability resolution, control bus |
| `eng-scene` | Text scene and prefab format, load and save, schema validation |
| `eng-assets` | Loading, file watching, hot reload, packing for export |
| `eng-script` | Brick-language front end (parser, type checker), dev interpreter with hot reload, Rust code generator, bindings from brick schemas |
| `eng-control` | The one command set, a JSON-RPC server, an MCP adapter |
| `eng-platform` | `winit` window, `wgpu` device (windowed or headless), input sources, audio device |
| `eng-cli` | The `eng` binary |

MVP bricks, each its own crate: `render-retro` (cameras, sprites, atlases, tilemap, low-poly meshes, text, upscale), `input` (devices to named actions), `audio` (play and mix clips), `collision` (AABB and capsule collision in 2D and 3D, a kinematic character controller), `hud` (minimal in-game UI), `tween` (timers and tweens), `debug` (debug draw and overlays). Real physics (Rapier) is a later brick.

### The brick contract

A brick declares everything the engine and an agent can see. Nothing else leaks out.

A brick comes in one of two kinds. A **native brick** is a Rust crate, for anything per-entity or performance-heavy. A **script brick** is brick-language code, prefabs and assets with a manifest: no Rust to write, hot reloaded while developing and compiled to Rust at release. Most systems an agent builds for a game, such as a platformer controller, a dialogue system or an inventory, start as script bricks and move to Rust only if they get slow.

```toml
# bricks/physics2d/brick.toml
name = "physics2d"
version = "0.1.0"
provides = ["physics2d"]          # capability; two bricks providing the same one conflict
requires = ["core >= 0.1"]
after = ["input"]                  # system ordering against other bricks

[config]                           # typed, defaulted, set per game in game.toml
gravity = { type = "vec2", default = [0, -400] }

[controls.apply_impulse]           # callable from CLI, RPC and scripts
params = { entity = "entity", impulse = "vec2" }
effect = "write"

[controls.raycast]
params = { from = "vec2", to = "vec2" }
returns = "hit?"
effect = "read"
```

```rust
pub trait Brick {
    fn manifest(&self) -> &BrickManifest;           // parsed brick.toml
    fn register(&self, b: &mut BrickBuilder);        // components, resources, events, systems
    fn controls(&self, c: &mut ControlRegistry);     // named handlers with typed params
}
```

Rules that make bricks snap together:

- **Components and resources** are reflected types with generated JSON schemas, so the inspector, scenes and scripts all see them by name.
- **Systems** go into named schedule slots with ordering by brick name, never by internal labels.
- **Controls** are the only way to command a brick. Each has a name, typed params, a return type and an effect class (read or write). The CLI, the RPC server and scripts all call the same handler.
- **Config** is typed with defaults; a game overrides it under `[bricks.<name>]` in `game.toml`.
- **Capabilities** (`provides`) let two bricks offer the same thing, such as a voxel renderer and a 2D renderer, and let the resolver refuse a game that picks both for one slot.

### Reusable bricks and the brick library

The goal is that each game leaves behind bricks the next game can use, so later games are mostly story, art and config.

- **Build in place.** A game keeps its own systems in `mygame/bricks/<name>/`, each with a manifest, its code or scripts, default assets, a sample scene and tests.
- **Export.** `eng brick export <name>` checks that the brick has no references into the game outside its manifest, runs its tests against its own sample scene, stamps a version, and copies it into a brick library (a folder or a git repo).
- **Reuse by name.** `eng brick add platformer-controller@1.2` in another game pulls it from the library; its config goes under `[bricks.platformer-controller]` in `game.toml`.
- **Discover.** `eng brick search` and `eng schema` show each brick’s controls, components, config and sample scene, so an agent can pick bricks without reading their source.
- **Versioning.** Changing a control’s params or a component’s fields is a breaking change and needs a new major version; the resolver refuses games that mix incompatible versions.

### System graph view

There is no editor, but there is a picture of what is inside a game. `eng graph` reads `game.toml`, every brick manifest, test results and status fields, and writes `graph.json` plus a read-only HTML page and Mermaid text for docs. The same JSON comes from `eng serve`, so agents query it too.

- **Nodes:** kernel modules, bricks (version, native or brick language), components, controls, events.
- **Edges:** depends on, provides a capability, reads or writes a component, calls a control, sends an event.
- **Status on each brick:** planned, LLD written, in progress, implemented, tests passing or failing.
- **Before development:** the bricks in this doc can be written as manifests with status `planned`, so the graph doubles as the development tracker from day one.

### Game project layout

```text
mygame/
  game.toml          # name, bricks and their config, window and virtual resolution, start scene
  bricks/            # this game's own bricks, ready to export
  scenes/*.scene.json
  prefabs/*.prefab.json
  src/*.brk          # brick-language systems
  assets/            # images, atlases, glTF meshes, audio
  tests/*.test.brk   # assertions and golden frames
  types/             # generated schemas (do not edit)
```

### CLI surface

Every command prints JSON when given `--json`, and every command also exists as a JSON-RPC method on `eng serve`.

| Command | Does |
| --- | --- |
| `eng new <name>` | Create a project from a template |
| `eng brick add / list / new` | Add a brick to `game.toml`, list available bricks, scaffold a new brick crate |
| `eng schema` | Dump every brick, control, component and config schema; regenerate `types/` |
| `eng check` | Validate manifests, scenes and scripts (brick-language type check) without running |
| `eng run [--headless] [--frames N] [--seed S]` | Run windowed or headless at a fixed timestep |
| `eng capture --frames 1,60,120 --out shots/` | Headless run that writes PNGs of the virtual-resolution frame |
| `eng record` / `eng replay <file>` | Save an input stream; replay it deterministically |
| `eng test` | Run script assertions and golden-frame comparisons |
| `eng serve` | Start a live session: JSON-RPC and MCP for query, edit, control, step, capture |
| `eng inspect <query>` | Query entities and components as JSON (offline, from a run or a live session) |
| `eng ctl <brick>.<control> '<json>'` | Call a brick control |
| `eng build --target <platform>` | Export a runner for `windows`, `macos`, `linux` or `web` |

### Frame loop and determinism

- Simulation runs in FixedUpdate at a fixed step; rendering reads the latest state. Headless runs skip the window but can still render offscreen when a capture is asked for.
- One seeded RNG resource; no wall-clock reads inside systems; ordered iteration wherever order affects results.
- Inputs are events in a stream, so a recording is just the stream, and `eng serve` can step the world one frame at a time.

### Script layer

- A script is either a system (runs every fixed step) or an entity behaviour (callbacks such as `on_spawn`, `on_update`, `on_collide`).
- Scripts reach the world only through component access and brick controls, for example `ctl.physics2d.apply_impulse(e, vec2(0, 200))`. This is what lets the same code compile to Rust for release.
- Sandboxed: no standard I/O, memory and instruction limits per frame, clear error with file and line.
- Hot reload on file change, keeping entity state.

### Rendering pipeline

`eng-platform` gives a `wgpu` device and either a window surface or an offscreen texture. `render-retro` is a brick that provides the `renderer` capability, so a higher-end renderer can replace it later without touching games or other bricks:

1. Clear the virtual-resolution target (for example 320×180 for 2D, 320×240 or 640×480 for 3D).
2. Draw 3D: low-poly meshes with vertex lighting and fog, from a perspective or side camera.
3. Draw tilemap chunks and sprites in batched passes, sorted by layer then y (or as camera-facing quads inside the 3D scene).
4. Draw text and HUD.
5. Draw debug overlays when enabled.
6. Upscale by a whole number with nearest-neighbour sampling to the window, or copy to a readback buffer for PNG capture.

Games talk to the renderer only through components (camera, sprite, mesh, material, light) and controls, never through `wgpu`. A later `render-hifi` or `voxel` brick provides the same capability and reads the same components.

### Errors and output

Logs and errors are JSON lines with a stable code, a message, the file and line when there is one, and a `hint` that says what to change. Exit codes are stable so an agent can branch on them.

### Build and export path

`eng build` reads `game.toml`, generates a runner crate that links the listed bricks, packs `assets/`, `scenes/` and `scripts/`, builds for the target, and writes a ready-to-zip folder. CI uses one native runner per platform (see Cross-platform export).

## MVP scope and open decisions

The MVP proves the loop (agent writes, runs, sees, fixes, ships) on one 2D game; everything else waits for a brick of its own.

**In the MVP:** core loop and schedules, static Rust bricks with manifests and controls, `eng` CLI and `eng serve`, the brick language with its dev interpreter and Rust code generator, eng graph, text scenes and prefabs, asset hot reload, headless runs, PNG capture, record and replay, script tests and golden frames, JSON-lines output, the seven MVP bricks (with one retro renderer for 2D, 2.5D and low-poly 3D), script bricks, brick export to a shared library and reuse by name, export to Windows, macOS, Linux and web.

**Out of the MVP:** voxel rendering, a higher-end renderer, full physics (Rapier), skeletal animation, networking, WASM bricks, transpiling scripts to Rust, Rust hot patching, a visual editor (never), localization, consoles and mobile, signing and store packaging.

**Open decisions for Ben:**

| Decision | Options | Leaning |
| --- | --- | --- |
| ECS base | Standalone `bevy_ecs` / full Bevy as a dependency / own ECS | Standalone `bevy_ecs` |
| Script language | Own brick language / adopt Windjammer or Aver / Rust only with hot patching / Luau (no Rust output) | Own small brick language; plain Rust bricks meanwhile |
| Scene file format | JSON with schemas / RON / TOML | JSON with generated schemas |
| First game to prove the MVP | 2D pixel-art game / 2.5D side-scroller / low-poly 3D platformer | 2.5D side-scroller: it exercises 2D, 3D and the camera in one game |
| Collision | Own AABB and capsule / `rapier` from the start | Own, light; Rapier as a later brick |
| Agent protocol | JSON-RPC only / JSON-RPC plus MCP adapter | Both, one command set |
| Brick library | Local folder / git repo / crates registry / WASM later | Git repo, so bricks are versioned and shared across machines |
| Engine name and license | Open | Ben’s call |

## LLDs to write, in build order

Fifteen LLDs cover the MVP; the first four are the spine, and nothing visual can start until LLD 3 exists. Each milestone ends with something an agent can run.

| # | LLD | Covers | Depends on | Milestone it unlocks |
| --- | --- | --- | --- | --- |
| 1 | Kernel runtime | App loop, schedules, fixed timestep, time, seeded RNG, events, error model, JSON-lines output | None | `eng run --headless --frames N` on an empty world |
| 2 | Brick system | `Brick` contract for native and brick-language bricks, `brick.toml`, registry, dependency and capability resolution, config, control bus | 1 | A hello-world brick with a control |
| 3 | Control API and CLI | Command set, `eng` CLI, JSON-RPC `eng serve`, MCP adapter, `schema`, `inspect`, `ctl` | 1, 2 | An agent can list, query and call controls |
| 4 | System graph view | `graph.json` from manifests and status, HTML and Mermaid output, planned bricks | 2, 3 | The whole planned engine visible before most of it exists |
| 5 | Scenes, prefabs and reflection | Text formats, JSON schemas from reflected types, load and save, validation in `eng check` | 1, 2 | Worlds defined in files |
| 6 | Platform and GPU | `winit` window, `wgpu` device, headless device and software fallback, readback | 1 | A window, or a headless frame |
| 7 | render-retro brick | Virtual resolution and upscale, sprites, atlases, tilemap, low-poly meshes, vertex lighting, fog, cameras (side, follow, free), text, PNG capture | 2, 5, 6 | `eng capture` shows a 2D or 3D scene |
| 8 | Input and record/replay | Devices to actions, input stream, recording format, deterministic replay | 1, 2 | `eng replay` reproduces a run |
| 9 | Brick language and dev interpreter | Syntax, type checker against brick schemas, typed IR, bytecode interpreter, hot reload, error format | 2, 3, 5 | Gameplay written in the brick language and reloaded live |
| 10 | Assets and hot reload | Loading images, audio and glTF meshes, watching, packing format | 1, 5 | Edit an asset, see it change live |
| 11 | Gameplay bricks | `collision` with character controller, `audio`, `tween`, `hud`, `debug` | 2, 7, 9 | A small playable side-scroller |
| 12 | Testing harness | Assertions, golden frames with tolerance, `eng test` output | 3, 7, 8, 9 | Agent can prove a change works |
| 13 | Rust code generator | IR to Rust, error mapping, dual-mode equivalence tests | 9, 12 | Brick-language games build as pure Rust |
| 14 | Brick packaging and library | `eng brick export`, isolation checks, versioning, library layout, `brick add` and `search` | 2, 9, 12 | A system from one game reused in another by name |
| 15 | Build and export | Runner generation, asset packing, per-platform builds, CI matrix, web build | 2, 10, 13 | Shippable builds for all four targets |

After the MVP, in likely order: voxel render brick, a higher-end renderer, Rapier physics, WASM component bricks, scripts transpiled to Rust, Rust hot patching in dev, networking.

## Sources

Pages read on 20 Dec 2026.

- [Bevy 0.20 release notes](https://bevy.org/news/bevy-0-20/)
- [bevy\_remote (Bevy Remote Protocol)](https://docs.rs/bevy_remote)
- [bevy\_brp\_mcp](https://docs.rs/bevy_brp_mcp)
- [bevy\_simple\_subsecond\_system (hot patching)](https://docs.rs/crate/bevy_simple_subsecond_system/0.1.9)
- [Wasvy, WASM modding for Bevy](https://docs.rs/crate/wasvy/latest)
- [Fyrox 1.0 announcement](https://fyrox.rs/blog/post/fyrox-game-engine-1-0-0/)
- [Macroquad README](https://raw.githubusercontent.com/not-fl3/macroquad/master/README.md)
- [Godot command line tutorial](https://docs.godotengine.org/en/stable/tutorials/editor/command_line_tutorial.html)
- [wgpu README](https://raw.githubusercontent.com/gfx-rs/wgpu/trunk/README.md)
- [binary-greedy-meshing README](https://docs.rs/crate/binary-greedy-meshing/0.5.2/source/README.md)
- [block-mesh README](https://docs.rs/crate/block-mesh/latest/source/README.md)
- [Rhai, Rune and mlua compared (Nov 2026)](https://www.pistack.xyz/posts/2026-11-05-rust-embedded-scripting-rhai-rune-mlua/)
- [Rhai benchmarks](https://rhai.rs/book/about/benchmarks.html)
- [Rapier determinism guide](https://rapier.rs/docs/user_guides/rust/determinism/)
- [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild/)
