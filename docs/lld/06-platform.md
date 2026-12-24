# LLD 06: Platform and GPU

**Outline.** Needs 01. `eng-platform` handles host lifecycles; renderer bricks own GPU drawing and input bricks own actions.

## Contract and flow

- Separate simulation-only, offscreen capture and windowed runs. A simulation-only run must not initialize a display or graphics adapter.
- Define `winit` event handling, focus, resize, suspension, shutdown and host pacing of fixed ticks. Keep wall time outside simulation systems.
- Specify device and surface ownership across the platform/renderer boundary, including who issues `wgpu` calls, handles device loss and completes readback.
- Describe raw input and audio device access, software adapter selection and diagnostics for unsupported hosts.

## Proof

Run without a display, then read a known offscreen pattern on software CI. Exercise resize, zero-size suspension and clean shutdown on a windowed host. A missing adapter must not break simulation-only runs.
