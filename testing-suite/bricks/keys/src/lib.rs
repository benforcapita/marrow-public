//! The keyboard vocabulary a harness injects. No systems: the brick only
//! declares what a key event is. Device input becomes `Key` events outside
//! the kernel, never inside this crate.

use eng_brick::{ManifestError, NativeBrick, publish};

pub const NAME: &str = "keys";

publish!(
    /// A key press or release, as the device reported it.
    Key { code: u64, pressed: bool }
);

/// The brick with its own `brick.toml`, as a real brick ships.
pub fn brick() -> Result<NativeBrick, ManifestError> {
    Ok(
        NativeBrick::new("keys/brick.toml", include_str!("../brick.toml"), |_| Ok(()))?
            .exports::<Key>(),
    )
}
