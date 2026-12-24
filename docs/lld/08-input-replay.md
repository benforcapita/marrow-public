# LLD 08: Input and record/replay

**Outline.** Needs 01, 02. The `input` brick converts device events into actions. Playback supplies the same tick input without a device.

## Contract and flow

- Define bindings, axes, dead zones, pressed/held/released transitions and focus loss. Specify two changes to the same action in one tick.
- Assign events to ticks with a stable within-tick order. Keep input visible on its designated tick rather than waiting for next-tick simulation events.
- Specify recording version, seed, fixed rate, project/config identity, stream entries and end tick. Decide what to record before and after action mapping.
- Validate compatibility before playback. Define treatment of live devices and external control writes during replay.

## Proof

Record a press, hold and release with empty ticks between them. Replay headlessly and compare per-tick state and selected frames. Reject a corrupted stream at the offending entry.
