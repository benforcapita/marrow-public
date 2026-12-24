# LLD 11: Gameplay brick integration

**Outline.** Needs 02, 07, 09. Each brick has its own feature design and tests.

| Feature | Main design question |
| --- | --- |
| [11a Collision](11a-collision.md) | How does motion produce stable contacts? |
| [11b Audio](11b-audio.md) | How do simulation requests reach a device without making simulation depend on it? |
| [11c Tween](11c-tween.md) | How are property changes timed and ordered? |
| [11d HUD](11d-hud.md) | How is in-game layout expressed independently of the renderer? |
| [11e Debug](11e-debug.md) | How can diagnostics observe a run without changing it? |

These bricks follow one rule: they send events, and each entity changes itself
([D036](../wiki/decisions.md#d036) to [D042](../wiki/decisions.md#d042)). None of them reads or changes an entity, or remembers
anything between ticks.

## Integration proof

For each brick, document `brick.toml`, config defaults, control effects, events and ordering. Run its own fixture before composing the approved sample. Use only public contracts. Replay one interaction with audio and overlays enabled and disabled; compare simulation state, not intentionally different output pixels.
