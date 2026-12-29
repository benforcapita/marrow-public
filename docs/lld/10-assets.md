# LLD 10: Assets and hot reload

**Outline.** Needs 01, 05. `eng-assets` owns loading, identity, watching and packing. [Step 07](07-render-retro.md#content) creates it with an in-memory library. Bricks consume assets through handles.

## Contract and flow

- Define project-relative IDs, dependencies, handle lifetime and loading states for images, audio and glTF. Keep device-specific upload in the owning brick.
- Coalesce file changes, decode and validate replacements, then expose a consistent revision at a defined boundary. Specify how dependent scenes and prefabs refresh.
- Define missing-file behavior, failed replacements and replay behavior when watched files change.
- Specify archive indexing and stable packing order. Development files and packed builds must resolve the same logical IDs.

Build-time validation and optional conversion are defined in
[LLD 10a](10a-asset-compilation.md). Runtime loading does not invoke an importer tool.

## Proof

Replace an image and verify the next committed revision in a capture. Try an invalid replacement and verify the previous revision remains usable. Load the same fixture from an archive.
