# LLD 02: Brick system

**Revised and approved by Ben on 23 December 2026** ([D043](../wiki/decisions.md#d043)). **Second revision, removing brick settings, approved by Ben on 24 December 2026** ([D055](../wiki/decisions.md#d055)). Needs [01](01-kernel-runtime.md) and [01a](01a-ecs-adapter.md).

| Part | State |
| --- | --- |
| [Bricks and entities meet only through events](#who-does-what) ([D036](../wiki/decisions.md#d036) to [D041](../wiki/decisions.md#d041)) | Built |
| [Bricks have no memory](#bricks-have-no-memory) ([D042](../wiki/decisions.md#d042)) | Built |
| [Settings are entities](#settings-are-entities) ([D055](../wiki/decisions.md#d055)) | Built |
| Reading both manifests ([D034](../wiki/decisions.md#d034)) and [resolution](#resolution-and-order) ([D038](../wiki/decisions.md#d038)) | Built |
| [Linking](#linking-native-bricks) ([D044](../wiki/decisions.md#d044)) | Built |
| [Control bus](#control-bus) ([D045](../wiki/decisions.md#d045)) | Built |

The first version, at `d7d67c5`, let bricks read and write
components and require each other. That was never what Ben wanted a brick to be.

This step builds shared infrastructure and proves it with test fixtures. It
ships no production bricks ([D033](../wiki/decisions.md#d033)), and no dynamic
loading, downloads, scenes, Narrow or network commands.

## Who does what

**Bricks and entities never touch each other. They meet only through events.**

| Part | Does | Never does |
| --- | --- | --- |
| **Brick** | Runs systems that read and send its own events | Knows another brick; sees, defines, creates or changes an entity; holds a value or remembers anything |
| **Event** | States a fact, such as "enemy 7 was hit for 1" | Changes after it is sent |
| **Entity** | Holds its own values, which are all the state there is, uses bricks, subscribes to events and changes itself | Changes another entity |
| **Runtime** | Creates and removes entities through the ECS, delivers events to those that subscribed | Knows what any event means |
| **Game** | Picks bricks, defines the kinds of entity and connects them | |

```mermaid
flowchart LR
    B["Brick<br/>systems"] -->|sends| E["Events<br/>read-only"]
    E -->|next tick| N["Entity<br/>changes itself"]
    N -->|sends| E
    E -->|next tick| B
    R["Runtime + ECS"] -->|creates, removes| N
```

## One step per tick

A tick runs in this order:

1. The runtime delivers the events sent in the last tick.
2. Bricks run in `prepare`, `simulate` and `react`. They read events and send new ones.
3. When the last phase ends, each entity handles the events it subscribed to and changes itself. Anything it sends arrives in the next tick.
4. The runtime removes entities that left and creates new ones, which take part from the next tick.

Killing an enemy takes three ticks ([D040](../wiki/decisions.md#d040)):

| Tick | What happens |
| --- | --- |
| 1 | A brick sends `Hit` for the enemy. |
| 2 | The enemy reads `Hit`, takes 1 from its own health and sends `Hurt` with 0 left. |
| 3 | The enemy reads `Hurt` and leaves. It is gone before tick 4 starts. |

Entities update at one point in the tick rather than in every phase. Events
arrive on the next tick either way, so more points would add rules and gain
no speed. If several hits arrive together, the enemy handles them in the order
they were sent. Kinds act in name order. Within a kind the order is reaction, then event, then entity by creation.

**The cost:** when a brick turns a key press into movement, the press is sent in
tick 1, the brick sends `Move` in tick 2, the player moves in tick 3 and the
renderer brick hears of it in tick 4. That is about 50 ms. A player that
subscribes to the key press directly saves one tick. Measure this once there is
a window ([D024](../wiki/decisions.md#d024)).

## Entities

A game defines each kind of entity once: its values, the bricks it uses and how
it reacts to each event. A brick cannot define one. This works today:

```rust
struct Enemy { health: i64 }

game.entity("enemy", |kind| {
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

- An event can name one entity or none. If it names one, only that entity gets it.
- A reaction gets the event to read and its own entity's values. It has no way to reach another entity.
- Subscribing is how an entity uses a brick. `uses` also names the brick, so the game does not start without it.
- `create_on` has the runtime create the entity. The brick only sends `Due` and never learns what became of it.
- Entities may send events too. That is the only way anyone hears about them.

## Bricks have no memory

All memory and all state management are inside entities ([D042](../wiki/decisions.md#d042)).
Between ticks a brick knows nothing. There are no settings: a brick cannot hold
a value, and it cannot even recommend a default ([D055](../wiki/decisions.md#d055)).

Collision still needs to know where things are, so it asks, and entities answer:

| Tick | What happens |
| --- | --- |
| 1 | `collision` sends `Locate`. |
| 2 | Each entity answers with `Body`: its place and side. |
| 3 | `collision` compares the answers that arrived this tick, sends `Hit` to those that touch, and forgets them. |

It asks every tick, so an answer arrives every tick. On an M1 Pro, 10,000 entities
that move and report every tick take about 0.32 ms of the 16.7 ms available. The
alternative was a copy inside the brick, which can go out of date and would have
to be saved for replay.

A system and a reaction can hold only `Copy` values, so a captured counter, list
or lock does not compile. A lint rejects statics that could hold state. A fixed
constant the brick's logic is made of, which no game would ever tune, is code
rather than a value: it stays. Anything a game could want different — including
tables of content such as the testing suite's targets and shots — lives in an
entity, and the brick asks for it like collision asks for places.

## Settings are entities

A setting is an entity like any other ([D055](../wiki/decisions.md#d055)). The
game defines the kind with its first values in the game's code. It changes its
own values when an event tells it to, and it answers any brick that asks:

```rust
struct Tuning { strength: i64 }

game.entity("tuning", |kind| {
    kind.uses("wind").at_start(Tuning { strength: 1 });
    kind.on(|tuning: &mut Tuning, _: &HowHard, me| {
        me.send(Blows { strength: tuning.strength });
        Ok(())
    });
    kind.on(|tuning: &mut Tuning, set: &SetStrength, _| {
        tuning.strength = set.strength;
        Ok(())
    });
});
```

- The brick learns the value only from the answer, and it asks again every tick,
  so a changed setting reaches it one ask later.
- Whoever launches the game changes a setting through the brick's write control,
  whose event the settings entity handles. Launch-time and in-game changes take
  one path, so both replay the same way. There is no launch-time override of a
  brick, because there is nothing in a brick to override.
- Scenes (step 05) can later spell the first values as data; the kind and its
  reactions stay in the game.

## Manifests and registration

One `brick.toml` per brick, one `game.toml` per game. Names of bricks,
capabilities, systems and controls use lowercase kebab-case. Event and field
names are case-sensitive. Unknown keys are rejected.

```toml
# brick.toml
name = "test-switch"
version = "1.0.0"
provides = ["switch"]

[capabilities.switch]
events = ["Flip", "Flipped"]
controls = ["flip"]

[events.Flip.fields]
target = "entity"

[events.Flipped.fields]
target = "entity"

[systems.update]
phase = "simulate"
receives = ["test-switch/Flip"]
sends = ["test-switch/Flipped"]

[controls.flip]
effect = "write"
event = "Flip"
params = { target = "entity" }
```

```toml
# game.toml
[bricks.test-switch]
version = "1.0.0"

[bricks.test-switch.systems.update]
phase = "react"
```

| Contract | Rule |
| --- | --- |
| Version | Exact `MAJOR.MINOR.PATCH`, one per brick. It is separate from the Cargo package version. |
| Selection | The game lists every brick. Nothing is added implicitly. A brick has no requirements, and a manifest that names another brick is rejected. An empty selection is allowed. |
| Events | A brick declares every event it reads or sends, with typed fields. A brick exports these events and no other types. Fields can be `bool`, `i64`, `u64`, `f32`, `string` or `entity`. |
| Systems | Each has a slot (`startup`, `prepare`, `simulate`, `react` or `draw`), the events it receives and sends, and `after` for systems of the same brick. Only a game orders bricks, with `after_bricks`. A game can change either order list or move a system between tick phases. Startup and draw systems keep their slots. `draw` cannot send. |
| Swapping | Two bricks that provide the same capability export events and controls with the same names and fields. The game imports the chosen one under the capability's name (`use render_retro as renderer`), so a swap changes that line and `game.toml`. If the two disagree, the game does not start. |

A `brick.toml` cannot mention an entity or its values: `components`, `reads` and
`writes` are rejected. It cannot declare settings either: `config` is rejected
the same way, with `brick.invalid_manifest` and a hint that values belong in
entities. So is `[bricks.<name>.config]` in a `game.toml`. There are no launch
values: `link` takes the game and the bricks and nothing else.

## Resolution and order

1. Parse and validate the manifests and linked identities.
   Index capabilities from the selection. Reject two providers for the
   same capability even if nobody requires it; report the capability and
   both providers.
2. Apply game overrides, then resolve named order. Local `after`
   in an earlier slot is already satisfied; pointing to a later slot is an
   error. `after_bricks` orders only the systems in the same slot and must
   name a selected brick. Reject unknown names and order cycles. Build and
   validate all slots before running any startup system.
3. Check that each linked brick matches its manifest. Run nothing until
   every check has passed.

**Same-phase order.** Bricks share no data, so two systems conflict only when
both send the same event. They then need an explicit order. Every other tie
goes by brick name, then system name. Check conflicts before applying the
tie-break, so a rename can never hide one. The kernel runs systems in the order
the plan shows. See [D030](../wiki/decisions.md#d030).

Import should offer a default selection with recommended phases and order
([D020](../wiki/decisions.md#d020)). Accepting it gives the same explicit
selection as choosing by hand, so an offered default is just a `game.toml`. The
resolver holds no default list.

## Linking native bricks

A Rust brick is a function that registers systems, the events it exports and its own
`brick.toml`. The manifest is built in with `include_str!`, so the name and version
exist only once:

```rust
publish!(HowHard {});
publish!(Blows { strength: i64 });
publish!(Gust { strength: i64 });

pub fn brick() -> Result<NativeBrick, ManifestError> {
    let wind = NativeBrick::new("wind/brick.toml", include_str!("../brick.toml"), |brick| {
        brick.simulate("ask", |mut out: Writer<HowHard>| {
            out.send(HowHard {});
            Ok(())
        });
        brick.simulate("blow", |answers: Reader<Blows>, mut out: Writer<Gust>| {
            for answer in answers.read() {
                out.send(Gust { strength: answer.strength });
            }
            Ok(())
        });
        Ok(())
    })?;
    Ok(wind.exports::<HowHard>().exports::<Blows>().exports::<Gust>())
}
```

The brick asks how hard to blow, and a settings entity answers, as in
[settings are entities](#settings-are-entities). A game starts in three steps.
Nothing runs before the last one:

```rust
let mut game = link(&GameManifest::parse("game.toml", source)?, &[wind::brick()?])?;
game.entity("kite", |kite| { /* values and reactions */ });
game.initialize()?;
```

`link` resolves the selection and then compares each selected brick with its
manifest. They must agree exactly ([D044](../wiki/decisions.md#d044)):

| Compared | How |
| --- | --- |
| Events | The same names, field names and field types. `publish!` rejects unsupported Rust field types at compile time. `link` rejects any mismatch between the Rust events and the manifest. |
| Systems | The same names, phase and `after`, and the same events received and sent. The kernel reports what a system really asks for, so a brick cannot understate it. |
| Controls | A write binds the declared exported event through `NativeBrick::writes::<Event>(name)`, and its parameters must match that event's fields. A control declared with `effect = "read"` is rejected: there is nothing in a brick to read. |
| Other bricks | A brick that orders itself after another brick, or shares an event type with one, is rejected. |

Write `publish!(Hit for enemy { enemy: Entity })` for an event that only one entity gets.
Then `link` applies the game's phases and order. An entity that subscribes to an
event no selected brick exports stops the start, because that event would never
come. This works even if the program does not include the missing brick. Events a
game defines for its own entities need no brick.

`eng` cannot start a game from a file yet: a program has to include the Rust
bricks, and generating that program is [step 15](15-build-export.md).

`eng-core` never reads a manifest and never imports a brick
([D017](../wiki/decisions.md#d017)).

## Control bus

A control is a typed command for a brick, called by the CLI, the server or a
test through one handler. [LLD 03](03-control-api.md) adds the transports.

- **Write:** check the arguments, then send the brick's event that the manifest names for it, at the start of the assigned tick. A control changes nothing directly, so a command and a game event follow the same path and replay the same way. This is also how whoever launches the game changes a setting: queue the control for the first tick, and the settings entity reacts to its event.

There are no read controls: a brick holds nothing to read
([D055](../wiki/decisions.md#d055)). Looking at an entity's values is
inspection, which belongs to step 03.

A bad call never runs. Bricks cannot call controls, their own or another's:
they send events. A running linked game exposes `enqueue` to the host.
Use `brick/control` for a concrete address or
`cap:capability/control` for an exported capability entry. The host supplies
calls in order with their future ticks; at delivery, events from the previous
tick and any direct game input precede the queued controls for that tick.
Neither wall time nor threads affect a run.

## Failures

Each has a stable code, a message, a hint and a file and line where known.

| Failure | Code | State |
| --- | --- | --- |
| Malformed manifest, duplicate entry or another brick's name | `brick.invalid_manifest` | Built |
| A manifest or game file declares settings | `brick.invalid_manifest` | Built |
| A control sends an event that the brick's own `draw` reads, which never sees it ([D083](../wiki/decisions.md#d083)) | `brick.invalid_manifest` | Built |
| Selected brick or version not available | `brick.registration_mismatch` | Built |
| Two providers of one capability | `brick.competing_providers` | Built |
| Impossible order | `schedule.unknown_system`, `schedule.unknown_brick`, `schedule.later_phase`, `schedule.fixed_phase`, `schedule.cycle` | Built |
| Two systems send one event without an order | `ecs.ambiguous_order` | Built in the kernel |
| One system asks to send the same event twice | `ecs.conflicting_access` | Built in the kernel |
| Two systems of one brick share a name | `schedule.duplicate_system` | Built in the kernel |
| The host imports one brick twice | `runtime.duplicate_brick` | Built in the kernel |
| A brick subscribes to an event that it sends | `brick.sends_to_itself` | Built in the kernel |
| Rust brick and manifest disagree | `brick.contract_mismatch` | Built |
| An entity uses a brick the game did not import | `entity.unknown_brick` | Built in the kernel |
| An entity subscribes to an event of a brick the game left out, or sends one during a tick | `entity.unknown_event` | Built in the kernel |
| The host sends an event of a brick the game left out | `input.unknown_event` | Built in the kernel |
| Two kinds of entity share a name or a type | `entity.duplicate_kind` | Built in the kernel |
| An entity's reaction fails | `runtime.entity_failed` | Built in the kernel |
| Unknown control or bad arguments | `control.unknown`, `control.invalid_params` | Built |

A failed system or handler stops the run. Earlier changes are not undone
([D011](../wiki/decisions.md#d011)).

## Build order

One PR each, with its tests:

1. **Repeatable order:** make the kernel follow the tie-break above. Done.
2. **Linking:** start a game from a `Plan`. Swap two providers without changing an entity. Reject a mismatch before `startup` runs. Check event field types. Done.
3. **Control bus:** send a command, and get the same result as from the matching event. Done.
4. **Settings are entities:** remove config from the manifests, linking and the control bus, and remove read controls. A manifest or game file that declares settings is rejected. The testing suite shows the right pattern: a settings entity starts with a value, changes it when an event arrives and answers a brick that asks, and the checker stops using config. Done.

**Exit check.** `cargo test --locked -p eng-brick` covers parsing, resolution, linking and controls.
`cargo run -p testing-suite`
shows bricks and entities at work. Run `bash checks/verify.sh` for everything.
