//! Device input as data. Host input is translated into plain values that the
//! caller can read without naming winit, one tick at a time. Nothing is sent to a
//! game from here.

use winit::event::{ElementState, MouseButton};
use winit::keyboard::PhysicalKey;

macro_rules! define_raw_key_codes {
    ($($variant:ident),+ $(,)?) => {
        /// A physical key, layout-independent: the position on the keyboard, the
        /// identity games bind. Mirrors winit's `KeyCode` one for one so the data
        /// outlives any winit version and serializes without it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum RawKeyCode {
            $($variant,)+
            /// A key the host could not identify.
            Unidentified,
        }

        impl RawKeyCode {
            /// Every key but `Unidentified`.
            pub const ALL: &[Self] = &[$(Self::$variant,)+];

            /// The name that games bind, such as `KeyD`. A key that the host could
            /// not identify has none.
            pub fn name(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => Some(stringify!($variant)),)+
                    Self::Unidentified => None,
                }
            }

            /// Translates a winit physical key. A winit upgrade that removes or
            /// renames a key fails the build here; a key it adds captures as
            /// `Unidentified` instead of crashing.
            pub fn from_winit(key: PhysicalKey) -> Self {
                match key {
                    $(PhysicalKey::Code(winit::keyboard::KeyCode::$variant) => Self::$variant,)+
                    // KeyCode is non-exhaustive: keys a future winit adds map to
                    // Unidentified instead of crashing.
                    PhysicalKey::Unidentified(_) | PhysicalKey::Code(_) => Self::Unidentified,
                }
            }
        }
    };
}

define_raw_key_codes!(
    Backquote,
    Backslash,
    BracketLeft,
    BracketRight,
    Comma,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Equal,
    IntlBackslash,
    IntlRo,
    IntlYen,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Minus,
    Period,
    Quote,
    Semicolon,
    Slash,
    AltLeft,
    AltRight,
    Backspace,
    CapsLock,
    ContextMenu,
    ControlLeft,
    ControlRight,
    Enter,
    SuperLeft,
    SuperRight,
    ShiftLeft,
    ShiftRight,
    Space,
    Tab,
    Convert,
    KanaMode,
    Lang1,
    Lang2,
    Lang3,
    Lang4,
    Lang5,
    NonConvert,
    Delete,
    End,
    Help,
    Home,
    Insert,
    PageDown,
    PageUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    NumLock,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadBackspace,
    NumpadClear,
    NumpadClearEntry,
    NumpadComma,
    NumpadDecimal,
    NumpadDivide,
    NumpadEnter,
    NumpadEqual,
    NumpadHash,
    NumpadMemoryAdd,
    NumpadMemoryClear,
    NumpadMemoryRecall,
    NumpadMemoryStore,
    NumpadMemorySubtract,
    NumpadMultiply,
    NumpadParenLeft,
    NumpadParenRight,
    NumpadStar,
    NumpadSubtract,
    Escape,
    Fn,
    FnLock,
    PrintScreen,
    ScrollLock,
    Pause,
    BrowserBack,
    BrowserFavorites,
    BrowserForward,
    BrowserHome,
    BrowserRefresh,
    BrowserSearch,
    BrowserStop,
    Eject,
    LaunchApp1,
    LaunchApp2,
    LaunchMail,
    MediaPlayPause,
    MediaSelect,
    MediaStop,
    MediaTrackNext,
    MediaTrackPrevious,
    Power,
    Sleep,
    AudioVolumeDown,
    AudioVolumeMute,
    AudioVolumeUp,
    WakeUp,
    Meta,
    Hyper,
    Turbo,
    Abort,
    Resume,
    Suspend,
    Again,
    Copy,
    Cut,
    Find,
    Open,
    Paste,
    Props,
    Select,
    Undo,
    Hiragana,
    Katakana,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    F25,
    F26,
    F27,
    F28,
    F29,
    F30,
    F31,
    F32,
    F33,
    F34,
    F35,
);

/// A keyboard fact: which physical key, and whether it went down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKey {
    pub code: RawKeyCode,
    pub pressed: bool,
}

