# LLD 05: Scenes, prefabs and reflection

**Outline.** Needs 01, 02. `eng-scene` maps text to registered data. Scene syntax and first sample await Ben's decision.

## Contract and flow

- A scene lists entities and their starting values. The runtime creates them; bricks do not take part ([D037](../wiki/decisions.md#d037)).
- Define reflected fields, defaults, optional values and entity references. Generate JSON schemas from the same registry used by inspection.
- Specify prefab composition and override precedence. Detect recursive expansion with the full reference chain.
- Validate names and field types before spawning. Allocate entities, then resolve references so forward links work. Define cleanup on failure.
- Save in stable order without persisting ephemeral runtime IDs. Share validation with `eng check`.

## Proof

Load two instances of a prefab with different overrides. Save and reload, comparing data and links rather than raw IDs. Reject a dangling link, cycle and bad field with source paths.
