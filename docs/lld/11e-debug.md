# LLD 11e: Debug drawing

**Outline.** Part of [11](11-gameplay.md). Optional diagnostic brick, not kernel UI.

Define line, bounds and label requests, coordinate spaces, tick lifetimes, category filters and toggle controls. Draw only what entities send and submit overlay primitives through the renderer contract. Specify whether captures include overlays and how disabled mode discards requests.

**Proof:** Toggle a one-tick overlay, capture before and after expiry and compare simulation traces with the brick absent. Verify no stale geometry appears when re-enabled.
