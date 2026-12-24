# LLD 11a: Collision

**Outline.** Part of [11](11-gameplay.md). Ben's collision implementation choice remains open.

Entities report their shape and place, and the brick answers with contacts. Each entity corrects its own position. Define collider shapes, coordinate conventions, layers, and contact events. For the proposed AABB/capsule path, cover 2D and 3D overlap, sweep, penetration recovery, sliding and a kinematic controller. Specify stable contact tie-breaking, tolerances and the ticks between moving and learning of a contact. Keep jump rules and level constraints in sample code.

**Proof:** Move a fixture into a corner with equal-time contacts, repeat with reversed insertion order and compare final positions. Cover initial overlap, touching boundaries and high-speed motion.
