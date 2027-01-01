# LLD 08: Input and record/replay

**Approved by Ben on 2026-12-30 ([D082](../wiki/decisions.md#d082)), with [plan 08](../plans/08-input-replay.md). PRs 1, 2 and 3 are built.** Needs [02](02-brick-system.md), [03](03-control-api.md),
[06](06-platform.md) and [07](07-render-retro.md). Follows
[D080](../wiki/decisions.md#d080) and [D081](../wiki/decisions.md#d081).

## Result

A person plays a game with the keyboard and mouse. An agent plays the same game
from a text file. Everything sent to a game can be saved and played again with the
same result, without a keyboard or a window. An agent can therefore repeat a bug
exactly and check its fix.

A picture also shows the newest state of the game: an entity moves, and the picture
of that same tick shows it there.

**Not in this step:** gamepads, touch, analog axes and dead zones, typed text,
several mice or keyboards, a menu that changes keys, assertions on a replay
([step 12](12-testing.md)), and a project's own bricks in `eng`
([step 15](15-build-export.md)).

## Vision check

Answers to the [rules in AGENTS.md](../../AGENTS.md#vision-check) ([D070](../wiki/decisions.md#d070)).

| Rule | Answer |
| --- | --- |
| V1 | An entity speaks first. On each tick it says which keys mean which action. The brick only answers, when one of those keys is down or was just released ([who does what](#who-does-what)). |
| V2 | The brick compares names of keys and passes on names of actions. It knows no action, entity or game ([the brick](#the-brick)). |
| V3 | A game entity holds the key bindings. The host knows which keys are down, because that describes the keyboard and not the game. The brick remembers nothing ([keys on every tick](#keys-on-every-tick)). |
| V4 | The hero moves herself when an `Action` reaches her. Nothing else changes her values ([who does what](#who-does-what)). |
| V5 | Two changes: `draw` reads what was sent in the latest tick, and a manifest whose control `draw` would never see is rejected. Both serve every brick that draws and know nothing of input ([pictures without a wait](#pictures-without-a-wait)). |
| V6 | A game changes one `use` line and the brick in `game.toml`. Recordings name the capability, so they still play ([the brick](#the-brick)). |
| V7 | One brick crate and two commands, each with its reason, and no new dependency. One test brick is removed ([what is added](#what-is-added)). |
| V8 | A replay sends the same calls in the same ticks and order, and reads no clock or device. Mathematical functions such as `sin` may differ between operating systems ([replay](#replay)). |
| V9 | `replay` prints JSON and writes PNGs. `inspect` shows any tick of a replay ([replay](#replay)). |
| V10 | Bindings sent on every tick follow D069 and were checked against V1 and V3. The key events of the step 06 fixture are rejected, because entities would have to remember held keys ([approaches](#approaches)). |

## Approaches

**Where a key becomes an action.** Jev compared short drafts of these. Ben chose the
brick and accepts its extra tick ([D081](../wiki/decisions.md#d081)).

| Approach | Reviewer | Trade-off |
| --- | --- | --- |
| **The brick maps, with bindings that an entity sends (chosen)** | No conflict | The hero moves one tick after the key |
| Each entity compares raw keys | Conflict: input mapping is a brick (0.91) | No extra tick, but every game writes the mapping again |
| The host maps, with a file of bindings | Two conflicts (0.97 and 0.91) | No extra tick, but bindings live outside entities and saved games |

**How to win the tick back.** Letting entities hear a brick in the same tick conflicts
with D009, D028 and D040. Drawing the newest requests needs no change to a game, so
Ben approved it ([D080](../wiki/decisions.md#d080)).

**What the host reports.**

| Approach | Trade-off |
| --- | --- |
| **Each key that is down, on every tick (chosen)** | Nobody remembers held keys. Changing a binding or loading a saved game while a key is down cannot leave it stuck |
| Only presses and releases | Fewer events, but each entity counts keys per action, and a missed release keeps it walking |

## Who does what

| | Does |
| --- | --- |
| **Host** | Reports each key that is down or just released, and where the pointer is |
| **An entity with the bindings** | Sends `Bind` for each binding on every tick |
| **Input brick** | In `prepare`, compares the keys with the bindings and sends an `Action` for each match. Remembers nothing |
| **Any entity** | Reacts to an `Action` by changing itself |

```rust
game.entity("controls", |kind| {
    kind.at_start(Controls { right: "KeyD".into(), jump: "Space".into() })
        .every_tick(|own: &Controls, me| {
            me.send(Bind { key: own.right.clone(), action: "right".into() });
            me.send(Bind { key: own.jump.clone(), action: "jump".into() });
            Ok(())
        });
});
game.entity("hero", |kind| {
    kind.on(|hero: &mut Hero, action: &Action, _| {
        match action.action.as_str() {
            "right" if action.pressed => hero.x += 1.0,                  // on every tick that it is down
            "jump" if action.pressed && action.changed => hero.rise = 4.0, // once per press
            _ => {}
        }
        Ok(())
    });
});
```

Bindings are ordinary values, so a scene can set them and a saved game keeps them. A
game changes one by sending its entity an event.

## From key to picture

A key goes down before tick 5 opens:

| Tick | What happens |
| --- | --- |
| 5 | The brick reads `Key` and `Bind`, and sends `Action` |
| 6 | The hero reads `Action`, moves, and then asks to be drawn in her new place |
| After 6 | The picture shows her there. Before this step that was after 7 |

The picture still waits for the next refresh of the monitor.

## Pictures without a wait

This is [D080](../wiki/decisions.md#d080), the first PR of this step.

- `Reader` in a `draw` system reads the events that were sent during the latest tick. Before, it read those that arrived for it, which were sent one tick earlier.
- In `prepare`, `simulate`, `react` and in entities nothing changes. An event still arrives on the next tick.
- Two drawings of one tick are still the same, a picture does not depend on earlier drawings, and `draw` still cannot send.
- The picture of tick 6 shows the values that `inspect` returns at tick 6. An entity created in a tick is the exception: it first speaks, and is first drawn, in the next one ([D027](../wiki/decisions.md#d027)). The first picture is at tick 1. A drawing at tick 0 reads what `startup` systems sent.
- **An event that the host sends straight into a tick is no longer seen by `draw`,** because it arrives in that tick and was not sent during it. A command that changes what is drawn goes to an entity, which keeps the value and asks to be drawn. A manifest whose control sends an event that the brick's own `draw` reads is rejected ([D083](../wiki/decisions.md#d083)).

The kernel exchanges the two lists of each event type before `draw` and puts them back
afterwards, also when `draw` fails. Events are not copied. To make both lists the same
type, the file and line stored with each sent event go. Nothing reads them there: the
check for an event of a missing brick uses them earlier.

## The brick

`bricks/input` provides the capability `input` with one system, `map`, in `prepare`.

| Event | Fields | Sent by | Meaning |
| --- | --- | --- | --- |
| `Key` | `key`: string; `pressed`, `changed`: bool | Host | A key or mouse button in this tick |
| `Pointer` | `x`, `y`: f32; `width`, `height`: u64 | Host | The pointer in pixels from the top left of the window, and the size of the window |
| `Bind` | `key`, `action`: string | Entity | This key means this action, in this tick |
| `Action` | `action`: string; `pressed`, `changed`: bool | Brick | An action in this tick |

`pressed` says whether it is down. `changed` says whether that is new in this tick.

| `pressed` | `changed` | Meaning |
| --- | --- | --- |
| true | true | Just went down |
| true | false | Still down |
| false | true | Just went up |

The three controls are `key`, `pointer` and `press-action`. They send `Key`, `Pointer`
and `Action`. With `press-action` an agent uses an action without knowing its key, one
tick sooner. A press for one tick is `pressed` and `changed` in that tick, and only
`changed` in the next. The names `ActionState` and `poll` in the planned manifest are replaced.

**Mapping.** For each action, `map` looks at the keys bound to it. It was down before if
one of them has `pressed` different from `changed`, and is down now if one has
`pressed`. If either holds, the brick sends one `Action`, with `changed` when the two
differ. Therefore:

- Two keys for one action work as one. Holding both and releasing one changes nothing.
- The same binding sent by two entities counts once.
- A key without a binding does nothing.
- Actions leave in the order of their first `Bind`, which the kernel fixes.
- The first `Bind` arrives in tick 2, so a key that goes down in tick 1 gives `pressed` without `changed`.
- After a new binding, a key that is already down gives `pressed` without `changed`, so nobody jumps by surprise. The old action stops without a release.

**Names.** Keys are named by their place on a US keyboard, such as `KeyD`, `ArrowLeft`
and `Space`, so a layout does not move them. Mouse buttons are `MouseLeft`,
`MouseRight`, `MouseMiddle`, `MouseBack` and `MouseForward`. A key or button that has
no name is not reported. A `Bind` or a `Key`
with any other name stops the game with `input.unknown_key`, because an agent would not
notice a key that never works. The brick holds the fixed list of names. A test compares it with
the keys that `eng-platform` reports.

**Pointer.** An entity that wants a place in the picture knows the size of its picture
from its own view, and the event brings the size of the window. The picture is enlarged
by a whole number and centered ([LLD 07](07-render-retro.md#one-picture)). The fixture
game shows the calculation. The pointer reaches an entity in its own tick and the
`Action` of a click one tick later, so an entity that uses both reacts to the action
first. Otherwise the place moves on before the click is read. An action sent with
`press-action` arrives in its own tick, so an agent moves the pointer one tick earlier. The brick does not do it, because it knows no picture.

## Keys on every tick

`eng-platform` already keeps the keys that are down, to release them when the window
loses the focus. `InputCapture` now gives the input of one tick at a time, and the
window calls the host's `turn` once for each tick instead of once for a group of ticks.

1. The pointer comes first, once, if it moved or the window changed size. Only its last place counts, up to the first click. Movement after a click waits for the next tick, and so does a click after that movement, so each click keeps its place ([D084](../wiki/decisions.md#d084)).
2. Then each key that was already down, in the order it went down, then the changes in the order they came.
3. A key changes at most once in a tick. A tap that starts and ends between two ticks is down for one tick and up in the next, so it is never lost.
4. When the window loses the focus, every key goes up.
5. When several ticks run at once to catch up, the changes belong to the first and the others get the keys that are down.

The host sends each one through the control `cap:input/key` or `cap:input/pointer`, for
the tick that opens next. Input then takes the path of every other command
([D045](../wiki/decisions.md#d045)). It gets no path of its own into the kernel.

## Recording

`eng-control` keeps a list of every control call that reached the game since tick 0. One
command writes it down, so a bug can be saved after it happened. In a session the game
must be paused or have failed.

```text
record { "out": "bug.jsonl" }
{"path":"bug.jsonl","ticks":120}
```

```json
{"recording":1,"start":"9f2c..."}
{"from":5,"to":5,"calls":[{"control":"cap:input/key","params":{"changed":true,"key":"KeyD","pressed":true}}]}
{"from":6,"to":40,"calls":[{"control":"cap:input/key","params":{"changed":false,"key":"KeyD","pressed":true}}]}
{"from":41,"to":41,"calls":[{"control":"cap:input/key","params":{"changed":true,"key":"KeyD","pressed":false}}]}
{"end":120,"state":"41b7..."}
```

- One JSON object per line. Ticks in a row with the same calls share a line, and ticks without calls have none. A held key costs one line, a moving mouse about 120 bytes per tick.
- `calls` keep the order in which they reached the game.
- `start` and `state` are SHA-256 fingerprints of every living entity: its ID, its kind and the values that `inspect` shows. A kind that shows no values adds only its ID and kind.
- When the game failed, the last line holds the tick and the code instead, such as `{"end":412,"failed":"runtime.entity_failed"}`. That tick is part of the recording. A failure in `draw` belongs to the tick that was drawn, not the next one.
- Before the first tick, a recording has its header and an end line with `"end":0`. A replay plays zero ticks.
- It records keys and not actions, so a replay also tests the bindings and the brick.
- Version 1 means 60 ticks per second.
- **There is no seed,** because no brick draws random numbers yet. A seed is an entity's value ([D055](../wiki/decisions.md#d055)): the start state holds it, or a control sets it and is recorded.
- A Rust panic ends the process, and its recording is lost.

For a game loaded from a folder or pack, version 1 adds an optional `assets` field to the header ([D098](../wiki/decisions.md#d098)).

```json
{"recording":1,"start":"9f2c...","assets":[{"from":0,"digest":"4be1..."},{"from":4,"digest":"c07a..."}]}
```

The first entry names the revision that built the world. Each later `from` is
the tick that published that revision. A staged revision has no entry.
`record` writes each distinct pack to `<out>.assets/<digest>.pack` before it
replaces the recording. If a write fails, the old recording remains usable.
Move the folder with the recording. Games built in code omit `assets` and
write no packs.

The host keeps up to 1 GiB of files per world and counts shared files once.
If a reload would exceed that limit, it returns `reload.history_full`. Save
the run with `record` before using `reload --restart` to start a new history.
See [LLD 10](10-assets.md#record-and-replay) for how replay uses the packs.

An agent can write a recording by hand and omit `start`, `state` and `assets`.

## Replay

```text
replay { "file": "bug.jsonl", "until"?: 400, "frames"?: [2, 60], "out"?: "shots/" }
{"tick":120,"same_end":true,"frames":[...]}
```

1. Read the whole file and check each line, and each call against the controls of the game.
2. Compare `start` with the game at tick 0.
3. Send each call in its tick, and run to the end. No window, keyboard or clock takes part.
4. Compare the end. `same_end` is `false` when it differs, and `null` when the file does not say how the run ended or the replay stopped earlier.

A different end is a result and not an error, because a fixed bug should end differently.
If the recording ended in a failure and the same code comes back in the same tick, the result has
`"same_end": true` and the error in `failed`. Any other failure is returned as the error
that it is.

- `frames` and `out` go together, and work as in [`capture`](07-render-retro.md#capture).
- `until` stops at that tick. In a session the rest of the calls wait, so `step`, `inspect` and `capture` continue the replay from there. A `ctl` sent then is added to them, to try something else.
- In a session `replay` needs a paused game at tick 0 without queued calls. `pause` and `shutdown` stop it between ticks, except while it takes pictures.
- Recording a replay writes the same file again.
- A failure in `draw` returns only when the replay draws that tick, so ask for it in `frames`.

`replay` compares the end and not every tick. To find the first tick that differs, use
`until` and `inspect`. Step 12 can add more.

Until step 15 the testing suite runs both with its own games, as D068 accepts for
`capture`: `cargo run -p testing-suite -- replay --game walk --file bug.jsonl`, with
`--until`, `--frames` and `--out`, and `-- play --game walk --record bug.jsonl`, which
writes the file when the window closes or the game fails. Stock `eng replay` returns
`replay.no_game`. For the proof that a failure is recorded, `--fail-at N` adds a brick
that fails the run at tick N.

## What is added

| Part | Why it is needed |
| --- | --- |
| `bricks/input` | Without it every game writes its own mapping. Uses `eng-core` and `eng-brick` only |
| `eng-control`, `eng-cli`: `record` and `replay` | An agent cannot repeat a run without them |
| `eng-platform`: input for one tick, and names of keys | Held keys on every tick |
| `eng-core`: `draw` reads the newest events | [Above](#pictures-without-a-wait). No new API |
| `eng-brick`: a check of manifests | Without it a control that `draw` never sees is accepted and does nothing ([D083](../wiki/decisions.md#d083)) |
| Testing suite: the game `walk` | A hero that keys move. `flat` and `deep` keep walking on their own, so their pictures stay |

No new external dependency. SHA-256 and JSON are already in `eng-control`. The test
brick `testing-keys` is removed, because the real brick replaces it.
`checks/architecture.py` has a row for `input`.

## Failures

| Code | When |
| --- | --- |
| `input.unknown_key` | A `Bind` or a `Key` names a key that does not exist. The game stops |
| `record.invalid_args`, `replay.invalid_args` | Arguments are unknown, missing or do not fit together |
| `record.late_start` | The session took over a game that was already past tick 0 |
| `replay.invalid_file` | A line is not valid, ticks do not rise, the last line is missing, or a call does not fit the game. Names the file and line. Nothing has run |
| `replay.different_start` | The game does not start as the recording did. To play it anyway, remove `start` from the first line |
| `replay.already_started` | The game is past tick 0, or calls are queued |
| `replay.no_game` | Stock `eng` has no game to replay in |

Wrong frames return `capture.invalid_frames`, and a file that cannot be read or written
returns `io.failed`. A recording is moved into place when it is whole, so half a file
never replaces a good one.

## Delivery

Each PR starts with its failing tests.

| PR | Contents | Ends with |
| --- | --- | --- |
| 1 | `draw` reads the newest events ([D080](../wiki/decisions.md#d080)) | The pictures of `flat` and `deep`, unchanged but one tick sooner |
| 2 | The `input` brick, input for each tick, the game `walk`, `play` with the keyboard | `walk` played by keys, with pictures |
| 3 | `record` and `replay` in the CLI, JSON-RPC, MCP and `play` | A played game, replayed without a window |

## Proof

Written before the code. Everything but the last runs in CI.

**Pictures**

1. An entity that changes in tick 3 is seen in its new state by the draw after tick 3. Bricks and entities still receive its events in tick 4.
2. Two draws of one tick match. Drawing or not drawing gives the same entities.
3. The pictures of `flat` and `deep` at ticks 1, 59 and 119 are byte for byte those of 2, 60 and 120 before this step.

**Input**

4. Press, hold for three ticks and release give one new press, two held ticks and one release, on the right ticks, with empty ticks before and after.
5. A tap between two ticks gives a press and then a release.
6. Losing the focus releases every key once.
7. Two keys for one action, two entities with one binding, a binding changed while its key is down, and a key without a binding each behave as [described](#the-brick).
8. A key in tick 5 moves the hero in tick 6, and the picture after tick 6 shows it.
9. A wrong key name stops the game with its code. The brick's names match those of the platform.
10. A click finds the right place in the picture at two window sizes.

**Record and replay**

11. A recorded game and its replay have equal entities on every tick, and equal pictures at chosen ticks.
12. Recording a replay gives the same bytes.
13. For each kind of broken line, `replay` names that line and the game is still at tick 0.
14. A game that fails at a tick fails there again. With the fault removed, the replay says `"same_end": false`.
15. `until`, then `step` and `inspect`, gives the state of the recorded game at that tick.
16. The CLI, JSON-RPC and MCP give the same results. Each failure code has a case that returns it and one that does not.
17. On macOS, keys sent to the window of `walk` move the hero, and the file that `play` writes replays with the same end.

Each PR records build time, dependency count and binary size.
