# LLD 10: Assets and hot reload

**Approved by Ben on 2027-01-01 ([D099](../wiki/decisions.md#d099)), with [plan 10](../plans/10-assets.md).**
The build started on 2027-01-01. Ben confirmed option A for Q1 to Q9 ([D090](../wiki/decisions.md#d090) to
[D098](../wiki/decisions.md#d098)). Needs
[01](01-kernel-runtime.md) and [05](05-scenes.md), and builds on
[07](07-render-retro.md) and [08](08-input-replay.md). Follows
[D068](../wiki/decisions.md#d068), [D069](../wiki/decisions.md#d069),
[D080](../wiki/decisions.md#d080) and [D082](../wiki/decisions.md#d082).
Packing is specified in [LLD 10a](10a-asset-compilation.md).

## Result

A game takes its images, sounds and meshes from files in its project. An agent
changes a file and sees the change in the next picture, without restarting. A
broken file changes nothing: the game keeps the last good content and says what
is wrong. The same project can be packed into one file, and a recording replays
the same way after the files changed.

Not every change can be taken by a running world. A change to `game.toml` or to
the running scene and its prefabs, a removed item, or a sprite with fewer frames
needs a restart, and **a restart loses the running state**.

**Not in this step:** playing sound ([step 11](11-gameplay.md)), loading in the
background, converting or compressing for a target, JPEG, OGG and `data:`
URIs, skinned or animated meshes, watching in a live session, removing an item
from a running world, and a project's own bricks in `eng`
([step 15](15-build-export.md)).

## Vision check

Answers to the [rules in AGENTS.md](../../AGENTS.md#vision-check) ([D070](../wiki/decisions.md#d070)).

| Rule | Answer |
| --- | --- |
| V1 | Entities still speak first and name content by ID in their requests. The host alone reloads. No brick sends anything, and no event is added ([who does what](#who-does-what)). |
| V2 | A brick reads whatever item a request names. It knows no file, entity or game, and no other brick ([who does what](#who-does-what)). |
| V3 | Entities hold all game state. Content is read-only for bricks, comes from files, and is held by the host. A brick keeps only its fixed `Copy` handle ([revisions](#revisions-and-the-tick-boundary)). |
| V4 | Nothing writes a live entity. A changed scene reaches only a new world that the runtime creates ([a changed scene](#a-changed-scene)). |
| V5 | Nothing changes in the kernel: `eng-core` and `eng-brick` stay as they are ([what is added](#what-is-added)). |
| V6 | Another renderer reads the same handle and the same IDs. A game changes one `use` line and `game.toml`, and no entity ([what is added](#what-is-added)). |
| V7 | Two external crates and three commands, each with what fails without it. There is no watcher or archive crate ([what is added](#what-is-added)). |
| V8 | Loading sorts by path and reads no clock or random number. Content changes only between ticks, each change is recorded, and no value from content reaches an entity ([record and replay](#record-and-replay)). |
| V9 | `asset list`, `reload` and `status` print JSON, and `capture` writes PNGs ([commands](#commands)). |
| V10 | The fixed handle with host-held state follows D064 and was checked against V3 and V4. The leaked library of step 07 is replaced, because each revision would stay in memory ([approaches](#approaches)). |

## Approaches

`checks/vision compare` read short drafts of the first two rows of each table,
after the first draft of this design was written. The other rows were not
compared. A number is the reviewer's chance that the draft breaks that rule.

**How new content reaches a running game.**

| Approach | Reviewer | Trade-off |
| --- | --- | --- |
| **The host publishes a whole revision behind the handle a brick already holds, between ticks (chosen)** | No conflict. Unsure: all state lives in entities (0.77), V9 (0.59) | No new event or kernel API. Content is no longer fixed for a whole run |
| A brick loads files when a request names them | Four conflicts (1.00 each): a brick only reads and sends events and has no memory, the same rule for brick code, D042 and D068. Five unsure | The brick would keep a cache |
| An entity holds the revision number and puts it in each request | Not compared | The revision is visible state, but every draw event gains a field and every entity must forward it |
| The host restarts the game for every change | Not compared | Nothing new, but every texture edit loses the running world |

**What a changed scene does.**

| Approach | Reviewer | Trade-off |
| --- | --- | --- |
| **The next world uses it; the running one is untouched (chosen)** | No conflict. Unsure: D024 (0.73), V9 (0.42) | Simple and exact. The running state is given up on restart |
| The host writes the new values into live entities | Six conflicts: brick code never handles an entity's values (1.00), only the entity changes them (0.99), D039 (0.98), V4 (0.97), events are immutable and an entity changes itself (0.96), D032 (0.91). Nine unsure | Someone other than the entity changes its values |
| The runtime removes and creates the changed entities | Not compared | A new kernel API, lost state, and references that point at nothing |

The unsure answers on the chosen rows:

- **All state lives in entities (0.77).** It is the question of [Q1](#open-decisions-for-ben): whether content that can be replaced is still not game state.
- **D024 (0.73)** asks for the sooner result where responsiveness and throughput conflict. A restart trades neither. It gives up your place to keep the entity rule, and [Q2](#open-decisions-for-ben) offers to keep your place.
- **V9 (0.59 and 0.42).** `asset list`, `reload` and `status` print JSON and `capture` writes PNGs, so no person is needed. Only the proof of `play --watch` uses a window.

Archive, decoder and watcher choices are [decisions for Ben](#open-decisions-for-ben).

## Who does what

| | Does |
| --- | --- |
| **The program that linked the game** | Builds a world from a revision, and drops old uploads ([the host](#the-host)) |
| **`eng-control`** | Reads `game.toml`, checks the scenes, stages and publishes revisions, restarts, records and replays |
| **`eng-scene`** | Expands and checks the scenes and prefabs that it is given |
| **`eng-assets`** | Takes the consistent copy of the files, decodes and checks the assets, watches and packs |
| **Entity** | Names content by ID in a request, as in step 07 |
| **Renderer brick** | In `draw`, reads the published content and draws. Sends nothing |
| **Audio brick** (step 11) | Reads a clip and hands it to the device. Nothing about playing comes back |

"The host" in this document means `eng-control` and the program that uses it.
`eng-assets` is host infrastructure like `eng-scene` and `eng-gpu`, not a brick.
It opens no graphics or audio device, reads no TOML and knows no scene. Uploading
stays in the brick that draws or plays.

## Project files

`assets.json` at the project root names every item. A project without it has no
content.

```json
{
  "schema_version": 1,
  "images": { "hero": "art/hero.png", "tiles": "art/tiles.png", "small": "art/small.png" },
  "sprites": { "hero/run": { "image": "hero", "x": 0, "y": 0, "width": 16, "height": 24, "frames": 6, "pivot_x": 8, "pivot_y": 24, "units_per_pixel": 0.0625 } },
  "maps": { "level1": { "image": "tiles", "tile": 16, "columns": 4, "rows": 1, "cells": [0, 1, 1, 2], "units_per_pixel": 0.0625 } },
  "fonts": { "small": { "image": "small", "cell_width": 6, "cell_height": 8, "columns": 16 } },
  "meshes": { "crate": "models/crate.glb" },
  "clips": { "jump": "sounds/jump.wav" }
}
```

- An **ID** is lowercase letters, digits, `-` and `_`, in parts joined by `/`. It is unique within its kind, as in `Library` today. An event holds it as text, and the field that carries it says its kind.
- Every section is optional. Unknown fields and repeated keys are refused.

**Paths.** There is one form, `ProjectPath`: relative to the project, with `/`.
Sources and packs know no other.

- In `assets.json` and in glTF a path is written in that form. An absolute path, a drive, a scheme, `\`, `%`, `.` or `..` parts and empty parts are refused.
- In `game.toml`, scenes and prefabs the rule of [LLD 05](05-scenes.md) stays: `\` becomes `/`, and `.` and empty parts are dropped. The result is a `ProjectPath`, so a scene that loads loose finds the same entry in a pack.
- A path matches the name on disk in every letter. A project that loads on a filesystem that ignores case must load on Linux, so `art/Hero.png` for `art/hero.png` is `asset.missing_file`, with the name on disk in the hint.
- A symbolic link that leaves the project is refused. So are two paths that differ only in letter case.

A scene field can name content. `FieldSpec` gains `asset`, the kind of item
(`image`, `sprite`, `map`, `mesh`, `font` or `clip`), as `target_kind` names the
kind of entity:

```rust
let sprite = FieldSpec {
    name: "sprite".into(),
    field_type: SceneFieldType::String,
    optional: false,
    default: None,
    target_kind: None,
    asset: Some("sprite".into()),
};
```

It goes into the `KindSchema` that `TypeRegistry::register` takes. Registering
refuses `asset` on a field that is not a string, or with an unknown kind. The
typed scene check then refuses a name that the content does not have. The error
names the scene file and the field, not a line, as scene errors do today. Stock
`eng` has no registry, so it cannot check this, as it cannot check entity
references.

## Loading

A **revision** is one checked copy of the project's files, and what was decoded
from them. It holds `game.toml`, `assets.json`, every scene under `scenes/` and
prefab under `prefabs/`, the start scene, every prefab that one of these refers
to, every file that `assets.json` names and every file that those name. Scenes
are read from this copy, never from disk a second time. Its digest is the SHA-256
of [its packed form](10a-asset-compilation.md#pack-layout).

The copy is made in this order, through one `Snapshot`, which reads each file
once:

1. `eng-control` reads and parses `game.toml`.
2. `eng-assets` reads `assets.json` and the files that it names, and decodes them.
3. `eng-control` has `eng-scene` expand every scene and prefab through the snapshot, checks the asset fields against the items of step 2, and notes which prefabs and items each scene uses.
4. `eng-assets` seals the revision. It asks again for the length and modification time of **every path that was asked for, found or not**, and lists `scenes/` and `prefabs/` again. Any difference is `asset.unstable`, so a revision never mixes old and new files. A write that keeps both the length and the time is not seen. A pack that holds a file which nothing read is `asset.invalid_pack`.

```rust
pub trait Source: Send { /* read, list, and stamp: length and modification time */ }
pub struct Folder;  // loose files
pub struct Pack;    // one packed file
pub struct Snapshot<'a>;  // one copy in the making; keeps every path asked for
pub fn load(snapshot: &mut Snapshot<'_>) -> Result<Items, AssetError>;
impl Snapshot<'_> { pub fn seal(self, items: Items) -> Result<Revision, AssetError>; }

pub fn share(items: Items) -> (Content, Publisher);
impl Content   { pub fn read(&self) -> Arc<Items>; }                               // Copy, for bricks
impl Publisher { pub fn publish(&mut self, items: Items) -> Result<(), Removed>; } // one, for the host
```

`eng-scene` reads through its own `SceneFiles` trait (read a file, list a
folder), which `eng-control` puts over the snapshot. It gains no dependency.
`Library` stays for content built in code. `Library::finish` returns `Items`.

| Format | Accepted | Refused |
| --- | --- | --- |
| PNG | 8-bit gray, RGB, palette, with or without alpha, up to 4096x4096. Becomes RGBA8 | 16-bit. The size is checked before decoding. Color profiles are ignored |
| WAV | PCM, 16-bit, 1 or 2 channels, 8,000 to 48,000 Hz, at most 10,000,000 frames. Becomes samples | Every other encoding |
| glTF 2.0 | `.glb`, or `.gltf` with buffers and images in files. Triangles with positions and normals; texture coordinates, vertex colors and indices if present; one PNG base color image | Skins, animations, morph targets, sparse accessors, required extensions, `data:` URIs, two different images |

A mesh is every triangle of the default scene, or of the first, with the node
transforms applied. The base color factor multiplies the vertex colors as
written, because colors are used as written ([LLD 07](07-render-retro.md#one-picture)).
Its image becomes the item `<mesh id>#texture`. glTF and Marrow agree on the axes
and on the top left of an image, so nothing is flipped. Cameras and lights are
ignored. The limits of `Library::finish` hold for files too.

**Files are not trusted.**

- Every size, offset and count from a file is added and multiplied with an overflow check, and compared with what is there before anything is allocated.
- A node that is reached twice, by a cycle or by two parents, is `asset.invalid_data`.
- A mesh that many nodes use counts each time. The loader stops at 1,000,000 triangles or 3,000,000 vertices, before it allocates the next copy.
- `eng-scene` refuses prefab nesting deeper than 128 levels with `scene.invalid_format`. The first prefab in a scene counts as level 1. A chain of about 2,000 nested prefabs overflowed the stack.
- No file may be larger than 256 MiB, and the files of one revision together not larger than 1 GiB (`asset.invalid_data`).

An item has no loading state of its own: a whole revision is
[staged, published or rejected](#revisions-and-the-tick-boundary). `Items` has
one lookup for each kind (image, sprite, map, mesh, font and clip), so a reader
gets an item of the type it asked for, or nothing.

**Dependencies** are recorded while loading: an item uses files and other items,
and a scene uses prefab files and items. `asset list` prints both directions.
Every revision is decoded whole, so nothing is cached that could be stale.

## The host

`eng-control` links no brick and names no graphics crate. The program that does
both gives it this, now the testing suite and from step 15 a generated runner:

```rust
pub trait GameHost: Send {
    /// The kinds and fields that scenes are checked against.
    fn registry(&self) -> &TypeRegistry;
    /// Links the bricks with `content`, defines the entity kinds and spawns `scene`.
    fn build(&mut self, game: &GameManifest, content: Content, scene: Option<ExpandedScene>)
        -> Result<LinkedRuntime, EngineError>;
    /// Drops what the graphics device holds of the old content.
    fn forget_uploads(&mut self) -> Result<(), EngineError>;
}

impl Recorded {
    /// A game whose content comes from a folder or a pack.
    pub fn hosted(host: Box<dyn GameHost>, source: Box<dyn Source>) -> Result<Self, EngineError>;
    /// A game built from the first pack that a recording names.
    pub fn pinned(host: Box<dyn GameHost>, recording: &Path) -> Result<Self, EngineError>;
}
```

The host is part of the `Recorded`, so `SessionHandle::start` and
`start_with_pictures` take it as they take one today, and a window loop that
steps a `Recorded` needs nothing else. `eng-control` calls `share`, keeps the
`Publisher` and gives `build` the `Content`. A restart and a replay call `build`
again; the graphics session and the way to take pictures stay the same.
`Recorded::new` is as before and has no content to reload.

`build` returns `reload.rebuild_needed` when `game.toml` selects a brick that the
program was not built with.

## Revisions and the tick boundary

A brick gets `Content` once, at construction, as it gets `GpuAccess`. It can only
read. Only the host holds the `Publisher`, so a brick cannot change content.

A revision is **staged** when it passed every check. It is **published** when the
next tick opens, before that tick's calls. Two drawings of one tick therefore
stay the same ([D080](../wiki/decisions.md#d080)), and no tick sees two
revisions.

**Every reload that loads successfully replaces or discards the staged
revision:**

| First matching case | Answer | Staged afterwards |
| --- | --- | --- |
| The caller asked for `--restart` | `restarted` | Nothing |
| The game has failed, even if the files are unchanged | `restart_needed` with the tick, error code and message in `reasons` | Nothing |
| The files match the published revision | `unchanged` | Nothing |
| The running world can take the changes | `staged` | This revision |
| The running world cannot take the changes | `restart_needed` | Nothing |

So an edit that is reverted before the next step is never published. A reload
that is [rejected](#invalid-replacements) changes nothing: the published and the
staged revision both stay.

A revision is all or nothing. The running world takes it only if all of this is
true, compared with the published revision:

- `game.toml` and the files of the running scene are the same. A changed asset does not count.
- Every item of the published content is still there, by kind and ID.
- Every sprite has at least as many frames as before.

So every request still names an item and a frame that are there. It does **not**
promise that the request still fits the graphics device. A larger map can push
one tick over what the device holds in one buffer, which is
`render.invalid_draw` ([LLD 07](07-render-retro.md#failures)), and the device can
run out of memory. Such a failure stops the game as it does today. That world
cannot go back to the old content: fix the file and `reload --restart`.

After publishing, and after it builds a new world for a restart or a replay,
`eng-control` calls `forget_uploads`, and the next drawing uploads again. The testing suite's host calls
`GpuAccess::forget_uploads`. It is on `GpuAccess` because the window loop gives a
host nothing else; a brick that called it would only cause another upload.

No value read from content reaches an entity. The host passes `Content` to a
brick. In workspace libraries and binaries, `checks/consistency.py` uses Clippy
to reject `Content::read` outside brick crates. It also refuses a brick crate
that depends on `eng-assets` and declares `sends`.

### A changed scene

`reload` with `restart` builds a new world from the new revision: `build` links
the bricks again and spawns the start scene, and the session stays paused at
tick 0. The old world is replaced only when the new one started, so a scene that
fails to load leaves the old world as it was. The old recording goes with the old
world; `record` first to keep it. A failed game can be restarted this way.

## Invalid replacements

A new revision is built beside the published one. Any failure to read, decode,
resolve or check rejects all of it. The published content stays and the game goes
on. The error is the command's answer, and `status` keeps the last one:

```json
{"code":"asset.missing_file","file":"models/crate.gltf",
 "message":"The mesh \"crate\" needs models/crate.png, which is not there. Chain: assets.json -> models/crate.gltf -> models/crate.png.",
 "hint":"Add the file, or remove the reference."}
```

`AssetError` gains `file` and `line`, and `eng-control` copies them into its
error. `file` is the file that holds the mistake. `line` is given when a JSON
file does not parse or has a wrong shape, and not for a wrong number that is
found later. The first error is reported, in the order of the
[loading steps](#loading), and within a step in path order. At startup there is
no earlier revision, so the game does not start.

## Watching

`eng-assets` compares the length and modification time of every path that the
last load asked for, found or not, and the names under `scenes/` and `prefabs/`.
It reads no clock and uses no operating system events. The host asks every 30
ticks. A change counts when two questions in a row give the same answer, so a
file saved by delete and rename, or written in parts, is taken once and whole.

Only `play --watch` watches, and only loose files. It reloads, and restarts the
world when a restart is needed. A rejected revision is printed to stderr as one
JSON line, and the window goes on. A pack and a replay are never watched. A live
session does not watch: the agent that edits calls `reload`.

## Loose and packed

One loader reads both, through `Source`, so IDs, checks and errors are the same.
A pack holds the revision's files and nothing of the machine that made it, so the
same files in two folders give the same bytes
([LLD 10a](10a-asset-compilation.md)).

## Record and replay

A replay must not depend on files that may have changed. `record` therefore
writes each revision that the world used as `<out>.assets/<digest>.pack`, before
the recording, and the first line names them:

```json
{"recording":1,"start":"9f2c…","assets":[{"from":0,"digest":"4be1…"},{"from":121,"digest":"c07a…"}]}
```

- `from` 0 is the revision that the world was built from. The others are published when that tick opens.
- `replay` looks for the packs in `<file>.assets/`, beside the recording. Moving a recording means moving that folder too.
- `replay` reads every pack first. It then builds the world anew from the first one and publishes the others at their ticks. It reads no project file and watches nothing.
- A pack that is missing or has another digest stops the replay before anything runs (`replay.missing_revision`).
- A later pack that could not have been published, or `assets` on a game built in code, is `replay.invalid_file`.
- Without `assets` the replay uses the current content, as a hand-written or an earlier recording does. To try a fixed file against an old recording, remove `assets`, and also `start` if the scene changed.
- The new field is optional and the version stays 1. A game whose content is built in code writes no field and no packs.
- After `until`, calls and revisions may still be pending. While a revision is pending, `reload` without `--restart` is `reload.replay_pending`: current files must not get into a recorded schedule. `--restart` drops the rest of the replay with the old world.
- `record` in the middle of a replay names the revisions that the world used up to its tick: the same cut that it makes for calls.

**Memory.** Every session can be recorded, so it keeps the files of each revision
that its world used. A file that several revisions share is kept once. A staged
revision that is replaced is forgotten. A reload that would take the kept files
over 1 GiB is `reload.history_full`: `record` first if the run matters, then
`reload --restart`.

## Commands

| Command | CLI | Parameters | Valid in | Result |
| --- | --- | --- | --- | --- |
| `check` | `eng check [--path DIR]` | as today | any state | Also loads every asset, and reports the first `asset.*` error |
| `asset.list` | `eng asset list [--path DIR] [--pack FILE] [--connect A]` | `path?`, `pack?`, not both | any state | The digest, items and files |
| `asset.pack` | `eng asset pack --out FILE [--path DIR]` | `out`, `path?` | any state | Checks, writes the pack, returns `{"path","digest","files","bytes"}` |
| `reload` | `eng reload [--restart] --connect A` | `restart?` | paused, running, failed; with `restart` paused or failed | Builds a revision from the session's files |
| `status` | `eng status --connect A` | none | any state | Adds `assets`, when the game has content |

All are the same in the CLI, JSON-RPC and MCP.

**Offline** means without a live session. `check`, `asset list` and `asset pack`
read the folder or pack named, and `.` without one. In a hosted session,
`asset list` without `path` and `pack` lists the published content. Offline
`reload` is `reload.no_game`, and so is `reload` on a stock `eng serve`, because
stock `eng` links no bricks until step 15, as with `replay`.

```json
{"digest":"4be1…",
 "items":[
  {"kind":"image","id":"hero","file":"art/hero.png","bytes":812,"sha256":"9f2c…","uses":[],"used_by":["sprite:hero/run"]},
  {"kind":"sprite","id":"hero/run","uses":["image:hero"],"used_by":["scenes/arena.scene.json"]}],
 "files":[{"path":"scenes/arena.scene.json","bytes":301,"sha256":"41b7…","uses":["sprite:hero/run"]}]}
```

An item is named `<kind>:<id>` and a file by its path. `file`, `bytes` and
`sha256` are there for an item that has a file of its own. `files` lists scenes
and prefabs. Without a registry, stock `eng` cannot know which scene fields name
items, so it lists only the prefabs that a scene uses.

```json
{"digest":"c07a…","state":"staged","from_tick":121,
 "changed":[{"kind":"image","id":"hero","files":["art/hero.png"],"affects":["scenes/arena.scene.json"]}]}
```

`state` is `staged`, `restart_needed`, `restarted` or `unchanged`. `restart_needed`
adds `reasons`. All four are answers, with exit code 0. `capture` proves the
result: a revision shows from `from_tick`. `status` adds
`"assets":{"published":"4be1…","staged":null,"rejected":null}`, where `staged`
holds `digest` and `from_tick` and `rejected` holds the last error.

| Errors | Class | CLI exit | JSON-RPC |
| --- | --- | --- | --- |
| `asset.invalid_args`, `reload.invalid_args`, `replay.invalid_file` | Usage | 2 | -32602 |
| `reload.replay_pending`, `reload.history_full` | Session state | 1 | -32001 |
| Every other `asset.*`, `reload.no_game`, `reload.rebuild_needed`, `replay.missing_revision` | Project | 1 | -32002 |
| `io.failed` | Input and output | 1 | -32004 |

The testing suite runs the game `gallery`, which loads from files, and serves it
over JSON-RPC or MCP:

```text
cargo run -p testing-suite -- capture --game gallery --project DIR --frames 2 --out shots/
cargo run -p testing-suite -- capture --game gallery --pack gallery.pack --frames 2 --out shots/
cargo run -p testing-suite -- play --game gallery --project DIR --watch
cargo run -p testing-suite -- serve --game gallery --project DIR --listen 127.0.0.1:7878
cargo run -p testing-suite -- serve --game gallery --project DIR --mcp
cargo run -p testing-suite -- replay --game gallery --file bug.jsonl
```

The last one needs no project, because the recording names its packs. A recording
without `assets` also needs `--project` or `--pack`.

## What is added

| Part | What fails without it |
| --- | --- |
| `eng-assets`: snapshot, loader, manifest, revisions, publishing, watching, packs, and `file` and `line` on its errors | Content stays in Rust code |
| `png`, pinned, default features off | No image file can be read. Step 07 left this to this step |
| `gltf`, pinned, default features off, without its image and import parts | No mesh file can be read |
| `serde` and `serde_json` in `eng-assets`, already used in the workspace | No manifest |
| `eng-scene`: `FieldSpec::asset`, and scenes read through a `SceneFiles` trait | Scenes would be read from disk beside the revision, and a wrong name found only in `draw` |
| `eng-control`: `GameHost`, `Recorded::hosted` and `pinned` | Nothing could build a new world from a revision |
| `eng-gpu`: `GpuAccess::forget_uploads` | A changed image keeps its old texture |
| `asset.list`, `asset.pack`, `reload` | An agent cannot inspect, pack or reload |
| `render-retro`: reads the published content once per drawing | It could not see a new revision |
| Testing suite: the game `gallery` and `serve` | Nothing proves files end to end |

SHA-256 moves from `eng-control` to `eng-assets`, which keeps no local
dependency. `eng-control` exports it again, so its users do not change.
`eng-control` gains `eng-assets`, and so does `eng` through it, with
`checks/architecture.py` updated. The PNG and WAV readers' limits are ours;
unpacking PNG data is the crate's. WAV is read with `std`. The pack format is our
own.

A second renderer reads the same `Content`. A new kind of item is a new table in
`eng-assets` that any brick may read.

## Failures

| Code | When |
| --- | --- |
| `asset.duplicate_id`, `asset.missing_reference`, `asset.invalid_data` | As in [LLD 07](07-render-retro.md#failures), now also for files and scene fields |
| `asset.invalid_manifest` | `assets.json` is not valid, has an unknown field, a repeated key, a bad ID or another `schema_version` |
| `asset.invalid_path` | A path leaves the project or is not a plain relative path |
| `asset.duplicate_path` | Two paths differ only in letter case |
| `asset.missing_file` | A named file is not there, or differs in letter case |
| `asset.unsupported_format` | A file uses something outside the [accepted formats](#loading) |
| `asset.unstable` | A file or a scene folder changed while the revision was read |
| `asset.invalid_pack` | A pack has another header or version, a bad index, a wrong digest or a file that nothing reads |
| `asset.invalid_args`, `reload.invalid_args` | Arguments are unknown, missing or do not fit together |
| `reload.no_game` | The host has no game to reload |
| `reload.rebuild_needed` | `game.toml` selects bricks that the program was not built with |
| `reload.replay_pending` | A replay still has a revision to publish |
| `reload.history_full` | The files kept for the recording would pass 1 GiB |
| `replay.missing_revision` | A pack that the recording names is missing or differs |
| `replay.invalid_file` | As in [LLD 08](08-input-replay.md), now also for a wrong `assets` |

A damaged file gives `asset.invalid_data`. Every error has a `hint`. A file that
cannot be written returns `io.failed`.

## Open decisions for Ben

Recommendations are not approvals.

| Question | Options and trade-offs | Recommendation |
| --- | --- | --- |
| Q1. May content change while a game runs? [D068](../wiki/decisions.md#d068) gives as a reason that it never does. **`checks/vision review` is unsure (0.74) that this design respects D068**, and answering A changes that reason | **A.** The host publishes whole revisions between ticks; bricks stay read-only. **B.** Restart for every change: nothing new, but the running world is lost. **C.** Entities hold the revision number: visible, but every request and entity changes | **A** |
| Q2. What does a changed scene do to a running game? | **A.** Only a new world uses it, from tick 0, on `--restart`. **B.** Also replay the recorded calls up to the old tick: keeps your place, but a call that names an entity by number can hit another one. **C.** Write into live entities: breaks the entity rule | **A** |
| Q3. How is an item named? | **A.** By an ID in `assets.json`: moving a file changes no scene. **B.** By its path: no manifest for images, but sprites, maps and fonts have no file of their own. **C.** In Rust code: no reload | **A** |
| Q4. What is the packed form? | **A.** Our own: a header, a sorted index and the files; about 100 lines, no crate, the same bytes everywhere. **B.** Zip: standard tools open it, but a new crate and timestamps to blank. **C.** Tar: the same, and no index | **A** |
| Q5. What reads PNG? | **A.** The `png` crate: small, widely used. **B.** The `image` crate: many formats, much weight. **C.** Our own inflate: no crate, but new code on untrusted bytes | **A** |
| Q6. What reads glTF? | **A.** The `gltf` crate without its extras: it parses and validates, we check bounds and features. **B.** Our own reader on `serde_json`: no crate, about 300 lines of offset arithmetic to get right | **A** |
| Q7. Which sound files, and where decoded? | **A.** 16-bit WAV, our own reader, decoded to samples in `eng-assets`; step 11 plays them. **B.** The `hound` crate: less code of ours. **C.** OGG Vorbis: smaller files, a larger decoder | **A** |
| Q8. Who watches files? | **A.** Polling with `std`, only in `play --watch`. **B.** The `notify` crate: faster, with code per operating system. **C.** Live sessions watch too: less to call, but content changes that the agent did not ask for | **A** |
| Q9. How does a replay survive changed files? | **A.** `record` writes the packs beside the recording: exact, costs disk in proportion to content times changes, and up to 1 GiB of memory in a session. **B.** Record only the digest and refuse when files differ: small, but the recording dies with the edit. **C.** Use today's files: pictures can differ silently | **A** |

## Delivery

Each PR starts with its failing tests.

| PR | Contents | Ends with |
| --- | --- | --- |
| 1 | Manifest, paths, images and sounds | Images and sounds decoded from files, equal to content built in code, and each refusal |
| 2 | glTF, the snapshot and dependencies | A whole fixture project loaded, and the chain of a missing texture |
| 3 | Packs, scene asset fields, `check`, `asset list` and `asset pack` | Two equal packs from two folders |
| 4 | Publishing at a tick, `reload` and `--restart`, the game `gallery`, `serve` | Pictures before and after an edit |
| 5 | `record` and `replay` with revisions | A replay that matches after the files changed |
| 6 | `play --watch` and the closing documents | An edit shown in a window |

## Proof

Written before the code. Everything but the window runs in CI on the software
adapter. [Plan 10](../plans/10-assets.md#verification) names the test of each line.

1. Images, sounds and meshes from files equal the same content built in code.
2. Each failure code has a case that returns it and one that does not. A refused file names itself and its chain.
3. A PNG that claims 100,000 pixels, a truncated buffer, an accessor past its end, a node cycle, a mesh used too often, an index longer than its pack and a pack with a wrong length are refused without a crash.
4. A pack of one project from two folders is byte for byte the same. Loose and packed give the same list and pictures.
5. Replacing an image changes the picture from `from_tick`, and not the drawing of the tick before it. Entities are equal with and without the reload.
6. A broken replacement leaves the picture and `digest` as they were, and the next good file is taken. A reverted edit is not published. A file that changes while another is read rejects the revision.
7. A changed prefab answers `restart_needed` and leaves the world; with `--restart` the new values are there at tick 0. A broken prefab keeps the old world.
8. A removed item and a lost frame answer `restart_needed`, in a session too.
9. A game recorded across a reload, then with its files changed and deleted, replays with equal entities and equal pictures. Recording the replay gives the same bytes. `reload` is refused while a recorded revision is pending.
10. `check`, `asset list`, `asset pack` and `reload` give the same results through the CLI, JSON-RPC and MCP.
11. The watcher takes a delete-and-rename save once, and nothing while a file is half written.
12. On macOS, `play --watch` shows an edited image without restarting.

Each PR records build time, dependency count and binary size.
