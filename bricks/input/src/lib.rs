//! Turns keys into named actions. On each tick a host reports the keys that are
//! down with [`Key`], and an entity says with [`Bind`] which key means which
//! action. The brick answers with an [`Action`]. It knows no game and remembers
//! nothing, so a binding counts only in the tick it is sent for.

mod keys;

use eng_brick::{ManifestError, NativeBrick, publish};
use eng_core::{Brick, Reader, SystemError, Writer};

pub use keys::KEYS;

pub const NAME: &str = "input";

publish!(
    /// A key or mouse button that is down in this tick, or just went up. The host
    /// sends it for each such key on every tick. `changed` says whether `pressed`
    /// is new in this tick.
    Key { key: String, pressed: bool, changed: bool }
);

publish!(
    /// Where the pointer is, in pixels from the top left of the window, and how
    /// large the window is. The host sends it when either changes.
    Pointer { x: f32, y: f32, width: u64, height: u64 }
);

publish!(
    /// This key means this action. An entity sends each of its bindings on every
    /// tick. The names of the keys are in [`KEYS`].
    Bind { key: String, action: String }
);

publish!(
    /// An action whose key is down, or just went up. It comes on every tick while a
    /// key is down. `pressed` and `changed` together mean a new press.
    Action { action: String, pressed: bool, changed: bool }
);

/// The brick with its own `brick.toml`.
pub fn brick() -> Result<NativeBrick, ManifestError> {
    let make = |brick: &mut Brick| {
        brick.prepare("map", map);
        Ok(())
    };
    Ok(
        NativeBrick::new("input/brick.toml", include_str!("../brick.toml"), make)?
            .exports::<Key>()
            .exports::<Pointer>()
            .exports::<Bind>()
            .exports::<Action>()
            .writes::<Key>("key")
            .writes::<Pointer>("pointer")
            .writes::<Action>("press-action"),
    )
}

/// Sends one [`Action`] for each action that has a key which is down or just went
/// up, in the order of their first binding. All keys of an action work as one.
fn map(
    keys: Reader<Key>,
    bindings: Reader<Bind>,
    mut out: Writer<Action>,
) -> Result<(), SystemError> {
    let (keys, bindings) = (keys.read(), bindings.read());
    let sent = keys.iter().map(|key| (&key.key, "sent"));
    let bound = bindings.iter().map(|bind| (&bind.key, "bound"));
    let mut names = sent.chain(bound);
    if let Some((key, what)) = names.find(|(key, _)| KEYS.binary_search(&key.as_str()).is_err()) {
        return Err(SystemError::new(
            "input.unknown_key",
            format!("{key:?} was {what}, but there is no such key."),
            "Use a name from input::KEYS, such as KeyD, ArrowLeft, Space or MouseLeft.",
        ));
    }
    for (at, Bind { action, .. }) in bindings.iter().enumerate() {
        if bindings[..at].iter().any(|bind| bind.action == *action) {
            continue;
        }
        let bound = |key: &&Key| {
            let mut own = bindings.iter().filter(|bind| bind.action == *action);
            own.any(|bind| bind.key == key.key)
        };
        let (mut before, mut now) = (false, false);
        for key in keys.iter().filter(bound) {
            before |= key.pressed != key.changed;
            now |= key.pressed;
        }
        if before || now {
            out.send(Action {
                action: action.clone(),
                pressed: now,
                changed: before != now,
            });
        }
    }
    Ok(())
}
