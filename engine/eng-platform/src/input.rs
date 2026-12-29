//! Raw input capture as data. Host input is translated into plain values
//! the caller's injection hook can read without naming winit; nothing is
//! injected automatically. Draining happens strictly between ticks.

use std::collections::BTreeSet;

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

/// A pointer fact. Motion carries `x`/`y` with no button; a button change
/// carries the last known position with `button` and `pressed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPointer {
    pub x: f32,
    pub y: f32,
    pub button: Option<PointerButton>,
    pub pressed: Option<bool>,
}

/// One captured input fact.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawInput {
    Key(RawKey),
    Pointer(RawPointer),
}

/// The capture buffer. Facts land here as the host reports them and leave in
/// capture order, exactly once, when the loop drains between ticks. Tracks
/// currently held keys and pointer buttons so focus loss can release them
/// deterministically on platforms that do not synthesize releases.
pub struct InputCapture {
    pending: Vec<RawInput>,
    cursor: (f32, f32),
    held_keys: BTreeSet<RawKeyCode>,
    held_buttons: BTreeSet<PointerButton>,
}

impl Default for InputCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl InputCapture {
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
            cursor: (0.0, 0.0),
            held_keys: BTreeSet::new(),
            held_buttons: BTreeSet::new(),
        }
    }

    /// Captures a pre-translated input fact (for example from a test pilot).
    /// Duplicate presses for already-held keys or buttons and releases for
    /// keys or buttons that are not currently held are dropped so focus-loss
    /// cleanup, focus-gain synthetic events, and pilot injections always keep
    /// press/release transitions paired.
    pub fn push(&mut self, input: RawInput) {
        match input {
            RawInput::Key(key) => {
                if key.pressed {
                    if !self.held_keys.insert(key.code) {
                        return;
                    }
                } else if !self.held_keys.remove(&key.code) {
                    return;
                }
            }
            RawInput::Pointer(pointer) => {
                if let (Some(button), Some(pressed)) = (pointer.button, pointer.pressed) {
                    if pressed {
                        if !self.held_buttons.insert(button) {
                            return;
                        }
                    } else if !self.held_buttons.remove(&button) {
                        return;
                    }
                }
            }
        }
        self.pending.push(input);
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
        self.cursor = (x as f32, y as f32);
        self.pending.push(RawInput::Pointer(RawPointer {
            x: self.cursor.0,
            y: self.cursor.1,
            button: None,
            pressed: None,
        }));
    }

    /// Captures a pointer button change at the last known position.
    pub fn mouse_input(&mut self, state: ElementState, button: MouseButton) {
        self.push(RawInput::Pointer(RawPointer {
            x: self.cursor.0,
            y: self.cursor.1,
            button: Some(PointerButton::from_winit(button)),
            pressed: Some(state == ElementState::Pressed),
        }));
    }

    /// Releases every held key and pointer button in deterministic order.
    /// Call on focus loss so held inputs never stick across window switches.
    pub fn release_all(&mut self) {
        for code in std::mem::take(&mut self.held_keys) {
            self.pending.push(RawInput::Key(RawKey {
                code,
                pressed: false,
            }));
        }
        for button in std::mem::take(&mut self.held_buttons) {
            self.pending.push(RawInput::Pointer(RawPointer {
                x: self.cursor.0,
                y: self.cursor.1,
                button: Some(button),
                pressed: Some(false),
            }));
        }
    }

    /// Drains every captured fact in capture order, exactly once.
    pub fn drain(&mut self) -> Vec<RawInput> {
        std::mem::take(&mut self.pending)
    }
}
