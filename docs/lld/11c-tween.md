# LLD 11c: Tween and timers

**Outline.** Part of [11](11-gameplay.md).

The entity holds its own start, end and elapsed ticks. It reports them, the brick answers with the next value, and the entity applies it to itself. Define supported property types, tick-based duration, interpolation, easing, cancellation and completion events. Specify when the first and last values are applied, which value an entity takes when two tweens target it and what happens if the target disappears.

**Proof:** Compare a ten-tick tween run in one batch and ten steps. Verify the exact final value and one completion event. Cover zero duration, cancellation and a removed target.
