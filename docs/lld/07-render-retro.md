# LLD 07: `render-retro`

**Outline.** Needs 02, 05, 06. Provide `renderer` without exposing GPU objects to games.

## Contract and flow

- Entities send the renderer what to show. It never looks at an entity ([D036](../wiki/decisions.md#d036)). The brick keeps no game state ([D042](../wiki/decisions.md#d042)). Decide what to redraw when nothing new arrived, and have `eng-platform` hold device objects such as textures.
- Define camera, sprite, atlas, tilemap, mesh, material, light and text data. Specify side, follow and free cameras and pixel snapping.
- Extract a read-only frame. Draw vertex-lit meshes with fog, chunked tiles, batched sprites, text and optional overlays. Define depth, layer, y and stable tie ordering.
- Present the virtual target with integer nearest-neighbour scaling. Specify letterboxing and windows smaller than the target.
- Capture the same target before scaling. Specify frame numbering, color space, row padding and PNG errors. Use fixture data before asset loading lands.

## Proof

Capture a sprite scene and a mixed mesh/sprite scene at selected ticks. Compare virtual dimensions and pixel alignment across window sizes. Verify rendering never advances simulation or RNG state.
