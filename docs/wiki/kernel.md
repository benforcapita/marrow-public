# How the kernel works and how bricks connect

[Wiki home](../README.md) | [Runtime design](../lld/01-kernel-runtime.md) | [ECS design](../lld/01a-ecs-adapter.md) | [Decision log](decisions.md)

The kernel has five parts: runtime, scheduler, ECS, events and errors
([D017](decisions.md#d017)).

## Bricks and entities

**Bricks and entities never touch each other. They meet only through events.**

| | Does | Cannot |
| --- | --- | --- |
| **Brick** | Runs systems that read and send events | See, change, define or create an entity; know another brick; remember anything |
| **Entity** | Subscribes to events and changes its own values. Holds all the state there is | Change another entity, or change an event |
| **Runtime** | Creates and removes entities, delivers events | Know what an event means |

```mermaid
flowchart LR
    B["BRICK<br/>systems"] -->|sends| E["EVENTS<br/>never change"]
    E -->|next tick| N["ENTITY<br/>changes itself"]
    N -->|sends| E
    E -->|next tick| B
    R["RUNTIME"] -->|"creates, removes"| N
```

A brick announces what happened. This is all of it, and the brick has no idea
what an enemy is:

```rust
builder.import("collision", |brick| {
    brick.simulate("compare", |bodies: Reader<Body>, mut out: Writer<Hit>| {
        // ...compares what entities reported about themselves...
        out.send(Hit { enemy: entity });
        Ok(())
    });
});
```

The entity decides what a hit costs, and changes itself:

```rust
struct Enemy { health: i64 }

builder.entity("enemy", |kind| {
    kind.uses("collision")
        .create_on(|due: &Due| Enemy { health: due.health })
        .on(|enemy: &mut Enemy, hit: &Hit, me| {
            enemy.health -= 1;
            me.send(Hurt { enemy: me.id(), left: enemy.health });
            Ok(())
        })
        .on(|_: &mut Enemy, hurt: &Hurt, me| {
            if hurt.left == 0 {
                me.leave();
            }
            Ok(())
        });
});
```

| Call | Meaning |
| --- | --- |
| `at_start(values)` | The runtime creates one when the game starts. |
| `create_on(event)` | The runtime creates one for each such event. |
| `on(event)` | Subscribe. The reaction gets its own values to change and the event to read. |
| `every_tick(speak)` | Speak once in every tick, after all reactions, even if no event arrived. It can read the entity's values and send events, but change nothing ([D073](decisions.md#d073)). |
| `uses(brick)` | The game does not start without this brick. |
| `me.send(event)` | Announce something. It arrives on the next tick. A drawing after this tick already shows it ([D080](decisions.md#d080)). |
| `me.leave()` | Ask the runtime to remove this entity. It handles nothing more. |

An event can name one entity with `Event::target`, and then only that entity gets
it. Otherwise every subscriber does. The ID says who an event is for. It opens
nothing: there is no way to look an entity up.

**A brick has no memory** ([D042](decisions.md#d042)). It knows only the events
that arrived this tick. If something must be remembered, an entity remembers it:
the score is a value of the `board` entity, not of a score brick. Settings are
entities too ([D055](decisions.md#d055)): if a brick needs a value, it asks each
tick and the entity answers with an event, the way it asks for positions.

**The compiler enforces this.** A system that asks for an entity's values, a brick
that defines an entity, a reaction that edits an event and a system or reaction
that captures anything but fixed `Copy` constants all fail to compile. The lint
`marrow_hidden_memory` rejects statics that could hold state.
The examples in [runtime.rs](../../kernel/eng-core/src/runtime.rs) and
[entity.rs](../../kernel/eng-core/src/ecs/adapter/entity.rs) are tested for it.

## Brick and game manifests

`eng-brick` parses `brick.toml` contracts and explicit `game.toml` selections
without starting a runtime. It validates local declarations. `resolve` then
checks the selection and returns a plan: versions, one provider per capability
and every system in order ([D038](decisions.md#d038)). `link` turns that into a
game that is ready to start: it checks each Rust brick against its own
`brick.toml` and applies the game's phases and order ([D044](decisions.md#d044)). See [LLD 02](../lld/02-brick-system.md)
and the [linking tests](../../kernel/eng-brick/tests/link.rs), which swap one provider for another.

The linked game's [control bus](../lld/02-brick-system.md#control-bus) is host-only
([D045](decisions.md#d045)). A write queues the brick's typed event for the
opening of a future tick. It is delivered through the same channel as a game
event. There are no reads: a brick holds nothing to read. Neither control can
access an entity, and bricks send events rather than invoking controls.

## The graph

Solid boxes work today. Dashed boxes are planned, so their connections are proposals.

```mermaid
flowchart TB
    subgraph bricks["BRICKS"]
        direction LR
        testing["testing suite:<br/>spawner, weapon,<br/>collision, screen"]:::works
        retro["render-retro"]:::works
        collision["collision"]:::planned
        input["input"]:::works
        others["tween"]:::planned
        output["hud, debug,<br/>audio"]:::planned
    end

    subgraph kernel["KERNEL"]
        runtime["1 RUNTIME<br/>imports bricks, counts ticks"]:::kernel
        scheduler["2 SCHEDULER<br/>checks and fixes the order"]:::kernel
        subgraph tick["ONE TICK, 60 per game second"]
            direction LR
            turn["deliver events"]:::kernel --> prepare["prepare"]:::kernel --> simulate["simulate"]:::kernel --> react["react"]:::kernel --> step["entities react,<br/>leave and appear"]:::kernel
        end
        ecs[("3 ECS<br/>entities and<br/>their own values")]:::kernel
        events[("4 EVENTS<br/>messages<br/>read on the next tick")]:::kernel
        draw["DRAW, only looks<br/>when the host asks"]:::kernel
        errors["5 ERRORS<br/>the first failure<br/>stops the game"]:::kernel
    end

    testing & collision & input & others -->|"a phase"| runtime
    retro & output -->|draw| runtime
    runtime --> scheduler --> tick
    step <-->|"own values only"| ecs
    tick <-->|"Reader, Writer"| events
    events -->|Reader| draw
    tick -->|a system fails| errors

    classDef kernel fill:#e8f1fd,stroke:#2f6fd0,color:#10233f
    classDef works fill:#dff5e6,stroke:#187549,color:#143626
    classDef planned fill:#ffffff,stroke:#8a8a8a,color:#444444,stroke-dasharray:5 4
    style bricks fill:#fafafa,stroke:#cccccc
    style kernel fill:#fafafa,stroke:#2f6fd0
    style tick fill:#ffffff,stroke:#cccccc
```

There is no line from the bricks to the ECS, because there is no such path.
Startup is not shown: it runs once, before tick 1. The order of the ticks is in [runtime.rs](../../kernel/eng-core/src/runtime.rs)
and [adapter.rs](../../kernel/eng-core/src/ecs/adapter.rs).

## Connect a brick

```rust
builder.import("weather", |brick| {
    brick
        .simulate("gust", |tick: Tick, mut out: Writer<Gust>| {
            out.send(Gust { strength: (tick.0 % 3) as i64 });
            Ok(())
        })
        .after("forecast");
});
```

1. **Import** it under a name. Importing the same name twice is an error.
2. **Recommend a phase.** Every tick runs `prepare`, `simulate`, then `react`. `startup` runs once. `draw` is outside the tick and can only read. Use only the phases you need.
3. **List what each system needs** as its parameters. That is the whole connection:

| Parameter | Gives the brick | When others notice |
| --- | --- | --- |
| `Writer<Hit>` | Send an event | Next tick. `draw` shows it after this one |
| `Reader<Hit>` | In a tick: events sent last tick, and host input queued for this one. In `draw`: events sent during the latest tick, without host input ([D080](decisions.md#d080)) | |
| `Tick` | The current tick number | |

4. **Order it only where it matters.** If two systems in a phase send the same event, the game refuses to start until one says `after("system")`. The error names both systems and the event. All other systems run by brick name, then system name, so the order of your imports never matters ([D030](decisions.md#d030)).

The game can change a system's order and move it between tick phases without
editing the brick ([D020](decisions.md#d020)). Startup and draw systems keep
their slots ([D050](decisions.md#d050)):

```rust
builder.adjust("weather", "gust", |gust| {
    gust.phase(Phase::React).unordered().after_brick("clock")
});
```

Only the game names other bricks. Moving a sender to another tick phase keeps
next-tick delivery, but can change the order in which readers see events of the
same type from multiple senders.

## One entity, tick by tick

An entity takes one step per tick ([D040](decisions.md#d040)). It acts after all
bricks have run. A hit, the lost health and the death take three ticks. The
[testing suite](#the-testing-suite) checks this:

| Tick | Bricks | Entities, after the bricks |
| --- | --- | --- |
| 1 | `spawner` sends `Due` | |
| 2 | | The runtime creates the enemy |
| 3 | | The enemy takes part from here on |
| 5 | `collision` sends `Hit` | |
| 6 | | The enemy loses health and sends `Hurt` |
| 7 | | The enemy reads `Hurt`, sends `Died` and leaves |
| 8 | A `Hit` sent in tick 7 finds nobody | The scoreboard, also an entity, counts `Died` |

- Reactions run in the order they are listed. Each handles its events in the order they were sent, so two hits in one tick both count.
- An entity that left handles nothing more, so it dies once.
- What an entity sends arrives on the next tick, as for bricks ([D028](decisions.md#d028)).
- Kinds act in name order, so the order they were defined in changes nothing. Within a kind, each reaction takes one event at a time and tells every entity it is for, in the order they were created. So two entities answering events 1 and 2 answer A1, B1, A2, B2.

## Example: two readers, one event

| Point | Writer sends | Reader A sees | Reader B sees |
| --- | --- | --- | --- |
| Startup | `10` | Not running | Not running |
| Tick 1 | `20` | `10` | `10` |
| Tick 2 | Nothing | `20` | `20` |
| Tick 3 | Nothing | Empty | Empty |

## Every brick and its connection

The phases are suggestions. The default list and order are still [open](../README.md#decisions-for-ben).

| Brick | Suggested phase | Connects through | Status |
| --- | --- | --- | --- |
| [`input`](../lld/08-input-replay.md) | `prepare` | Reads the keys of the host and the bindings of an entity, and sends actions ([D081](decisions.md#d081)) | Works, with keyboard and mouse. What it sends can be recorded and replayed without a window |
| [`collision`](../lld/11a-collision.md) | `simulate` | Asks entities where they are, tells them what they touched | Planned |
| [`tween`](../lld/11c-tween.md) | `simulate` | Sends the next value; the entity applies it | Planned |
| [`render-retro`](../lld/07-render-retro.md) | `draw` | Draws what entities ask it to draw ([D069](decisions.md#d069)) | Works, in 2D, in 3D and in a window. Its content comes from code or [from files](#a-game-made-of-files) |
| [`hud`](../lld/11d-hud.md) | `draw` | Draws what entities send it | Planned |
| [`debug`](../lld/11e-debug.md) | `draw` | Draws what entities send it | Planned |
| [`audio`](../lld/11b-audio.md) | `react` | Reads events such as a hit | Planned. Needs the audio device (step 11; defined in step 06). Sound files already load ([LLD 10](../lld/10-assets.md#loading)) |

Choosing bricks from `game.toml`, versions and `brick.toml` are
[step 02](../lld/02-brick-system.md). That step builds shared
infrastructure, not any of the listed bricks.

## Follow a run

The [`eng run` command](../../README.md#run-the-kernel) starts a game with no bricks. `{"frames":120}` says it
completed 120 ticks, not that it drew 120 images or waited two seconds.
[The kernel tests](../../kernel/eng-core/tests/kernel.rs) check one rule each:

```sh
cargo test -p eng-core --test kernel
cargo test -p eng-core registration_order_and_shuffling_never_change_the_result
```

### The testing suite

The [testing suite](../../testing-suite/scenarios/src/lib.rs) is a small fight made of
bricks and entities ([D029](decisions.md#d029)). It is also the best example to copy.
No brick knows another, and none sees an entity. They are for testing, not for games:

| Brick | Sends | Reads |
| --- | --- | --- |
| `spawner` | `Due`: a target is due | |
| `weapon` | `Fired`, and `Fly` every tick | |
| `collision` | `Locate`: where are you? `Hit`: you were hit | `Body`: an entity's answer |
| `screen` | | `Show`: an entity asks to be seen. `Mark` |
| `faulty` | Fails on purpose | |
| `checker` | `Roll`: who is there? | `Here`: an entity's answer |

| [Entity](../../testing-suite/scenarios/src/entities.rs) | Created | Changes in itself |
| --- | --- | --- |
| `enemy` | On `Due` | Loses health on `Hit`, leaves at zero |
| `bullet` | On `Fired` | Moves on `Fly`, leaves on `Hit` |
| `board` | At the start | Adds to the score on `Died` |

`checker` holds every check. `environment` holds the log that bricks and entities
write to, outside the kernel, so a broken kernel cannot hide a mistake. Watch the
fight and run every scenario:

```sh
cargo run -p testing-suite
```

### A game made of files

The [`gallery`](../../testing-suite/projects/gallery/assets.json) is a project folder whose
images, sprite, map, font, mesh and sound come from files named in `assets.json`. The kernel
knows nothing of them. The host loads and checks the files, and `render-retro` only reads the
result ([D090](decisions.md#d090)). Entities name an item by its ID, such as `hero/run`.

Stock `eng` checks, lists and packs the project:

```sh
cargo run -p eng-cli -- check --path testing-suite/projects/gallery
cargo run -p eng-cli -- asset list --path testing-suite/projects/gallery
cargo run -p eng-cli -- asset pack --path testing-suite/projects/gallery --out target/gallery.pack
```

Stock `eng` links no bricks until [step 15](../lld/15-build-export.md), so the testing suite
runs the game. `capture`, `play`, `serve` and `replay` take `--project DIR` or `--pack FILE`:

```sh
cargo run -p testing-suite -- capture --game gallery --pack target/gallery.pack --frames 2 --out target/shots
cargo run -p testing-suite -- play --game gallery --project testing-suite/projects/gallery --watch
cargo run -p testing-suite -- serve --game gallery --project testing-suite/projects/gallery --listen 127.0.0.1:4000
```

While `serve` runs, edit a file. Then reload from a second terminal, and step once because
the session starts paused:

```sh
cargo run -p eng-cli -- reload --connect 127.0.0.1:4000
cargo run -p eng-cli -- step --frames 1 --connect 127.0.0.1:4000
```

| You change | What happens |
| --- | --- |
| An image, a sound or a mesh | The new content shows from the next tick. Entities keep their values |
| `game.toml`, the running scene or one of its prefabs, or you remove an item or a sprite's frames | `reload` answers `restart_needed`. `reload --restart` builds a new world at tick 0, and the running state is lost ([D091](decisions.md#d091)) |
| A file so that it is broken | The game keeps the last good content, and the error names the file |

`play --watch` looks at the files every 30 ticks, reloads, and restarts when a restart is needed.
With `--record run.jsonl` it saves the run before each restart as `run.1.jsonl`, `run.2.jsonl` and
so on, under the first free number, and prints each name to standard error. `run.jsonl` holds the
run after the last restart. If a part cannot be saved, the game does not restart.
A pack is never watched. `record` writes the content that the run used beside the recording, so
`replay` shows the same pictures after the files changed ([D098](decisions.md#d098)).
[LLD 10](../lld/10-assets.md#failures) lists every failure code.

## Diagnose a failure

| Code | What to do |
| --- | --- |
| `ecs.ambiguous_order` | Order the two named systems. |
| `ecs.conflicting_access` | One system asks to send the same event twice. Ask once. |
| `entity.unknown_brick` | Import the brick that the entity uses. |
| `entity.unknown_event` | Select the brick whose event the entity subscribes to or sends, or use an event of a selected brick. |
| `input.unknown_event` | Select the brick whose event the host sends, or send an event of a selected brick. |
| `brick.contract_mismatch` | Make the Rust brick and its `brick.toml` say the same. The message shows both. |
| `entity.duplicate_kind` | Give each kind of entity its own name and its own type. |
| `runtime.entity_failed` | Read the kind of entity, tick and `cause`. Fix it and start a new game. |
| `schedule.unknown_system`, `schedule.unknown_brick` | Fix the name in `after` or `after_brick`, or import the brick. |
| `schedule.duplicate_system`, `runtime.duplicate_brick` | Rename or remove one. |
| `schedule.later_phase` | A system runs after one in a later phase. Change a phase, or call `unordered()`. |
| `schedule.cycle` | Remove one order from the named circle. |
| `runtime.system_failed` | Read the slot, system, tick and `cause`. Fix it and start a new game; earlier changes are not undone. |