impl RawKey {
    /// Translates the parts of a winit key event.
    pub fn from_winit(key: PhysicalKey, state: ElementState) -> Self {
        Self {
            code: RawKeyCode::from_winit(key),
            pressed: state == ElementState::Pressed,
        }
    }
}

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointerButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
}

impl PointerButton {
    const NAMED: [(Self, &'static str); 5] = [
        (Self::Left, "MouseLeft"),
        (Self::Right, "MouseRight"),
        (Self::Middle, "MouseMiddle"),
        (Self::Back, "MouseBack"),
        (Self::Forward, "MouseForward"),
    ];

    /// The name that games bind. A button beyond these five has none.
    pub fn name(self) -> Option<&'static str> {
        let named = Self::NAMED.iter().find(|(button, _)| *button == self);
        named.map(|(_, name)| *name)
    }

    /// Translates a winit mouse button.
    pub fn from_winit(button: MouseButton) -> Self {
        match button {
            MouseButton::Left => Self::Left,
            MouseButton::Right => Self::Right,
            MouseButton::Middle => Self::Middle,
            MouseButton::Back => Self::Back,
            MouseButton::Forward => Self::Forward,
            MouseButton::Other(other) => Self::Other(other),
        }
    }
}

/// A pointer fact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawPointer {
    /// In pixels from the top left of the window.
    Moved { x: f32, y: f32 },
    /// A button changed where the pointer was last.
    Button {
        button: PointerButton,
        pressed: bool,
    },
}

/// One captured input fact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawInput {
    Key(RawKey),
    Pointer(RawPointer),
}

/// What the devices say in one tick. The host sends each one to the game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeviceInput {
    /// The pointer moved, or the window around it changed size. Pixels from the
    /// top left of the window.
    Pointer {
        x: f32,
        y: f32,
        width: u32,
        height: u32,
    },
    /// A key or mouse button that is down, or just went up.
    Key {
        key: &'static str,
        pressed: bool,
        /// Whether `pressed` is new in this tick.
        changed: bool,
    },
}

/// The name of every key and mouse button that can be reported.
pub fn key_names() -> impl Iterator<Item = &'static str> {
    let buttons = PointerButton::NAMED.iter().map(|(_, name)| *name);
    RawKeyCode::ALL
        .iter()
        .filter_map(|code| code.name())
        .chain(buttons)
}

/// Something that no tick has reported yet.
#[derive(Clone, Copy)]
enum Waiting {
    Moved(f32, f32),
    Changed(&'static str, bool),
}

/// Turns what the host reports into the input of one tick at a time. It knows
/// which keys are down, so a game can hear of a held key on every tick and
/// losing the focus can release them.
#[derive(Default)]
pub struct InputCapture {
    /// Down according to the host, in the order of their press.
    held: Vec<&'static str>,
    /// In the order that it happened.
    waiting: Vec<Waiting>,
    /// Down according to the last tick, in the order of their press.
    reported: Vec<&'static str>,
    /// Where the pointer was in the last tick that reported it.
    pointer: Option<(f32, f32)>,
    window: (u32, u32),
    window_changed: bool,
}

impl InputCapture {
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures a pre-translated input fact (for example from a test pilot).
    pub fn push(&mut self, input: RawInput) {
        match input {
            RawInput::Key(key) => self.change(key.code.name(), key.pressed),
            RawInput::Pointer(RawPointer::Moved { x, y }) => {
                self.waiting.push(Waiting::Moved(x, y));
            }
            RawInput::Pointer(RawPointer::Button { button, pressed }) => {
                self.change(button.name(), pressed);
            }
        }
    }

    /// A press of a key that is down and a release of one that is up are dropped,
    /// so presses and releases always come in pairs.
    fn change(&mut self, key: Option<&'static str>, pressed: bool) {
        let Some(key) = key.filter(|key| self.held.contains(key) != pressed) else {
            return;
        };
        if pressed {
            self.held.push(key);
        } else {
            self.held.retain(|held| *held != key);
        }
        self.waiting.push(Waiting::Changed(key, pressed));
    }

