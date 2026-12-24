# LLD 11b: Audio

**Outline.** Part of [11](11-gameplay.md).

Define clip handles, voices, mix groups, gain, looping and typed play/stop controls. Specify how ordered tick requests cross to the platform audio device, how voice limits are resolved and how missing clips differ from missing output hardware. Device timing must not drive simulation. The brick remembers nothing ([D042](../wiki/decisions.md#d042)): playing voices belong to the platform device, and an entity remembers what it asked for.

**Proof:** Send overlapping play and stop requests to a test sink. Compare the request trace during replay without an audio device. Test a missing clip and exhausted voice capacity.
