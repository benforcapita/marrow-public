# Marrow engine

Marrow is an agent-first game engine written in Rust. The mission, in Ben's words: "The lightest engine possible, that can be infinitely extendable. You can build the bones of the game on top of the Marrow, and then you let people build systems on top of that."

Marrow works like an operating system: a small kernel that knows no game features, and swappable, reusable systems ("bricks") on top of it, such as a renderer, input, collision or a 2D jumping system. Bricks can be exported and added to other games by name. There is no editor: agents drive the engine through a CLI and a live JSON-RPC/MCP server, with headless runs, frame capture and a graph view of the systems a game uses. The first renderer targets light retro graphics: 2D, 2.5D side-scrollers and PS1/PS2-style low-poly 3D.

[Development wiki](docs/README.md) | [Decision log](docs/wiki/decisions.md) | [MVP build checklist](docs/TASKS.md)

Sister project: narrow-lang, the home of Narrow: an optional Rust framework with Marrow's guidelines and guardrails built in.

## The rule everything follows

**Bricks and entities never touch each other. They meet only through events.**

- A **brick** sends events. It cannot see, change or create an entity, and it has no memory.
- An **entity** subscribes to events and changes its own values, nothing else. All state in a game lives in its entities.
- The **runtime** creates and removes entities.

```rust
// The brick says what happened.
brick.simulate("compare", |mut out: Writer<Hit>| { out.send(Hit { enemy }); Ok(()) });

// The entity decides what that means for itself.
game.entity("enemy", |kind| {
    kind.uses("collision").on(|enemy: &mut Enemy, hit: &Hit, me| {
        enemy.health -= 1;
        Ok(())
    });
});
```

Code that breaks the rule does not compile. See [how the kernel works](docs/wiki/kernel.md).

## Run the kernel

The first runnable milestone advances an empty world without a window or GPU.
It runs fixed simulation ticks, not real-time waits. From the repository root:

```sh
source checks/env.sh
cargo run -q -p eng-cli -- run --headless --frames 120
```

Expected stdout: `{"frames":120}`. At 60 ticks per second this is
two seconds of simulation. Live control, game
loading, rendering and export are later milestones.

## Development checks

Use Python 3.11+, rustup on `PATH` and a native C toolchain. From the repository root:

```sh
bash checks/bootstrap.sh  # install pinned toolchains and project-local Dylint tools
source checks/env.sh      # enable direct cargo commands in this shell
bash checks/verify.sh     # run the same checks as CI
```

On Linux without a GPU, install the software Vulkan driver first and select it:

```sh
sudo apt-get update
sudo apt-get install -y mesa-vulkan-drivers libvulkan1
export VK_DRIVER_FILES=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json | head -n 1)
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-$(mktemp -d)}  # unset in containers; the driver then prints errors that fail tests
```

Only on Ubuntu 22.04, whose driver can crash when tests draw in parallel:

```sh
export RUST_TEST_THREADS=1
```

The first run builds the lint driver. The stable workspace contains only
runtime code; `lints/` uses a separate nightly toolchain. See the
[Rust guardrails](docs/rust-guardrails.md) for the failure workflow.

## License

[MIT](LICENSE)
