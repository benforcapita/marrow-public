# LLD 09: Narrow development interpreter

**Outline.** Optional and last in the build order ([D087](../wiki/decisions.md#d087)): build only if the finished engine shows the need. Needs 02, 03, 05. `narrow-lang` owns the language and interpreter. `eng-script` binds them to Marrow.

## Contract and flow

- Define the smallest syntax for data, systems, reactions, controls and events. A brick has no syntax for reaching an entity. Type-check effects and names against exported brick schemas.
- Carry source spans through typed intermediate representation (IR) and bytecode. Specify the schema and language version handshake at the host boundary.
- Bound memory and instructions per tick. Expose only declared events, not file I/O, wall time or unseeded randomness.
- Check replacement code before switching at a tick boundary. Define compatible state preservation and reject unsupported schema changes explicitly.

## Compiler front end

`narrow-lang` tokenizes and parses source, resolves names, checks types and
control effects, then emits typed IR with source spans. Both back ends consume
that IR. Neither re-parses source or independently decides whether a program
is valid. `eng check` stops after checking; development lowers to bytecode;
release delegates to [LLD 13](13-narrow-rust.md).

On reload, check the candidate against the active schema revision before
replacing any handlers. Test that an unknown event field produces the
same source diagnostic in check, reload and build modes.

## Proof

Reload a system while retaining entity state. A type error leaves the last good program active. A budget overrun identifies the offending source location and stops execution predictably.
