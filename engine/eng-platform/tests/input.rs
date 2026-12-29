//! Raw input capture: exact translation, capture order, single drain.

use eng_platform::input::{InputCapture, PointerButton, RawInput, RawKeyCode};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

fn key(code: KeyCode, state: ElementState) -> RawInput {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(code), state);
    capture.drain()[0]
}

#[test]
fn a_key_press_translates_exactly() {
    assert!(matches!(
        key(KeyCode::ArrowLeft, ElementState::Pressed),
        RawInput::Key(raw) if raw.code == RawKeyCode::ArrowLeft && raw.pressed
    ));
}

#[test]
fn a_key_release_translates_exactly() {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(KeyCode::KeyW), ElementState::Pressed);
    let _ = capture.drain();
    capture.key(PhysicalKey::Code(KeyCode::KeyW), ElementState::Released);
    assert!(matches!(
        capture.drain()[0],
        RawInput::Key(raw) if raw.code == RawKeyCode::KeyW && !raw.pressed
    ));
}

#[test]
fn every_key_stays_data() {
    assert!(matches!(
        key(KeyCode::F35, ElementState::Pressed),
        RawInput::Key(raw) if raw.code == RawKeyCode::F35 && raw.pressed
    ));
}

#[test]
fn pointer_motion_translates_exactly() {
    let mut capture = InputCapture::new();
    capture.cursor_moved(120.5, 48.25);
    assert!(matches!(
        capture.drain()[0],
        RawInput::Pointer(raw)
            if (raw.x, raw.y) == (120.5, 48.25) && raw.button.is_none() && raw.pressed.is_none()
    ));
}

#[test]
fn a_pointer_button_carries_the_last_known_position() {
    let mut capture = InputCapture::new();
    capture.cursor_moved(64.0, 18.0);
    capture.mouse_input(ElementState::Pressed, MouseButton::Left);
    capture.mouse_input(ElementState::Released, MouseButton::Left);
    let drained = capture.drain();
    assert_eq!(drained.len(), 3);
    assert!(matches!(
        drained[1],
        RawInput::Pointer(raw)
            if (raw.x, raw.y) == (64.0, 18.0)
                && raw.button == Some(PointerButton::Left)
                && raw.pressed == Some(true)
    ));
    assert!(matches!(
        drained[2],
        RawInput::Pointer(raw)
            if raw.button == Some(PointerButton::Left) && raw.pressed == Some(false)
    ));
}

#[test]
fn drain_order_is_capture_order() {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(KeyCode::ArrowLeft), ElementState::Pressed);
    capture.cursor_moved(1.0, 2.0);
    capture.key(
        PhysicalKey::Code(KeyCode::ArrowLeft),
        ElementState::Released,
    );
    let drained = capture.drain();
    assert_eq!(drained.len(), 3);
    assert!(matches!(drained[0], RawInput::Key(_)));
    assert!(matches!(drained[1], RawInput::Pointer(_)));
    assert!(matches!(drained[2], RawInput::Key(_)));
}

#[test]
fn draining_twice_yields_the_input_once() {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(KeyCode::Space), ElementState::Pressed);
    assert_eq!(capture.drain().len(), 1);
    assert_eq!(capture.drain().len(), 0);
}

#[test]
fn pushed_pilot_input_drains_in_capture_order() {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(KeyCode::ArrowLeft), ElementState::Pressed);
    capture.push(RawInput::Key(eng_platform::input::RawKey {
        code: RawKeyCode::ArrowRight,
        pressed: true,
    }));
    let drained = capture.drain();
    assert_eq!(drained.len(), 2);
    assert!(matches!(
        drained[0],
        RawInput::Key(k) if k.code == RawKeyCode::ArrowLeft && k.pressed
    ));
    assert!(matches!(
        drained[1],
        RawInput::Key(k) if k.code == RawKeyCode::ArrowRight && k.pressed
    ));
    assert!(capture.drain().is_empty());
}

#[test]
fn focus_loss_releases_held_keys_and_buttons() {
    let mut capture = InputCapture::new();
    capture.key(
        PhysicalKey::Code(KeyCode::ArrowRight),
        ElementState::Pressed,
    );
    capture.mouse_input(ElementState::Pressed, MouseButton::Left);
    let _ = capture.drain();

    capture.release_all();
    let drained = capture.drain();
    assert_eq!(drained.len(), 2);
    assert!(matches!(
        drained[0],
        RawInput::Key(k) if k.code == RawKeyCode::ArrowRight && !k.pressed
    ));
    assert!(matches!(
        drained[1],
        RawInput::Pointer(p) if p.button == Some(PointerButton::Left) && p.pressed == Some(false)
    ));
    // Releasing again produces nothing, and a late synthetic release for the
    // already-released key is dropped so the game never sees two releases.
    capture.release_all();
    capture.keyboard_input(
        PhysicalKey::Code(KeyCode::ArrowRight),
        ElementState::Released,
        false,
        true,
    );
    capture.mouse_input(ElementState::Released, MouseButton::Left);
    assert!(capture.drain().is_empty());
}

#[test]
fn key_repeats_and_synthetic_presses_are_filtered() {
    let mut capture = InputCapture::new();
    capture.keyboard_input(
        PhysicalKey::Code(KeyCode::ArrowRight),
        ElementState::Pressed,
        true,
        false,
    );
    capture.keyboard_input(
        PhysicalKey::Code(KeyCode::ArrowLeft),
        ElementState::Pressed,
        false,
        true,
    );
    // An unmatched release for a key that was never pressed is dropped.
    capture.keyboard_input(
        PhysicalKey::Code(KeyCode::ArrowLeft),
        ElementState::Released,
        false,
        true,
    );
    assert!(capture.drain().is_empty());

    // A synthetic release for a key that IS held clears it cleanly once.
    capture.key(PhysicalKey::Code(KeyCode::ArrowLeft), ElementState::Pressed);
    let _ = capture.drain();
    capture.keyboard_input(
        PhysicalKey::Code(KeyCode::ArrowLeft),
        ElementState::Released,
        false,
        true,
    );
    let drained = capture.drain();
    assert_eq!(drained.len(), 1);
    assert!(matches!(
        drained[0],
        RawInput::Key(k) if k.code == RawKeyCode::ArrowLeft && !k.pressed
    ));
}

#[test]
fn duplicate_presses_are_dropped_like_duplicate_releases() {
    let mut capture = InputCapture::new();
    capture.key(PhysicalKey::Code(KeyCode::KeyA), ElementState::Pressed);
    capture.key(PhysicalKey::Code(KeyCode::KeyA), ElementState::Pressed);
    capture.mouse_input(ElementState::Pressed, MouseButton::Left);
    capture.mouse_input(ElementState::Pressed, MouseButton::Left);
    let drained = capture.drain();
    assert_eq!(
        drained.len(),
        2,
        "second press for an already-held key or button must be dropped"
    );
    capture.key(PhysicalKey::Code(KeyCode::KeyA), ElementState::Released);
    capture.key(PhysicalKey::Code(KeyCode::KeyA), ElementState::Released);
    capture.mouse_input(ElementState::Released, MouseButton::Left);
    capture.mouse_input(ElementState::Released, MouseButton::Left);
    let drained = capture.drain();
    assert_eq!(
        drained.len(),
        2,
        "second release for an already-released key or button must be dropped"
    );
}
