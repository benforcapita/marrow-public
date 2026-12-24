# LLD 11d: In-game HUD

**Outline.** Part of [11](11-gameplay.md). No editor or GPU API.

Define virtual-resolution anchors, offsets, text, images, visibility and layer order. Specify which events entities send to update the HUD and how they become declared renderer inputs. Address missing fonts, clipping and resizing without introducing game-specific widgets.

**Proof:** Capture anchored text and an image over a moving scene at two window sizes. Compare virtual positions and verify hiding the HUD leaves the underlying scene unchanged.
