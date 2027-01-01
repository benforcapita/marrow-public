# LLD 05: Scenes, prefabs and reflection

**Implemented ([D058](../wiki/decisions.md#d058), [D059](../wiki/decisions.md#d059)); plan in [plan 05](../plans/05-scenes.md).** Needs
[00](00-architecture.md), [01](01-kernel-runtime.md),
[01a](01a-ecs-adapter.md), [02](02-brick-system.md) and
[03](03-control-api.md). Follows [D002](../wiki/decisions.md#d002),
[D017](../wiki/decisions.md#d017), [D036](../wiki/decisions.md#d036) to
[D042](../wiki/decisions.md#d042), [D045](../wiki/decisions.md#d045),
[D046](../wiki/decisions.md#d046), [D055](../wiki/decisions.md#d055),
[D056](../wiki/decisions.md#d056), [D057](../wiki/decisions.md#d057) and
[D058](../wiki/decisions.md#d058).

| Part | State |
| --- | --- |
| [Open decisions for Ben](#open-decisions-for-ben) | Settled — Q1–Q4 Option A ([D058](../wiki/decisions.md#d058)) |
| [Boundary and scope](#boundary-and-scope) | Implemented |
| [Reflected type registry and JSON schemas](#reflected-type-registry-and-json-schemas) | Implemented |
| [Scene and prefab file formats](#scene-and-prefab-file-formats) | Implemented |
| [Prefab expansion, references and overrides](#prefab-expansion-references-and-overrides) | Implemented |
| [Validation, two-phase spawning and cleanup](#validation-two-phase-spawning-and-cleanup) | Implemented |
| [Deterministic saving and round-trip](#deterministic-saving-and-round-trip) | Implemented |
| [Control API and CLI integration](#control-api-and-cli-integration) | Implemented |
| [Failure cases and verification](#failure-cases-and-verification) | Implemented |

## Boundary and scope

`eng-scene` maps diffable text scene and prefab files to registered entity kinds,
validates them against generated schemas before spawning, spawns them through
the runtime with forward entity references resolved, and saves live worlds back
to deterministic text without leaking ephemeral runtime entity IDs.

- **Outside the kernel, ships with games:** `eng-scene` lives at
  `engine/eng-scene` as a runtime-capable crate outside `kernel/`
  ([LLD 00](00-architecture.md)). An exported game may include `eng-scene`
  without pulling in `eng-control`, `eng-cli`, JSON-RPC/MCP servers, or graph
  tooling.
- **Strict dependency boundaries (`checks/architecture.py`):**
  - `eng-scene` may depend only on `eng-core` locally
    (`ALLOWED_LOCAL["eng-scene"] = {"eng-core"}`; never `bevy_ecs`,
    `eng-brick`, `eng-control`, `eng-cli`, or any brick crate).
  - `eng-control` adds `eng-scene` to its allowed local dependencies
    (`{"eng-core", "eng-brick", "eng-scene"}`) so `eng check` and `eng schema`
    share one validator and one schema generator.
  - `eng-cli` adds `eng-scene` to its **transitive** normal-dependency
    allowlist (`{"eng-control", "eng-core", "eng-brick", "eng-scene"}`) **and**
    to `FORBIDDEN_DIRECT["eng-cli"]` (`{"eng-core", "eng-brick", "eng-scene"}`)
    so direct `eng-cli -> eng-scene` imports remain forbidden while transitive
    linkage through `eng-control` passes `checks/architecture.py`.
  - `testing-suite` adds `eng-scene` to `ALLOWED_LOCAL["testing-suite"]` for
    end-to-end scenario and round-trip proofs.
- **Additive `eng-brick` touchpoints (`kernel.md` untouched):**
  - `GameData` (`#[serde(deny_unknown_fields)]`) in
    `kernel/eng-brick/src/manifest.rs` adds optional
    `start_scene: Option<String>` with a `GameManifest::start_scene(&self)`
    accessor.
  - `LinkedGame` in `kernel/eng-brick/src/control.rs` adds a thin host-only
    passthrough to attach a validated two-phase scene startup plan to its inner
    `RuntimeBuilder` before `LinkedGame::initialize()`.
- **Preserves the brick/entity rule and `kernel.md`:** A scene lists entities
  and their starting values. Only the runtime creates entities
  ([D037](../wiki/decisions.md#d037)); bricks do not load, query, spawn, or
  mutate scenes or entities ([D041](../wiki/decisions.md#d041)). Settings
  entities (camera parameters, rules, difficulty) are ordinary entities in a
  scene ([D042](../wiki/decisions.md#d042), [D055](../wiki/decisions.md#d055)).
  Nothing in step 05 changes [the kernel view](../wiki/kernel.md).
- **Zero new external dependencies (under Q1=A and Q3=A):** Parsing,
  serialization, and schema generation use the workspace's existing `serde` and
  `serde_json` crates. No `bevy_reflect`, `schemars`, or third-party schema
  crate is added.

**Out of scope for step 05:** asset loading, packing, and hot-reload watching
([step 10](10-assets.md)), GPU or renderer presentation of scene data
([steps 06–07](07-render-retro.md)), anything for Narrow
([step 09](09-narrow-framework.md)), sample gameplay mechanics
([step 11](11-gameplay.md) — step 05 uses neutral fixtures even after Q2 is
settled), and adding live scene-mutation commands to `eng serve` (deferred
until asset/scene hot reload in step 10).

## Open decisions for Ben

No implementation or plan starts until Ben approves this LLD and settles Q1–Q4
([D046](../wiki/decisions.md#d046)). Q1 and Q2 come directly from
[open decisions](../README.md#decisions-for-ben); Q3 and Q4 settle the
reflection and kernel-boundary mechanisms for step 05.

### Q1. Scene and prefab file format

`docs/README.md` leaves the text format for scenes and prefabs open between
JSON, RON, and TOML.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. JSON with generated JSON Schema (`.scene.json`, `.prefab.json`) (Recommended)** | Scenes and prefabs are canonical UTF-8 JSON documents validated against generated Draft 2020-12 JSON Schemas. | Zero new parser dependencies (`serde_json` is already in the workspace), native `null` for clearing optional fields in overrides, identical wire representation to `eng-control`/`inspect`/`schema`, and first-class agent/IDE validation via JSON Schema. **Cost:** no inline comments in scene files (descriptions can live in explicit string fields if needed). |
| **B. RON (`.scene.ron`, `.prefab.ron`)** | Rust-like text syntax with comments and trailing commas. | Friendly for hand-editing by Rust developers. **Cost:** adds the `ron` dependency to shipped games, has no standard JSON Schema ecosystem, and diverges from Marrow's JSON-first agent surface (`AGENTS.md`). |
| **C. TOML (`.scene.toml`, `.prefab.toml`)** | Matches `game.toml` and `brick.toml`. | Reuses existing `toml` crate. **Cost:** deeply nested prefab override tables are verbose in TOML, and TOML has no `null` value to distinguish "clear optional field to `None`" from "inherit prefab default". |

**Recommendation:** **Option A** — `.scene.json` and `.prefab.json` with
generated Draft 2020-12 JSON Schemas.

### Q2. First sample game

`docs/README.md` and `docs/TASKS.md` ask to settle the first sample game at
step 05 so steps 07–11 target one coherent vertical slice. Step 05 itself still
uses neutral engine fixtures and keeps all sample mechanics outside the kernel.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. 2.5D side-scroller (Recommended)** | 3D low-poly scene viewed by a side/follow camera with movement constrained to a plane, combining sprites, meshes, and a 2D HUD in one frame. | Exercises every major MVP brick (`render-retro` 2D+3D pipeline, `input`, `collision`, `audio`, `tween`, `hud`, `debug`) in one small vertical slice without full 3D camera complexity. |
| **B. Pure 2D game** | Orthographic 2D sprites and tilemap only. | Smaller asset and collision footprint, but leaves the 3D mesh, lighting, and perspective camera paths of `render-retro` unexercised by the sample. |
| **C. Low-poly 3D platformer** | Free/follow 3D camera and 3-axis kinematic movement. | Exercises full 3D navigation early, but adds camera-collision and 3D level-authoring scope before the MVP loop is proven. |

**Recommendation:** **Option A** — 2.5D side-scroller (with neutral fixtures in
step 05; sample gameplay arrives in step 11).

### Q3. Reflection and schema registry mechanism

Entity value types live in game/host code, while `eng-scene` and `eng-control`
must inspect field metadata, validate values, construct entities, and emit JSON
Schemas.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Explicit Marrow `TypeRegistry` in `eng-scene` (Recommended)** | Games register each entity kind in a `TypeRegistry` with a `KindSchema` (name, `BTreeMap<String, FieldSpec>`, and pure `construct` / `inspect` callbacks) using Marrow's six canonical field types. | Zero `bevy_reflect` dependency, preserves strict Option B ECS isolation ([LLD 01a](01a-ecs-adapter.md)), deterministic `BTreeMap` ordering, and guarantees one source of truth for validation, JSON Schema generation, and inspection. **Cost:** small explicit registration block per entity kind (until Narrow generates it in step 13; since [D088](../wiki/decisions.md#d088) nothing generates it). |
| **B. Wrap `bevy_reflect` inside `eng-core`** | Derive `Reflect` on entity structs and translate Bevy type info into JSON Schema. | Less manual field listing in Rust. **Cost:** leaks Bevy derive macros and trait bounds past `eng-core::ecs::adapter`, violating [LLD 01a](01a-ecs-adapter.md) and increasing compile time and binary size. |

**Recommendation:** **Option A** — explicit Marrow `TypeRegistry` in
`eng-scene`.

### Q4. Two-phase scene spawning and optional inspection values (`eng-core` boundary)

Forward and mutual entity references (`A -> B` and `B -> A`) require allocating
all `Entity` handles before constructing entity value structs `V`, and
round-tripping `Option<T>` fields requires distinguishing explicit `None` from
missing fields during `Runtime::inspect()`.

| Option | How it works | Trade-offs |
| --- | --- | --- |
| **A. Narrow host-only two-phase startup hook on `RuntimeBuilder`/`LinkedGame` + `InspectValue::Null` (Recommended)** | Add a strictly host-only two-phase startup registration on `RuntimeBuilder` (with a thin passthrough on `eng_brick::LinkedGame`, executed inside `RuntimeBuilder::initialize()` right after `Brick::startup` alongside `Kind::at_start`: phase 1 allocates all `Entity` handles in sorted logical-ID order; phase 2 invokes each kind's pure constructor with an `EntityResolver` map and aborts `initialize()` atomically on error) plus `InspectValue::Null` on `eng_core::InspectValue` (with non-finite `f32` guarded in `eng-control`'s `encode_inspect_value`). Never reachable from `Brick`, `System`, `ReadSystem`, or `Me`. | Keeps all initial scene spawning inside `initialize()` before tick 0 (preserving [D027](../wiki/decisions.md#d027) and [kernel.md](../wiki/kernel.md)), guarantees atomic zero-leak failure cleanup, and makes optional fields round-trip losslessly through `Runtime::inspect()`. **Cost:** small additive host-only API in `eng-core` and `LinkedGame` passthrough in `eng-brick` (`kernel.md` unchanged). |
| **B. Post-init `Runtime::spawn_scene` mutation API** | Spawn scene batches into an already-initialized `Runtime` after `initialize()`. | Supports hot-swapping scenes without recreating `Runtime`, but requires mid-world rollback on partial failure and introduces ad-hoc entity creation outside startup/tick boundaries before step 10 needs hot reload. |

**Recommendation:** **Option A** — host-only two-phase startup hook in
`RuntimeBuilder::initialize()` + `InspectValue::Null`.

## Reflected type registry and JSON schemas

`eng-scene` owns one `TypeRegistry` that describes every reflectable entity
kind. Validation, spawning, `Runtime::inspect()` projection, scene saving, and
`eng schema` JSON Schema generation all read from this same registry.

### Canonical field types

To stay aligned with `eng-brick::FieldType` ([LLD 02](02-brick-system.md)) and
`eng-control::schema` ([LLD 03](03-control-api.md)), step 05 supports the exact
six scalar field types:

| Type name | Rust type | JSON representation | Validation rules |
| --- | --- | --- | --- |
| `bool` | `bool` | JSON boolean (`true` / `false`) | Rejects integers and strings. |
| `i64` | `i64` | JSON integer in `i64::MIN..=i64::MAX` | Rejects floats (e.g. `1.0` or `1.5`), booleans, strings, and out-of-range integers. |
| `u64` | `u64` | JSON integer in `0..=u64::MAX` | Rejects negative integers, floats, booleans, strings, and out-of-range integers. |
| `f32` | `f32` | JSON finite number representable as finite `f32` | Rejects `NaN`, `±Infinity`, overflow to infinity, booleans, and strings; normalizes `-0.0` to `0.0` on save. |
| `string` | `String` | JSON string | Valid UTF-8 string; rejects non-strings. |
| `entity` | `Entity` | Logical entity ID string (e.g. `"player"` or `"squad-a/leader"`) | Must resolve to an existing entity in the expanded scene (and match `target_kind` when constrained). Never a raw numeric runtime ID. |

Every `FieldSpec` carries:

- `name: String` — lowercase snake_case identifier matching `^[a-z][a-z0-9_]*$`
  and the kind's inspected field key.
- `field_type: SceneFieldType` — one of the six types above.
- `optional: bool` — when `true`, `null` is a valid value (mapped to
  `InspectValue::Null` on inspect and serialized as JSON `null` on save) and
  omitting the field defaults to `None` unless `default` is set.
- `default: Option<SceneValue>` — optional default value applied when a field is
  omitted in a scene/prefab. `default` must match `field_type` (checked when
  registering the `KindSchema`; invalid defaults fail closed). `entity` fields
  may not declare a non-null literal default.
- `target_kind: Option<String>` — valid only when `field_type == Entity`;
  restricts references to entities of that registered kind.

### `KindSchema` and `TypeRegistry` invariants

- Kind names must be lowercase kebab-case (`^[a-z][a-z0-9-]*$`).
- Matching `RuntimeBuilder::entity`'s `TypeId` uniqueness invariant in
  `eng-core`, two registered kinds in a `TypeRegistry` may not share the same
  Rust value type `V`.
- Individual `register::<V>(...)` calls validate the kind name, duplicate kind
  name, duplicate Rust `TypeId`, field name grammar, invalid default types, and
  `target_kind` on non-`entity` fields, returning a deterministic `SceneError`
  (never panicking).
- Cross-kind `target_kind` existence is validated in `TypeRegistry::validate()`
  (and automatically before `to_json_schema()`, scene validation, or spawning),
  **not** during individual `register` calls — so self-referencing kinds (such
  as `fighter.target -> fighter`) and mutually-referencing kinds (`A <-> B`)
  register in any order.
- Each registered kind pairs its `KindSchema` with:
  - a pure `inspect` projection matching `Kind::inspect_with` (returning
    `BTreeMap<String, InspectValue>` whose keys and value variants match the
    registered `FieldSpec`s), and
  - a pure `construct` callback taking resolved `BTreeMap<String, ResolvedValue>`
    and returning `Result<V, SceneError>`.
- `TypeRegistry::to_json_schema()` validates the registry and generates a
  deterministic Draft 2020-12 JSON Schema bundle (`{ "scene": ..., "prefab": ... }`)
  using `BTreeMap` everywhere:
  - `$defs` lists every registered kind in sorted kind-name order with two
    definitions per kind: `<kind>` (full `values` object with
    `additionalProperties: false` and `required` containing every field where
    `!optional && default.is_none()`) and `<kind>_override` (partial `values`
    object with `additionalProperties: false` and no `required` array, allowing
    any subset of that kind's declared fields).
  - Top-level `.scene.json` enforces `additionalProperties: false` on its
    envelopes and dispatches each direct `entities[]` item's `values` by `kind`
    using Draft 2020-12 `oneOf` (one branch per registered kind with
    `"kind": { "const": "<name>" }` and `"values": { "$ref": "#/$defs/<name>" }`,
    and listing `"values"` in that branch's `required` array whenever the kind
    has at least one required field so omitting `"values"` cannot bypass nested
    `required`).
  - Top-level `.prefab.json` dispatches each `entities[]` item's `values` by
    `kind` against `#/$defs/<kind>_override` (partial `values`, no `required`
    fields) because a base prefab may legitimately leave a required field to be
    supplied by an instantiating scene's `overrides`; effective required fields
    are enforced post-expansion by `eng-scene`.
  - `prefabs[].overrides` maps accept partial field objects matching `anyOf` of
    `#/$defs/<kind>_override` (since a child entity's concrete kind is only
    known after expanding the referenced `.prefab.json`). Their names match the
    pattern of an expanded ID, so `self` is refused as the loader refuses it.
  - Without any registered kind, `entities[]` items and `overrides` values are
    `false`, because Draft 2020-12 forbids an empty `oneOf` or `anyOf`. Only an
    empty list or map then passes.
  - `entity` fields carry `type: "string"` (or `["string", "null"]` when
    `optional`) with the **entity-reference grammar** regex
    `^(self|/?[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*)$` (matching `"self"`,
    root-anchored `"/player"`, and local/expanded paths) and an
    `x-marrow-target-kind` annotation when `target_kind` is set.
  - **Deliberate strictness delta vs. Draft 2020-12 and runtime-only checks:**
    Draft 2020-12 `"type": "integer"` accepts `1.0` and IEEE-754 `f64` external
    validators lose exact precision beyond `±2^53`; `eng-scene`'s runtime
    validator deliberately rejects decimal notation (`1.0`) for `i64`/`u64` and
    enforces exact 64-bit integer bounds. Post-expansion invariants (effective
    required fields after override merging, prefab cycle detection, duplicate
    expanded IDs across prefabs, reference target existence, and `target_kind`
    matching) are runtime-only checks enforced by `eng-scene`.
  - `eng_control::project_schema_with_registry(&root, Some(&registry))` serves
    this exact generated schema bundle so agents and external validators stay
    aligned with runtime validation.

## Scene and prefab file formats

Assuming Q1=A (JSON), both formats use UTF-8 JSON with `schema_version = 1` and
strict `deny_unknown_fields` on every envelope object.

### Logical entity ID grammar

Every entity in a scene or prefab has a logical `id`:

- **Prefab local ID** (inside a `.prefab.json`'s `entities` list): single
  lowercase kebab-case segment `^[a-z][a-z0-9-]*$`, rejecting the reserved
  token `"self"`.
- **Scene entity ID / Expanded ID** (inside a `.scene.json`'s `entities` list
  and after prefab namespacing): canonical slash-separated segments
  `^[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*$`, where no segment may be `"self"`
  (e.g. `"player"`, `"wave-a/scout"`, `"room-1/squad-a/leader"`). Allowing
  canonical slash-separated IDs on direct scene `entities` ensures that a
  flattened saved scene (with prefab-origin IDs like `"wave-a/scout"` and
  `prefabs: []`) reloads cleanly under the exact same parser and grammar.
- **Prefab instance ID:** single lowercase kebab-case segment
  `^[a-z][a-z0-9-]*$` (rejecting `"self"`), unique within its enclosing scene
  or prefab; any collision between a direct scene entity ID and an expanded
  prefab entity ID fails with `scene.duplicate_entity`.

### Scene document (`scenes/<name>.scene.json`)

```json
{
  "schema_version": 1,
  "name": "arena",
  "entities": [
    {
      "id": "player",
      "kind": "fighter",
      "values": {
        "health": 100,
        "target": "wave-a/scout"
      }
    }
  ],
  "prefabs": [
    {
      "id": "wave-a",
      "prefab": "prefabs/squad.prefab.json",
      "overrides": {
        "scout": {
          "health": 25,
          "target": "/player"
        }
      }
    }
  ]
}
```

- `schema_version` (required `u64`): must be `1`.
- `name` (optional `String`): human-readable scene label.
- `restores_world` (optional `bool`, defaults to `false`): set only by
  `save_scene`. Loading a marked file restores a saved world, so the runtime
  replays nothing: it skips `Kind::at_start` entities **and** `Brick::startup`
  systems, because the file already carries everything they generated
  ([D062](../wiki/decisions.md#d062)). Loading an unmarked authored scene keeps
  both.
- `entities` (optional array, defaults to `[]`): direct entity definitions
  `{ "id", "kind", "values"? }`.
- `prefabs` (optional array, defaults to `[]`): prefab instantiations
  `{ "id", "prefab", "overrides"? }`, where `prefab` is a normalized
  project-relative path obeying the unified containment rule below (rejecting
  absolute paths, Windows drive/root prefixes, any `..` segment, and symlink
  escapes outside the canonical project root).

### Prefab document (`prefabs/<name>.prefab.json`)

```json
{
  "schema_version": 1,
  "entities": [
    {
      "id": "leader",
      "kind": "fighter",
      "values": {
        "health": 60,
        "target": null
      }
    },
    {
      "id": "scout",
      "kind": "fighter",
      "values": {
        "health": 40,
        "target": "leader"
      }
    }
  ],
  "prefabs": []
}
```

- Prefabs have the same `schema_version`, `entities`, and optional nested
  `prefabs` fields as scenes (no `name` required). A prefab may carry neither
  `name` nor `restores_world` (`scene.invalid_format` otherwise).
- A prefab may instantiate nested prefabs, allowing hierarchical composition.

## Prefab expansion, references and overrides

Expansion transforms a scene and its referenced prefabs into a flat, canonical,
deterministic `ExpandedScene` (`BTreeMap<String, ExpandedEntity>`) before any
entity is allocated.

### Expansion order and cycle detection

1. Apply one unified path containment rule across `game.toml`'s `start_scene`,
   `scenes/` / `prefabs/` discovery in `eng check`, and prefab reads
   (`scene.invalid_format` on violation):
   - Convert `\` to `/` and reject absolute paths, Windows drive/root prefixes,
     and **any** `..` path component (including paths like
     `prefabs/../prefabs/a.prefab.json`).
   - Collapse redundant `./` and `//` segments into a canonical project-relative
     display path (e.g. `prefabs/a.prefab.json`).
   - Canonicalize via `fs::canonicalize` and verify the resolved file stays
     strictly within the canonical project root so symlinks cannot escape the
     project.
2. Maintain an active recursion stack `Vec<(PathBuf, String)>` pairing each
   file's **canonical file identity** (`PathBuf` from `fs::canonicalize`) with
   its normalized project-relative display path (starting with the root scene
   or prefab). Before descending into a prefab, check if its canonical file
   identity is already on the stack.
   - Keying on canonical file identity ensures an in-root symlink alias is
     caught immediately on first revisit rather than looping an extra hop.
   - If present, fail immediately with `scene.prefab_cycle` and format the
     **full reference chain** using normalized project-relative display paths
     (e.g. `prefabs/a.prefab.json -> prefabs/b.prefab.json -> prefabs/a.prefab.json`),
     annotating the canonical target path if a symlink alias was used.
   - Diamond DAGs (a scene or prefab instantiating the same leaf prefab twice
     under different instance IDs) are valid and must **not** trigger a cycle
     error.
3. Namespace every expanded entity ID inside instance `<inst>` as
   `<inst>/<child_id>` (and recursively `<outer>/<inner>/<child_id>`).
4. Reject any duplicate expanded entity ID across direct entities and expanded
   prefabs with `scene.duplicate_entity`, naming both conflicting sources.

### Override precedence

Overrides merge **per field** (not whole-entity replacement) in strict lowest-to-highest
precedence order:

1. **Schema default** (`FieldSpec::default`, or `None` for `optional: true`
   fields with no default).
2. **Base prefab entity `values`** declared inside the leaf prefab.
3. **Nested prefab instance `overrides`** (from innermost enclosing prefab
   outward to the top-level scene).
4. **Top-level scene instance `overrides`**.

Additional override rules:

- Override keys are local child paths relative to that prefab instance (e.g.
  `"scout"` or `"sub/scout"`). An override key that does not match any entity
  produced by that prefab instance fails with `scene.invalid_override`.
- An explicit `null` value in `overrides` clears an inherited prefab value or
  schema default to `None` when `optional == true`, and fails with
  `scene.type_mismatch` when `optional == false`.
- Unknown field names in `values` or `overrides` fail with
  `scene.unknown_field` (never silently ignored).

### Entity reference resolution

Entity references are strings written in `entity`-typed fields (matching
`^(self|/?[a-z][a-z0-9-]*(/[a-z][a-z0-9-]*)*)$`):

- **`"self"`** always resolves to the **target entity's** own expanded ID,
  whether written in the entity's own `values` or in an outer `overrides` entry.
- **Root-anchored (`/<path>`)** (e.g. `"/player"` or `"/room-1/squad-a/leader"`)
  resolves as an exact expanded ID from the scene root (stripping the leading
  `/`).
- **Unqualified (`<path>`)** resolves in the **lexical (authoring) scope** of
  the file/instance that wrote the reference — **not** the overridden target's
  inner scope — so an override written in a scene or outer prefab is never
  silently shadowed by a child inside the target prefab:
  - A reference written in a scene's `entities` or in a scene's
    `prefabs[].overrides` has authoring prefix `""` (scene root) and resolves
    directly at the scene root.
  - A reference written in a prefab's `entities` or in a prefab's nested
    `prefabs[].overrides` (when that prefab is instantiated at `<prefix>`, e.g.
    `"room-1/squad-a"`) checks **only** `<prefix>/<path>` first; if no entity
    exists there, it falls back directly to the scene root `<path>`.
  - Lookup does **not** walk intermediate ancestor scopes (e.g. from
    `"room-1/squad-a"` it never silently checks `"room-1/<path>"`); cross-branch
    links use explicit root-anchored paths such as `"/room-1/leader"`.
- After full expansion and override merging, every non-null `entity` reference
  must exist in `ExpandedScene` (`scene.dangling_ref` otherwise) and, if
  `FieldSpec::target_kind` is set, must point to an entity of that kind
  (`scene.type_mismatch` otherwise).
- Forward references (`a -> b` where `b` sorts after `a`) and mutual/cyclic
  entity references (`a -> b` and `b -> a`) are explicitly allowed because
  spawning is two-phase.

## Validation, two-phase spawning and cleanup

Loading a scene into a `Runtime` follows a strict three-stage pipeline so
invalid data can never mutate or partially populate a world:

1. **Stage 1 — Parse, expand, and validate (pure, zero ECS mutation):**
   - Decode UTF-8 and JSON (`scene.invalid_format` on invalid UTF-8 or syntax).
   - Check `schema_version == 1` (`scene.unsupported_version`).
   - Expand all prefabs with cycle detection and override precedence.
   - Validate every entity's kind, every field's existence and type, required
     fields, finite `f32`, and every entity reference target and `target_kind`.
   - Collect and return structured `SceneError` with normalized project-relative
     `file`, entity/field path, stable `scene.*` code, and actionable `hint`.
2. **Stage 2 — Allocate `Entity` handles (deterministic order inside `initialize()`):**
   - `Runner::build` inside `RuntimeBuilder::initialize()` runs `Brick::startup`
     systems first, spawns any `Kind::at_start` entities, and then executes
     the attached two-phase scene plan before tick 0 (also reachable through
     `LinkedGame`'s passthrough before `LinkedGame::initialize()`). When the
     attached plan restores a saved world, the first two steps are both
     skipped entirely (per save rule 6); the plan still executes.
   - Phase 1 iterates expanded entities in sorted logical-ID order (`BTreeMap`
     order) and reserves one `Entity` ID per entity, building `LogicalIdMap`
     (`logical_id <-> Entity`).
   - Because iteration is strictly sorted by logical ID, the same scene always
     allocates entities in identical order across runs and platforms.
3. **Stage 3 — Construct and attach `Body<V>` (atomic commit and error preservation):**
   - `eng_scene::prepare_scene_startup(expanded, &registry)` produces a pair
     `(eng_core::StartupPlan, SceneStartupHandle)` where `SceneStartupHandle`
     owns the shared outcome slot (`LogicalIdMap` + `Option<SceneError>`). The
     caller attaches `StartupPlan` to either
     `RuntimeBuilder::with_startup_plan(plan)` or
     `LinkedGame::with_startup_plan(plan)` (thin passthrough in `eng-brick`;
     neither `eng-core` nor `eng-brick` depends on `eng-scene`).
   - For each expanded entity in sorted logical-ID order, `StartupPlan`
     resolves every `entity` field through `LogicalIdMap` to its concrete
     `Entity` handle, calls `KindSchema::construct`, attaches `Body<V>` to the
     pre-allocated `Entity`, and registers it in its `Kind<V>`'s `living` list.
     The game must call that kind by the scene's name, or startup fails with
     `startup.kind_mismatch` ([D079](../wiki/decisions.md#d079)).
   - **Cleanup and `SceneError` preservation on failure:** if any constructor
     returns `Err(SceneError)`, the startup callback stores the full
     `SceneError` (preserving its exact `scene.*` code, normalized `file`,
     entity/field path, and `hint`) in `SceneStartupHandle` and returns a
     startup failure to `eng-core`. `RuntimeBuilder::initialize()` (and
     `LinkedGame::initialize()`) aborts immediately, drops the unstarted
     `World`, and returns `Err(RuntimeError)`. Calling
     `handle.finish(builder_or_linked.initialize())` extracts the preserved
     `StartupLoadError::Scene(SceneError)` on constructor failure and passes
     any unrelated `StartupLoadError::Runtime(RuntimeError)` through unchanged.
     No partial `Runtime` or half-populated world can ever be observed by host
     code or bricks.

## Deterministic saving and round-trip

Saving serializes a live `Runtime`'s living entities back to a canonical
`.scene.json` without ever writing ephemeral runtime `Entity::to_bits()`
integers to disk.

### Save rules

1. Snapshot living entities through `Runtime::inspect()` (already sorted
   deterministically by kind and creation order; excludes entities marked
   `leaving`).
2. Assign each living `Entity` a stable logical ID:
   - If the caller supplies the `LogicalIdMap` returned by loading the scene,
     every surviving entity keeps its original logical ID (e.g. `"player"`,
     `"wave-a/scout"`).
   - Any living entity not in `LogicalIdMap` (for example, spawned dynamically
     by `Kind::create_on` during simulation) receives the next deterministic ID
     `<kind>-<0001>`, `<kind>-<0002>`, ... in creation order, skipping any ID
     already taken.
3. Rewrite every `InspectValue::Entity(target)` using the living logical-ID
   map and validate `target_kind`:
   - If `target` is no longer living (e.g. despawned in an earlier tick while
     another entity still holds its stale `Entity` handle), fail closed with
     `scene.dangling_ref` naming the referencing entity and field rather than
     writing a broken or numeric ID.
   - If `FieldSpec::target_kind` is set and the living target entity's `kind`
     does not match `target_kind`, fail closed with `scene.type_mismatch` so a
     corrupt world can never save a scene file that would fail on reload.
4. Validate inspector parity and normalize values:
   - Validate every living entity's `kind` and inspected `values` map against
     `TypeRegistry` before writing: an unregistered kind fails with
     `scene.unknown_kind`, any declared field missing from `snapshot.values`
     (which also catches a non-empty kind that forgot `inspect_with`) fails
     with `scene.missing_field`, an undeclared extra key fails with
     `scene.unknown_field`, and a mismatched `InspectValue` variant fails with
     `scene.type_mismatch`. Because `Runtime::inspect()` returns an empty map
     for both a zero-field kind and a kind without `inspect_with`, a zero-field
     kind legitimately saves an empty `values: {}` map.
   - Map `InspectValue::Null` to JSON `null` (preserving explicit `None` even
     when a field has a non-null schema default). In `eng-control`'s
     `encode_inspect_value` (`tools/eng-control/src/codec.rs`), map
     `InspectValue::Null => Value::Null` and reject non-finite
     `InspectValue::F32` with
     `EngineError::new(ErrorClass::Runtime, "inspect.non_finite_float", ...)`
     (JSON-RPC `-32003`, MCP `isError: true` + `structuredContent`, CLI exit
     `1`, naming the entity ID and field key) so `NaN`/`±Infinity` never
     silently collide with JSON `null` on the live `inspect` wire.
   - Normalize `-0.0_f32` to `0.0_f32` and reject non-finite `f32` with
     `scene.type_mismatch`.
   - Sort `entities` lexicographically by logical `id`, and emit `values` keys
     in `BTreeMap` order.
   - Emit pretty-printed UTF-8 JSON with 2-space indentation and a single
     trailing `\n` (LF on all OSes).
5. When saving to disk (`save_scene_file`), write atomically via a unique
   sibling temp file (`OpenOptions::create_new(true)` using `std::process::id()`
   plus a local sequential attempt counter — **never** `SystemTime`/`Instant`
   or mutable statics, since `eng-scene` is not exempted from
   `MARROW_SIMULATION_WALL_CLOCK` or `MARROW_HIDDEN_MEMORY` in
   `lints/src/lib.rs`) followed by rename, never truncating an existing scene
   file in place on failure.
6. Every saved file carries `"restores_world": true`. Because save rule 2
   snapshots **all** living entities — `at_start` ones and everything brick
   startup systems generated through their events — reloading a saved world
   must not re-run the world's generators: the kernel skips both
   `Brick::startup` systems and `Kind::at_start` when the loaded file is
   marked ([D062](../wiki/decisions.md#d062)). Loading an authored (unmarked)
   scene keeps both unchanged. This resolves the contradiction between save
   rule 2 and the round-trip contract below.
7. **Saving before the first tick fails closed.** A brick startup system's
   only effect is the events it sends, and events land on tick 1, so a world
   saved before tick 1 does not yet contain the entities those events will
   create. Such a file could never restore faithfully once save rule 6 skips
   startup systems, so saving a pre-tick world is invalid: when a `save`
   command exists it must refuse it, and tests pin the lawful order —
   load, tick, then save.

### Round-trip contract

Saving a loaded scene writes flattened canonical `entities` (`prefabs: []`)
with all overrides materialized. Reloading that saved scene into a fresh
`Runtime` (with brick startup systems and `at_start` skipped, per save rule
6) and inspecting both worlds must match on:

- the exact set of logical entity IDs and their `kind`s,
- every scalar field value (`bool`, `i64`, `u64`, `f32`, `string`, `null`), and
- every `entity` link's resolved target logical ID (graph isomorphism,
  independent of raw `Entity::to_bits()` values).

## Control API and CLI integration

Step 05 integrates with existing `eng-control` commands without inventing a
separate CLI validator or parallel schema path ([LLD 00](00-architecture.md),
[LLD 03](03-control-api.md)):

- **Optional `start_scene` in `game.toml`:** `GameData`
  (`kernel/eng-brick/src/manifest.rs`, `#[serde(deny_unknown_fields)]`) adds
  optional `start_scene = "scenes/<name>.scene.json"` (normalized
  project-relative path). Omitting `start_scene` remains valid so all existing
  projects continue to pass `eng check` unchanged.
- **`eng check` (structural vs. typed passes):** After validating `game.toml`
  and brick manifests, `eng check` discovers `start_scene` (if set) plus all
  `*.scene.json` under `scenes/` and `*.prefab.json` under `prefabs/` (sorted
  lexicographically by normalized relative path) and validates them through
  `eng-scene`:
  - **Offline structural pass (stock `eng check` CLI / `eng-control` without a
    `TypeRegistry`):** because stock `eng` does not load game Rust code and
    cannot distinguish `entity` strings from `string` fields without a
    `TypeRegistry`, this pass checks UTF-8, JSON syntax, `schema_version`,
    `deny_unknown_fields`, prefab existence and path/symlink containment,
    prefab cycle detection with full chain, logical ID grammar, duplicate
    expanded IDs, and override target IDs. It does **not** claim to validate
    kind/field types or dangling `entity` references.
  - **Typed pass (`eng_scene::validate_project(&root, &registry)` /
    `eng_control::check_project_with_registry(&root, &registry)`):** game and
    fixture runners supply their `TypeRegistry` to run all structural checks
    **plus** kind existence, unknown fields, exact field types, finite `f32`,
    required fields, dangling `entity` references, and `target_kind`
    constraints through the exact same entry point.
  - **Standalone `.prefab.json` typed validation:** when
    `validate_project` / `check_project_with_registry` scans a standalone
    `.prefab.json` outside an enclosing scene:
    - Kind existence, unknown fields, exact field types, and finite `f32` are
      enforced on all declared values and nested overrides.
    - Effective required-field completeness (`scene.missing_field`) is
      **skipped** on standalone prefabs (matching the partial prefab JSON
      Schema) and enforced only after override merging when a scene
      instantiates that prefab.
    - **All** root-anchored references (`/...`, such as `"/player"`) are
      unconditionally deferred until scene instantiation — they must **never**
      bind against a same-named local child inside the prefab.
    - `"self"` and **unqualified** references that match an entity in the
      prefab's own expansion are validated for `target_kind`
      (`scene.type_mismatch` on mismatch), while unresolved unqualified
      fallback refs are deferred and strictly verified (catching dangling
      typos with `scene.dangling_ref`) whenever a scene instantiates that
      prefab.
  - Any failure exits with code `1` (or JSON-RPC `-32002`) carrying the
    structured `scene.*` error code, normalized `file`, entity/field location,
    and `hint`.
- **`eng schema`:** `eng_control::project_schema_with_registry(&root, Option<&TypeRegistry>)`
  includes the generated scene and prefab Draft 2020-12 JSON Schema definitions
  when a `TypeRegistry` is supplied (omitted when none is registered, keeping
  stock offline `eng schema` backward compatible).
- **No new live mutation commands in step 05:** `eng serve` keeps its existing
  read/control command set until step 10 introduces scene/asset hot reload.

## Failure cases and verification

### Diagnostic codes

Every failure returns a structured JSON-line `EngineError` with a stable code,
human-readable `message` naming the entity ID and field path, normalized
project-relative `file` (forward slashes), and actionable `hint`. For a name that
is not UTF-8, which JSON cannot hold, `file` is the folder that it is in:

| Code | JSON-RPC | CLI exit | Trigger |
| --- | --- | --- | --- |
| `scene.invalid_format` | `-32002` | `1` | Invalid UTF-8, malformed JSON, unknown envelope field, invalid logical ID grammar, absolute/drive/`..` path component, symlink escaping the project root, or a scene or prefab file name that is not UTF-8 or holds a backslash (outside Windows, where it separates folders). |
| `scene.unsupported_version` | `-32002` | `1` | `schema_version` missing or not equal to `1`. |
| `scene.prefab_not_found` | `-32002` | `1` | Referenced prefab file does not exist. |
| `scene.prefab_cycle` | `-32002` | `1` | Recursive prefab instantiation (keyed by canonical file identity); `message` includes the full cycle chain (`a -> b -> a`). |
| `scene.duplicate_entity` | `-32002` | `1` | Two entities or expanded prefab children share an expanded logical ID. |
| `scene.unknown_kind` | `-32002` | `1` | Entity `kind` is not registered in `TypeRegistry` (load or save). |
| `scene.unknown_field` | `-32002` | `1` | Entity `values`, prefab `overrides`, or saved `InspectValue` map includes a field not declared in `KindSchema`. |
| `scene.type_mismatch` | `-32002` | `1` | Wrong JSON type, out-of-range integer, non-finite `f32`, `null` for non-optional field, mismatched `InspectValue` variant on save, or `entity` reference violating `target_kind` (load or save). |
| `scene.missing_field` | `-32002` | `1` | Non-optional field without a schema default is omitted after override merging on load, or a declared field is missing from `Runtime::inspect()` on save. |
| `scene.dangling_ref` | `-32002` | `1` | `entity` field points to a non-existent logical ID on load, or a despawned `Entity` on save. |
| `scene.invalid_override` | `-32002` | `1` | Prefab `overrides` targets a child ID that does not exist in that prefab instance. |
| `inspect.non_finite_float` | `-32003` | `1` | Live `inspect` encounters a non-finite `InspectValue::F32` (`NaN` / `±Infinity`), preventing silent wire collision with `InspectValue::Null`. |

The startup hook reports its own codes, as runtime failures. Only host code
that builds a `StartupPlan` can cause them; `SceneStartupHandle::finish` turns
`startup.scene_load` back into the `scene.*` error behind it.

| Code | When |
| --- | --- |
| `runtime.duplicate_startup_plan` | The host gave the builder two startup plans. |
| `startup.allocation_order` | Logical IDs were not allocated in sorted order, each once. |
| `startup.allocation_missing` | A scene entity reached phase 2 without being allocated. |
| `startup.unprepared_entity` | An entity was spawned twice, or was not allocated by this plan. |
| `startup.unconstructed_entity` | An allocated entity was never constructed. |
| `startup.unknown_kind` | No registered kind has that value type. |
| `startup.kind_mismatch` | A constructor returned another kind's values, or the game registered the kind under another name than the scene uses. |
| `startup.outcome_poisoned` | The plan panicked while it held its result. |
| `startup.scene_load` | An entity failed to construct. |

### Verification and runnable exit checks

Per Ben's standing rule, **every behavior, edge case, and failure diagnostic
above must have a real committed regression test or architectural guardrail in
the repository** (`checks/mutants.sh` is supplemental only and never replaces
committed tests).

Step 05 is complete when `bash checks/verify.sh` passes locally and in CI,
`git diff main -- docs/wiki/kernel.md` is empty, and the following committed
proofs pass:

1. **Prefab overrides and lossless round-trip proof:** Load a scene containing
   two instances of a multi-entity prefab (including a nested prefab) with
   different overrides, an explicit `null` clearing an optional field with a
   default, and forward/mutual entity references. Save the live world into a
   flattened `.scene.json` containing slash-separated prefab-origin IDs (e.g.
   `"wave-a/scout"`, verifying no ephemeral `Entity::to_bits()` IDs appear on
   disk), reload that exact saved document into a fresh `Runtime`, and assert
   identical logical entities, scalar values, and resolved link targets across
   both worlds.
2. **Adversarial failure and `eng check` diagnostic proof:** Run both
   `eng-scene` unit tests and `eng check` (structural CLI pass + typed
   `check_project_with_registry` pass) against broken scene fixtures for:
   dangling reference (including an instantiated prefab with a typo'd
   unqualified fallback ref like `"laeder"`), 3-hop prefab cycle
   (`a -> b -> c -> a` full chain in message, including an in-root symlink
   alias cycle), standalone prefab with a local `player` child of a different
   kind plus a root-anchored `"/player"` ref accepted (proving `/...` never
   binds locally) while a resolved unqualified internal ref violating
   `target_kind` fails, partial base prefab omitting a required field accepted
   standalone and when completed by a scene override while an uncompleted
   scene instance fails with `scene.missing_field`, unknown field, type
   mismatch (including float-for-`i64`, non-finite `f32`, and `target_kind`
   mismatch on load and save), missing required field (load and save),
   duplicate expanded ID, invalid override target, invalid UTF-8, and `..` /
   symlink path escape — asserting exact `scene.*` code, normalized `file`,
   entity/field path, and `hint`, and explicitly verifying that registry-only
   failures (unknown kind/field, type mismatch, missing required field,
   dangling `entity` ref) are accepted by the offline structural-only CLI
   `eng check` pass and rejected by `check_project_with_registry`. Plus a
   dedicated live `inspect` transport test (`codec.rs` + `session.rs` +
   `jsonrpc.rs` + `mcp.rs`) asserting `InspectValue::Null` encodes as JSON
   `null` while non-finite `InspectValue::F32` returns JSON-RPC `-32003` with
   `data.code == "inspect.non_finite_float"` and MCP `isError: true` with
   `structuredContent.code == "inspect.non_finite_float"`.
3. **Atomic spawn cleanup, `SceneError` preservation, and `LinkedGame` proof:**
   Trigger a constructor `SceneError` after allocating entities via
   `prepare_scene_startup` + `SceneStartupHandle::finish` on both
   `RuntimeBuilder::initialize()` and `LinkedGame::initialize()`, asserting
   `StartupLoadError::Scene(SceneError)` preserves the exact `scene.*`
   code/path with zero leaked/partial world state while unrelated kernel
   failures pass through as `StartupLoadError::Runtime(RuntimeError)` and valid
   startup preserves `Brick::startup` -> `at_start` -> scene order.
4. **Schema parity and cross-OS determinism proof:** Verify
   `TypeRegistry::to_json_schema()` matches
   `eng_control::project_schema_with_registry(&root, Some(&registry))`
   (including self-/mutually-referencing kinds via `TypeRegistry::validate()`,
   top-level `oneOf` kind dispatch, direct scene entity required-field /
   `"values"` enforcement, partial `<kind>_override` acceptance for base
   prefabs whose required fields are completed by overrides, and the
   entity-reference regex matching `"self"` and `"/root"`), generates
   byte-identical output across repeated calls and directories, and saving a
   scene twice produces byte-identical UTF-8 LF JSON (including `-0.0` -> `0.0`
   normalization and fail-closed save-time inspector/`target_kind` parity).
5. **Architecture and manifest guardrail proof:** Update
   `checks/architecture.py` and `checks/test_architecture.py` for
   `ALLOWED_LOCAL["eng-scene"] = {"eng-core"}`, `eng-control` + `eng-scene`,
   `eng-cli` transitive allowlist + `FORBIDDEN_DIRECT["eng-cli"]` denylist, and
   `GameManifest` `start_scene` parsing tests in `eng-brick`, proving both
   allowed and forbidden edges are enforced in CI.
