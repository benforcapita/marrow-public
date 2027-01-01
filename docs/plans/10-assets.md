# Assets and Hot Reload Implementation Plan

> **For agentic workers:** Implement this plan task by task in the main session, following [How we build](../../AGENTS.md#how-we-build): aba-b phase 3 (Build), test first, with a fresh agent trying to break the work (phase 4) at the end of each PR. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A game takes its content from files, an agent changes a file and sees it without restarting, and a pack or a replay gives the same result.

**Architecture:** `eng-assets` turns a `Source` (folder or pack) into a consistent, checked revision. `eng-control` checks the scenes against it, publishes it behind the read-only `Content` handle that a brick already holds when a tick opens, and owns reload, replay and the commands. The program that linked the game gives `eng-control` a `GameHost`, which builds a world from a revision. The kernel does not change.

**Tech Stack:** Rust 2024, `serde` and `serde_json`. New external dependencies: `png` and `gltf`, pinned, default features off.

**Spec:** [LLD 10](../lld/10-assets.md) and [LLD 10a](../lld/10a-asset-compilation.md). Both are approved by Ben ([D099](../wiki/decisions.md#d099)).

## Global Constraints

- **Before Task 1:** Ben approves the design and this plan, Ben's answers to Q1 to Q9 are logged as decisions, and `checks/vision review` passes for 07, 08 and 10. A new decision reopens every design.
- **Tests first.** In each task, add the new signatures returning an empty or wrong value, write the test, and see it fail at the assertion named. Then write the code. Commit both together, because `verify.sh` must pass on every commit.
- **Gates.** `bash checks/verify.sh` before each commit. `bash checks/mutants.sh HEAD` per task and `bash checks/mutants.sh` before each PR: the repository's gate applies.
- No comments in code, except ones about things we cannot change. No `unwrap`, `expect`, `panic` or `unsafe`.
- `eng-core` and `eng-brick` do not change. If a change seems needed, stop and ask Ben.
- `eng-assets` keeps no local dependency and opens no device. A brick gets no way to publish, watch or read a file.
- Every number and format of [LLD 10](../lld/10-assets.md#loading) is taken from there. A choice that would change it stops the task.
- Each PR records build time, dependency count and binary size, says how it was tested and what the tests did not try, and stops for Ben ([D085](../wiki/decisions.md#d085)). Visual changes attach PNGs.
- Code is plain Rust under this repository's rules; nothing waits for Narrow ([D088](../wiki/decisions.md#d088)).
- A changed LLD 07 or 08 makes its review stale: run `checks/vision review` for it again, and commit the result with the change.

## Routes

A task is built in the main session. The route names the model for that session, or for a worker that Ben asks for.

| Route | Model and effort | For |
| --- | --- | --- |
| A | `gpt-6.3-astra` on `codex`, high | Decoding untrusted bytes, reload and replay order |
| A+ | `gpt-6.3-astra` on `codex`, xhigh | Path containment and the pack reader |
| B | `claude-sonnet-5-6` on `claude`, high | Integration and public API changes |
| C | `claude-sonnet-5-6` on `claude`, medium | Fixtures and documents |

Only Tasks 6 and 7 may run side by side, and Tasks 9 and 10. Their files do not overlap.

## Review Focus

1. **A file saved in parts** is published half written. Pinned in Tasks 5 and 15.
2. **A revision mixes old and new files**, because one changed after it was read. Pinned in Task 5.
3. **A reload between two drawings of one tick** changes the second. Pinned in Task 11.
4. **A reverted edit** is still published. Pinned in Task 11.
5. **A new revision lacks an item** that a running entity still names, and the game fails in `draw`. Pinned in Tasks 9 and 11.
6. **An old texture** stays on the graphics device after its image changed. Pinned in Tasks 10 and 12.
7. **A replay reads a project file** and passes on the machine that recorded it. Pinned in Task 14.

---

## PR 1: images and sounds from files

**Scope:** the manifest, paths, PNG and WAV. No game uses them yet.

**How it will be tested:** unit tests over files written in a temporary folder, compared with content built in code; one case per refusal.

**A failure these tests will not try:** fuzzed files. Only the named damaged files are tried, so a panic inside `png` on other bytes would pass.

### Task 1: paths, sources and the manifest

- **Goal:** `ProjectPath`, `Source`, `Folder` and a strict `assets.json` reader. `AssetError` gains `file` and `line`. SHA-256 moves to `eng-assets`, and `eng-control` exports it again.
- Create: `engine/eng-assets/src/path.rs`, `engine/eng-assets/src/source.rs`, `engine/eng-assets/src/manifest.rs`, `engine/eng-assets/src/sha256.rs`, `engine/eng-assets/tests/all.rs`, `engine/eng-assets/tests/manifest.rs`
- Modify: `engine/eng-assets/Cargo.toml`, `engine/eng-assets/src/lib.rs`, `tools/eng-control/Cargo.toml`, `tools/eng-control/src/lib.rs`, `Cargo.lock`, `checks/architecture.py`, `checks/test_architecture.py`
- Remove: `tools/eng-control/src/sha256.rs`
- **Depends on:** nothing. **Risk:** high (path containment). **Route:** A+.
- `tools/eng-control/src/lib.rs` says `pub use eng_assets::sha256;`, so `tools/eng-control/tests/graph_model.rs`, the graph parity tests, `graph.rs` and `recording.rs` do not change.
- `engine/eng-assets/tests/all.rs` names `library` and `manifest`, and the crate sets `autotests = false`.
- [ ] **Failing test:** `tests/manifest.rs::a_path_that_leaves_the_project_is_refused` asserts `ProjectPath::parse(p).map_err(|e| e.code) == Err("asset.invalid_path")` for `../x.png`, `/x.png`, `a\b.png`, `c:x.png`, `a/./b.png` and `a%2fb.png`. With a `parse` that accepts everything it fails on `../x.png` with `left: Ok(..)`.
- [ ] Also `a_link_that_leaves_the_project_is_refused`, `a_path_in_another_case_is_missing` (`asset.missing_file`), `a_repeated_key_is_refused` and `an_unknown_field_is_refused` (`asset.invalid_manifest`), `an_id_with_a_hash_is_refused`, `a_manifest_error_names_its_file_and_line`, and the accepted neighbour `a_plain_manifest_is_read`. `serde_json` keeps the last of two equal keys, so the maps need their own visitor.
- [ ] `checks/architecture.py` allows `eng-assets` under `eng-control` and `eng-cli` and forbids it as a direct edge of `eng-cli`; `test_architecture` shows both.
- [ ] **Passes when:** `cargo test -p eng-assets -p eng-control`, the graph parity tests and `python3 checks/architecture.py` pass.

### Task 2: PNG

- **Goal:** a PNG becomes an `Image`, within the limits.
- Create: `engine/eng-assets/src/image.rs`, `engine/eng-assets/tests/image.rs`
- Modify: `Cargo.toml` (pin `png`), `Cargo.lock`, `engine/eng-assets/Cargo.toml`, `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** Task 1. **Risk:** high (untrusted bytes). **Route:** A.
- [ ] **Failing test:** `tests/image.rs::a_palette_png_becomes_rgba` encodes a 2x1 palette image with one transparent color and asserts `image.rgba == [255, 0, 0, 255, 0, 0, 0, 0]`. With a decoder that returns no pixels it fails with `left: []`.
- [ ] Also `a_png_that_claims_100000_pixels_is_refused_before_decoding` (`asset.invalid_data`), `a_16_bit_png_is_refused` (`asset.unsupported_format`), `a_truncated_png_is_refused`, and gray and RGB cases.
- [ ] **Passes when:** `cargo test -p eng-assets` passes, and `cargo tree -p eng-assets -e normal` is recorded for the PR.

### Task 3: WAV clips

- **Goal:** `Clip { rate, channels, samples }`, `Library::clip` and a WAV reader on `std`.
- Create: `engine/eng-assets/src/audio.rs`, `engine/eng-assets/tests/audio.rs`
- Modify: `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** Task 2. **Risk:** high (untrusted bytes). **Route:** A.
- [ ] **Failing test:** `tests/audio.rs::a_stereo_wav_becomes_its_samples` asserts `clip.rate == 48000` and `clip.samples == [1, -1, 2, -2]`. With a reader that returns no samples it fails with `left: []`.
- [ ] Also `an_8_bit_wav_is_refused` (`asset.unsupported_format`), `a_data_chunk_longer_than_the_file_is_refused` and `a_clip_named_twice_is_refused` (`asset.duplicate_id`).
- [ ] **Passes when:** `cargo test -p eng-assets` passes. Open PR 1. **Stop for Ben.**

---

## PR 2: meshes, the snapshot and dependencies

**Scope:** glTF, the snapshot, the loader and the dependency lists.

**How it will be tested:** small `.gltf` and `.glb` fixtures built in the test, against expected vertices; broken references against their chain; files that a test source changes while they are read.

**A failure these tests will not try:** a file exported by a real modelling tool. It may use a feature that the fixtures do not, and be refused.

### Task 4: glTF

- **Goal:** one `Mesh` and at most one image from `.gltf` or `.glb`.
- Create: `engine/eng-assets/src/model.rs`, `engine/eng-assets/tests/model.rs`
- Modify: `Cargo.toml` (pin `gltf`), `Cargo.lock`, `engine/eng-assets/Cargo.toml`, `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** PR 1. **Risk:** high (untrusted offsets). **Route:** A.
- [ ] **First:** add the pin and read `cargo tree -p eng-assets -e normal`. If `gltf` brings an image or base64 crate, stop and ask Ben.
- [ ] **Failing test:** `tests/model.rs::a_moved_node_moves_its_vertices` asserts `mesh.vertices[0].position == [2.0, 0.0, 0.0]` for a triangle at the origin under a node moved by 2. With a reader that ignores nodes it fails with `left: [0.0, 0.0, 0.0]`.
- [ ] Also `a_gltf_and_a_glb_give_the_mesh_of_code`, `a_scaled_node_keeps_normals_of_length_1`, and one `asset.unsupported_format` case each for a skin, a morph target, a sparse accessor, a `data:` URI and two images.
- [ ] Hostile input, each `asset.invalid_data`: `an_accessor_past_its_buffer_is_refused`, `a_truncated_buffer_is_refused`, `a_count_that_overflows_is_refused`, `a_node_cycle_is_refused` and `a_mesh_used_too_often_is_refused` (one mesh under enough nodes to pass 1,000,000 triangles; the loader must stop before it allocates them).
- [ ] **Passes when:** `cargo test -p eng-assets` passes.

### Task 5: a revision and its dependencies

- **Goal:** `Snapshot`, `load` and `seal` as in [LLD 10](../lld/10-assets.md#loading): one copy of each file, one error with its chain, and every path that was asked for.
- Create: `engine/eng-assets/src/load.rs`, `engine/eng-assets/tests/load.rs`
- Modify: `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** Task 4. **Risk:** high. **Route:** A.
- [ ] **Failing test:** `tests/load.rs::a_missing_texture_names_its_chain` asserts code `asset.missing_file` and that the message contains `assets.json -> models/crate.gltf -> models/crate.png`. With an error that names only the last file it fails on the second assertion.
- [ ] Also `a_folder_gives_what_code_builds` (images, sprites, maps, fonts, a mesh and a clip), `the_uses_of_an_item_are_listed`, `paths_that_differ_in_case_are_refused` (`asset.duplicate_path`), `files_over_1_gib_together_are_refused` (`asset.invalid_data`, tested on the sum, not with such files) and `a_file_that_changes_while_read_is_refused` (`asset.unstable`).
- [ ] With a test `Source`: `reading_b_changes_a_and_the_revision_is_refused` asserts `asset.unstable` from `seal` when reading the second file rewrites the first, which was already read. A check around each read alone passes it wrongly. Also `a_missing_file_that_appears_is_unstable` and `a_scene_added_while_loading_is_unstable`.
- [ ] **Passes when:** `cargo test -p eng-assets` passes. Open PR 2. **Stop for Ben.**

---

## PR 3: packs and commands

**Scope:** the pack, asset fields in scenes, `check`, `asset list` and `asset pack`.

**How it will be tested:** byte comparison of packs from two folders; CLI, JSON-RPC and MCP runs on one fixture project.

**A failure these tests will not try:** a case-insensitive filesystem. CI and the comparison run on Linux only.

### Task 6: the pack

- **Goal:** `Revision::pack()` and `Pack`, as [LLD 10a](../lld/10a-asset-compilation.md#pack-layout) lays out.
- Create: `engine/eng-assets/src/pack.rs`, `engine/eng-assets/tests/pack.rs`
- Modify: `engine/eng-assets/src/lib.rs`, `engine/eng-assets/src/load.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** PR 2. **Risk:** high (untrusted index). **Route:** A+.
- [ ] **Failing test:** `tests/pack.rs::a_pack_gives_what_the_folder_gave` asserts equal digests and equal items for the revision of a folder and of `Pack::open(bytes)`. With a `pack()` that returns no bytes it fails at `Pack::open` with `asset.invalid_pack`.
- [ ] Also `two_folders_give_the_same_bytes` with different file times, and `asset.invalid_pack` for `a_pack_with_another_version_is_refused`, unsorted paths, a gap, `a_pack_with_a_wrong_length_is_refused`, a wrong `sha256`, `an_index_longer_than_the_file_is_refused`, `offsets_that_overflow_are_refused` and `a_file_that_nothing_read_is_refused`.
- [ ] **Passes when:** `cargo test -p eng-assets` passes.

### Task 7: scenes name assets

- **Goal:** the `asset` field of `FieldSpec`, checked by typed validation against a lookup of kind and ID; scenes read through a `SceneFiles` trait, the disk one unchanged.
- Create: `engine/eng-scene/tests/asset_refs.rs`
- Modify: `engine/eng-scene/src/lib.rs`, `engine/eng-scene/src/registry.rs`, `engine/eng-scene/src/schema.rs`, `engine/eng-scene/src/expand.rs`, `engine/eng-scene/src/format.rs`, `engine/eng-scene/tests/registry_schema.rs`, `engine/eng-scene/tests/expand_validate.rs`, `engine/eng-scene/tests/spawn_save.rs`, `testing-suite/scenarios/tests/scenes.rs`, `tools/eng-control/tests/scene_integration.rs`
- **Depends on:** PR 2. **Risk:** high (containment and cycle checks move). **Route:** A.
- The five existing test files build `FieldSpec` as a struct literal. Each literal gains `asset: None`; no assertion changes.
- `SceneError` gains nothing: it names the file and the field, as today.
- [ ] **Failing test:** `tests/asset_refs.rs::a_scene_naming_a_missing_sprite_is_refused` asserts `(error.code, error.file) == ("asset.missing_reference", Some("scenes/arena.scene.json".into()))`. With a check that accepts any name it fails with `left: Ok(..)`.
- [ ] Also `a_scene_naming_a_sprite_is_accepted`, `asset_on_a_number_field_is_refused` (`scene.invalid_format`), `scenes_are_read_from_the_given_files` with no folder on disk, and the schema shows `x-marrow-asset`.
- [ ] **Passes when:** `cargo test -p eng-scene -p eng-control -p testing-suite` passes with no existing assertion changed.

### Task 8: `check`, `asset list` and `asset pack`

- **Goal:** the three commands in the CLI, JSON-RPC and MCP, with the parameters, states and error classes of [LLD 10](../lld/10-assets.md#commands). `eng-control` reads `game.toml` from the snapshot.
- Create: `tools/eng-control/src/assets.rs`, `tools/eng-control/tests/assets.rs`
- Modify: `tools/eng-control/src/lib.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/project.rs`, `tools/eng-control/tests/all.rs`, `tools/eng-cli/src/lib.rs`, `tools/eng-cli/tests/cli.rs`, `docs/lld/03-control-api.md`
- **Depends on:** Tasks 6 and 7. **Risk:** low. **Route:** B.
- [ ] **Failing test:** `tests/assets.rs::listing_shows_who_uses_what` asserts that the item `image hero` has `used_by == ["sprite:hero/run"]`. With a command that returns no items it fails with `left: Null`.
- [ ] Also `check_reports_a_broken_image`, `a_failed_pack_keeps_the_old_file` (write through `capture::write_atomic`), `loose_and_packed_list_alike`, `a_scene_path_with_backslashes_finds_the_packed_prefab`, `a_prefab_outside_prefabs_is_packed`, `listing_a_folder_and_a_pack_at_once_is_refused` (`asset.invalid_args`) and `the_three_ways_answer_alike` for `check`, `asset.list` and `asset.pack`.
- [ ] **Passes when:** `cargo test -p eng-control -p eng-cli` and `verify.sh` pass. Open PR 3. **Stop for Ben.**

---

## PR 4: reload

**Scope:** publishing at a tick, `reload`, `--restart`, the game `gallery`, `serve`.

**How it will be tested:** pictures and entity values before and after an edit on the software adapter; the same through the CLI, JSON-RPC and MCP.

**A failure these tests will not try:** a very large reload, or one that no longer fits the graphics device. Decoding runs between ticks, so a window may stall, and no test measures it.

### Task 9: `Content` and `Publisher`

- **Goal:** `share(items)` gives a `Copy` handle and one `Publisher`; `Library::finish` returns `Items`; every caller moves in the same commit.
- Create: `engine/eng-assets/tests/publish.rs`
- Modify: `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`, `engine/eng-assets/tests/library.rs`, `bricks/render-retro/src/lib.rs`, `bricks/render-retro/src/requests.rs`, `bricks/render-retro/src/present.rs`, `bricks/render-retro/src/flat.rs`, `bricks/render-retro/src/deep.rs`, `bricks/render-retro/src/solids.rs`, `bricks/render-retro/src/quads.rs`, `bricks/render-retro/src/text.rs`, `bricks/render-retro/tests/stage/mod.rs`, `bricks/render-retro/tests/flat.rs`, `bricks/render-retro/tests/deep.rs`, `bricks/render-retro/tests/enlarge.rs`, `bricks/render-retro/tests/maps_and_text.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/deep.rs`, `docs/lld/07-render-retro.md`, `docs/reviews/07-render-retro.json`
- **Depends on:** PR 3. **Risk:** high (public API, shared state). **Route:** B.
- [ ] **Failing test:** `tests/publish.rs::a_revision_that_loses_an_item_is_not_published` asserts `publisher.publish(without_hero).map_err(|e| e.id) == Err("hero".into())` and that `content.read()` still has it. With a `publish` that accepts everything it fails with `left: Ok(())`.
- [ ] Also `a_sprite_with_fewer_frames_is_not_published`, `added_items_are_published`, and a reader that holds the old `Arc` keeps the old items.
- [ ] **Passes when:** `cargo test -p eng-assets -p render-retro` and the testing suite pass with every pixel assertion unchanged, and `checks/vision review 07` passes.

### Task 10: forget uploads

- **Goal:** `GpuAccess::forget_uploads` clears textures and buffers, not pipelines. The note on `Frame::texture` that keys name fixed content is corrected.
- Create: nothing.
- Modify: `engine/eng-gpu/src/access.rs`, `engine/eng-gpu/tests/access.rs`
- **Depends on:** PR 3. **Risk:** low. **Route:** B.
- [ ] **Failing test:** `tests/access.rs::forgotten_textures_are_made_again` counts the calls of the closure that fills one keyed texture: 2 after draw, forget, draw. With an empty `forget_uploads` it fails with `left: 1, right: 2`.
- [ ] **Passes when:** `cargo test -p eng-gpu` passes.

### Task 11: reload in a session

- **Goal:** `GameHost`, `Recorded::hosted`, `reload`, `reload --restart`, the `assets` part of `status`, publishing when a tick opens, and the rule that a brick reading content sends nothing.
- Create: `tools/eng-control/src/reload.rs`, `tools/eng-control/tests/reload.rs`
- Modify: `tools/eng-control/src/lib.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/src/recording.rs`, `tools/eng-control/src/dispatch.rs`, `tools/eng-control/src/schema.rs`, `tools/eng-control/src/project.rs`, `tools/eng-control/tests/all.rs`, `tools/eng-cli/src/lib.rs`, `tools/eng-cli/tests/cli.rs`, `docs/lld/03-control-api.md`, `checks/consistency.py`, `checks/test_consistency.py`
- **Depends on:** Tasks 9 and 10. **Risk:** high (order of ticks). **Route:** A.
- The tests give their own `GameHost` with a test brick, so no graphics device is needed.
- [ ] **Failing test:** `tests/reload.rs::a_reload_shows_from_the_next_tick` asserts that after `reload` the content read at the current tick is the old one, and after one step the new one. With a reload that publishes at once it fails on the first assertion.
- [ ] Also `a_broken_file_keeps_the_old_revision`, `a_second_reload_replaces_a_staged_one`, `a_reverted_edit_is_not_published` (edit, reload, revert, reload answers `unchanged`, step, the digest is the first one), `a_rejected_reload_keeps_the_staged_one`, `a_removed_item_or_lost_frame_needs_a_restart` (the session answers `restart_needed` and stages nothing), `a_changed_prefab_needs_a_restart`, `a_restart_starts_paused_at_tick_0` (with the new values), `a_restart_that_fails_keeps_the_old_world`, `publishing_and_restarting_forget_uploads`, `a_changed_brick_choice_needs_a_rebuild` (`reload.rebuild_needed`), and `stock_eng_has_no_game_to_reload` (`reload.no_game`).
- [ ] `test_consistency.py`: a brick manifest with `sends` and a dependency on `eng-assets` is rejected; the same without `sends` passes.
- [ ] **Passes when:** `cargo test -p eng-control -p eng-cli` and `verify.sh` pass.

### Task 12: the game `gallery`

- **Goal:** a game from files for `capture` and `serve`, over JSON-RPC and MCP.
- Create: `testing-suite/projects/gallery/game.toml`, `testing-suite/projects/gallery/assets.json`, `testing-suite/projects/gallery/art/hero.png`, `testing-suite/projects/gallery/art/tiles.png`, `testing-suite/projects/gallery/art/small.png`, `testing-suite/projects/gallery/models/crate.glb`, `testing-suite/projects/gallery/sounds/jump.wav`, `testing-suite/projects/gallery/scenes/gallery.scene.json`, `testing-suite/projects/gallery/bricks/render-retro/brick.toml`, `testing-suite/scenarios/src/gallery.rs`, `testing-suite/scenarios/tests/gallery.rs`
- Modify: `testing-suite/scenarios/Cargo.toml`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/commands.rs`, `testing-suite/scenarios/src/main.rs`, `testing-suite/scenarios/src/lib.rs`
- **Depends on:** Task 11. **Risk:** low. **Route:** C.
- `eng-scene` moves from a dev-dependency to a dependency of the suite, because `gallery.rs` spawns the scene.
- `eng check` resolves bricks from the project's `bricks/` folder, so the project holds a copy of the manifest of `render-retro`. A test keeps the two equal.
- [ ] **Failing test:** `tests/gallery.rs::a_replaced_image_changes_the_picture` copies the project, captures, writes a red image over a blue one, reloads, asserts that drawing the same tick is still blue, steps and asserts that the pixel is red. With a host whose `forget_uploads` does nothing it fails with the blue pixel.
- [ ] Also `entities_are_the_same_with_and_without_a_reload`, `a_broken_image_leaves_the_picture`, `a_pack_and_a_folder_give_the_same_picture` with `--pack` and `--project`, `the_gallery_passes_check`, `the_gallery_manifest_is_the_bricks_own`, and `reload_answers_alike_three_ways`: the CLI and JSON-RPC against `serve --listen`, and MCP through `eng_control::mcp::serve_stdio` on the gallery session, give the same successful answer. `serve --mcp` is parsed and starts that loop.
- [ ] **Passes when:** the suite passes on the software adapter. Attach both pictures. Open PR 4. **Stop for Ben.**

---

## PR 5: replay keeps its content

**Scope:** `record` writes revision packs; `replay` uses only them.

**How it will be tested:** record across a reload, change and delete the project files, replay, compare entities, pictures and a second recording.

**A failure these tests will not try:** a replay on another operating system or graphics driver. Only one machine records and replays.

### Task 13: record

- **Goal:** the `assets` header and `<out>.assets/<digest>.pack`, packs written before the recording, and the 1 GiB limit on kept files.
- Create: nothing.
- Modify: `tools/eng-control/src/recording.rs`, `tools/eng-control/src/reload.rs`, `tools/eng-control/tests/recording.rs`, `docs/lld/08-input-replay.md`, `docs/reviews/08-input-replay.json`
- **Depends on:** PR 4. **Risk:** high. **Route:** A.
- [ ] **Failing test:** `tests/recording.rs::a_recording_names_each_revision_it_used` reloads after tick 3 and asserts the header's `from` values are `[0, 4]` and both packs exist. Before the change it fails because the header has no `assets`.
- [ ] Also `a_staged_revision_is_not_recorded`, `a_game_without_files_records_as_before` (equal bytes), `a_failed_write_keeps_the_old_recording`, and `a_history_past_1_gib_is_refused` (`reload.history_full`, on the sum, with a shared file counted once).
- [ ] **Passes when:** `cargo test -p eng-control` passes and `checks/vision review 08` passes.

### Task 14: replay

- **Goal:** `replay` builds the world from the first pinned revision and publishes the others at their ticks. `Recorded::pinned` needs no project.
- Create: nothing.
- Modify: `tools/eng-control/src/replay.rs`, `tools/eng-control/src/recording.rs`, `tools/eng-control/src/reload.rs`, `tools/eng-control/src/session.rs`, `tools/eng-control/tests/replay.rs`, `testing-suite/scenarios/src/gallery.rs`, `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/commands.rs`, `testing-suite/scenarios/tests/replay.rs`
- **Depends on:** Task 13. **Risk:** high. **Route:** A.
- [ ] **First:** let the parser accept `assets` and ignore it. Without this the test below fails earlier, with `replay.invalid_file`, and proves nothing.
- [ ] **Failing test:** `tests/replay.rs::a_replay_shows_the_recorded_content` records, edits an image, builds a new session from the edited files, replays and asserts that `status` shows the recorded digest. With the parser that ignores `assets` it fails with the digest of the edited files.
- [ ] Also in the testing suite, `a_replay_shows_the_recorded_pictures`, across a reload.
- [ ] Also `a_replay_needs_no_project_files` (delete them, then `Recorded::pinned`), `replay.missing_revision` for a missing and for an altered pack, with the game left at tick 0, `replay.invalid_file` for `assets` on a game built in code, `a_reload_during_a_pinned_replay_is_refused` (`reload.replay_pending`), `a_recording_made_mid_replay_is_cut_at_its_tick` and `recording_a_replay_gives_the_same_bytes`.
- [ ] **Passes when:** `cargo test -p eng-control -p testing-suite` passes. Open PR 5. **Stop for Ben.**

---

## PR 6: watch and close

**Scope:** polling, `play --watch`, the documents of the step.

**How it will be tested:** the watcher against scripted file changes; one manual run on macOS.

**A failure these tests will not try:** the save pattern of each real editor or image tool. Only rename, delete and partial writes are scripted.

### Task 15: the watcher

- **Goal:** `Watch::poll` reports a change once, when two polls agree.
- Create: `engine/eng-assets/src/watch.rs`, `engine/eng-assets/tests/watch.rs`
- Modify: `engine/eng-assets/src/lib.rs`, `engine/eng-assets/tests/all.rs`
- **Depends on:** PR 5. **Risk:** high. **Route:** A.
- [ ] **Failing test:** `tests/watch.rs::a_file_written_in_two_parts_is_reported_once` writes, polls, writes, polls, polls, and asserts the three answers are `[false, false, true]`. With a watch that reports any difference it fails with `[true, ..]`.
- [ ] Also `a_delete_and_rename_save_is_reported_once`, `a_missing_file_that_appears_is_reported` and `a_new_scene_file_is_reported`.
- [ ] **Passes when:** `cargo test -p eng-assets` passes.

### Task 16: `play --watch`

- **Goal:** the window reloads, restarts when needed, and prints a rejected revision.
- Create: `testing-suite/scenarios/tests/watch.rs`
- Modify: `testing-suite/scenarios/src/retro.rs`, `testing-suite/scenarios/src/commands.rs`, `testing-suite/scenarios/src/gallery.rs`
- **Depends on:** Task 15. **Risk:** low. **Route:** B.
- Today every argument of `play` takes a value. The arguments move into a function that returns a `PlayOrder` without opening a window, and `--watch` takes none.
- [ ] **Failing test:** `tests/watch.rs::watch_is_a_flag_without_a_value` asserts `parse_play(["--game", "gallery", "--project", dir, "--watch"]).map(|order| order.watch) == Ok(true)`. With the value-taking parser it fails with `left: Err(..)`, code `play.invalid_args`.
- [ ] Also `watching_a_pack_is_refused` asserts code `play.invalid_args` and that the message says a pack is never watched. The message matters: an unknown argument has the same code.
- [ ] Also, with a driven host loop, `an_edit_is_published_within_90_ticks` and `a_broken_edit_prints_one_line_and_goes_on`.
- [ ] **Passes when:** the suite passes. On macOS, edit an image during `play --watch` and attach the two pictures.

### Task 17: close the step

- **Goal:** the documents say what was built.
- Create: nothing.
- Modify: `docs/README.md`, `docs/TASKS.md`, `docs/wiki/kernel.md`, `docs/wiki/traceability.md`
- **Depends on:** Task 16. **Risk:** low. **Route:** C.
- [ ] **Failing check:** `rg -F "which is not started" docs/README.md docs/TASKS.md` finds the step 10 line in both before the change, and nothing after it. A document has no unit test.
- [ ] **Passes when:** `bash checks/verify.sh` and CI pass. Open PR 6. **Stop for Ben.**

## Verification

At the end of the step, on the branch of PR 6:

1. `bash checks/verify.sh` and `bash checks/mutants.sh`.
2. Each line of [Proof](../lld/10-assets.md#proof) has the tests below or, for the window, two attached pictures.
3. `checks/vision review 10` passes on the final text.

| Proof | Tests (task) |
| --- | --- |
| 1. Files equal code | `a_palette_png_becomes_rgba` (2), `a_stereo_wav_becomes_its_samples` (3), `a_gltf_and_a_glb_give_the_mesh_of_code` (4), `a_folder_gives_what_code_builds` (5) |
| 2. Each code, refused and accepted | The refusal tests named in Tasks 1 to 8, 11, 13 and 14, each beside an accepted neighbour in the same file; `a_missing_texture_names_its_chain` (5) |
| 3. Hostile input | `a_png_that_claims_100000_pixels_is_refused_before_decoding` (2), `a_truncated_buffer_is_refused`, `an_accessor_past_its_buffer_is_refused`, `a_node_cycle_is_refused`, `a_mesh_used_too_often_is_refused` (4), `an_index_longer_than_the_file_is_refused`, `a_pack_with_a_wrong_length_is_refused` (6) |
| 4. Loose and packed | `two_folders_give_the_same_bytes` (6), `loose_and_packed_list_alike` (8), `a_pack_and_a_folder_give_the_same_picture` (12) |
| 5. Replaced image | `a_reload_shows_from_the_next_tick` (11), `a_replaced_image_changes_the_picture`, `entities_are_the_same_with_and_without_a_reload` (12) |
| 6. Broken, reverted, mixed | `reading_b_changes_a_and_the_revision_is_refused` (5), `a_broken_file_keeps_the_old_revision`, `a_reverted_edit_is_not_published` (11), `a_broken_image_leaves_the_picture` (12) |
| 7. Changed prefab | `a_changed_prefab_needs_a_restart`, `a_restart_starts_paused_at_tick_0`, `a_restart_that_fails_keeps_the_old_world` (11) |
| 8. Removed item, lost frame | `a_removed_item_or_lost_frame_needs_a_restart` (11) |
| 9. Replay | `a_replay_shows_the_recorded_content`, `a_replay_shows_the_recorded_pictures`, `a_replay_needs_no_project_files`, `recording_a_replay_gives_the_same_bytes`, `a_reload_during_a_pinned_replay_is_refused` (14) |
| 10. Three ways alike | `the_three_ways_answer_alike` (8), `reload_answers_alike_three_ways` (12) |
| 11. Watcher | `a_delete_and_rename_save_is_reported_once`, `a_file_written_in_two_parts_is_reported_once` (15) |
| 12. Window | Two pictures from macOS (16) |