    /// Captures a keyboard fact (non-repeat, non-synthetic).
    pub fn key(&mut self, key: PhysicalKey, state: ElementState) {
        self.keyboard_input(key, state, false, false);
    }

    /// Captures a host keyboard event, dropping OS key repeats and synthetic
    /// presses (such as keys already held when a window gains focus).
    pub fn keyboard_input(
        &mut self,
        key: PhysicalKey,
        state: ElementState,
        repeat: bool,
        is_synthetic: bool,
    ) {
        if repeat || (is_synthetic && state == ElementState::Pressed) {
            return;
        }
        self.push(RawInput::Key(RawKey::from_winit(key, state)));
    }

    /// Captures pointer motion.
    pub fn cursor_moved(&mut self, x: f64, y: f64) {
        self.push(RawInput::Pointer(RawPointer::Moved {
            x: x as f32,
            y: y as f32,
        }));
    }

    /// Captures a pointer button change.
    pub fn mouse_input(&mut self, state: ElementState, button: MouseButton) {
        self.push(RawInput::Pointer(RawPointer::Button {
            button: PointerButton::from_winit(button),
            pressed: state == ElementState::Pressed,
        }));
    }

    /// Captures the size of the window. The same place in a window of another
    /// size is another place in the picture, so the pointer is reported again.
    pub fn resized(&mut self, width: u32, height: u32) {
        self.window_changed |= self.window != (width, height);
        self.window = (width, height);
    }

    /// Releases every key and button that is down, in the order of their press.
    /// Call on focus loss so held inputs never stick across window switches.
    pub fn release_all(&mut self) {
        let released = std::mem::take(&mut self.held);
        self.waiting
            .extend(released.into_iter().map(|key| Waiting::Changed(key, false)));
    }

    /// Plays the ticks that are due, each with its own input, up to the first that
    /// fails.
    pub fn each_tick<E>(
        &mut self,
        ticks: u32,
        mut turn: impl FnMut(&[DeviceInput]) -> Result<(), E>,
    ) -> Result<(), E> {
        (0..ticks).try_for_each(|_| turn(&self.tick()))
    }

    /// The input of the next tick: the pointer, then the keys that were down
    /// already, then the changes. A key changes at most once in a tick and its next
    /// change waits, so that a quick tap is never lost. Movement after a click waits
    /// too, and so does a click after that, so that each click keeps its place.
    pub fn tick(&mut self) -> Vec<DeviceInput> {
        let is_button = |key| PointerButton::NAMED.iter().any(|(_, name)| *name == key);
        let mut changes: Vec<(&'static str, bool)> = Vec::new();
        let (mut place, mut clicked, mut movement_waits) = (None, false, false);
        self.waiting.retain(|happened| match *happened {
            Waiting::Moved(x, y) => {
                movement_waits |= clicked;
                if !movement_waits {
                    place = Some((x, y));
                }
                movement_waits
            }
            Waiting::Changed(key, pressed) => {
                let waits = changes.iter().any(|(changed, _)| *changed == key)
                    || is_button(key) && movement_waits;
                if !waits {
                    changes.push((key, pressed));
                    clicked |= is_button(key);
                }
                waits
            }
        });
        self.reported
            .retain(|key| changes.iter().all(|(changed, _)| changed != key));
        let mut inputs = Vec::new();
        let resized = std::mem::take(&mut self.window_changed);
        let moved = place.is_some();
        self.pointer = place.or(self.pointer);
        if (moved || resized)
            && let Some((x, y)) = self.pointer
        {
            let (width, height) = self.window;
            inputs.push(DeviceInput::Pointer {
                x,
                y,
                width,
                height,
            });
        }
        let key = |key, pressed, changed| DeviceInput::Key {
            key,
            pressed,
            changed,
        };
        inputs.extend(self.reported.iter().map(|held| key(held, true, false)));
        inputs.extend(changes.iter().map(|(name, down)| key(name, *down, true)));
        let pressed = changes.iter().filter(|(_, down)| *down);
        self.reported.extend(pressed.map(|(name, _)| *name));
        inputs
    }
}
