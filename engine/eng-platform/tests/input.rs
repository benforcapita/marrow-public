//! Raw input capture: exact translation, and the input of one tick at a time.

use eng_platform::input::{
    DeviceInput, InputCapture, PointerButton, RawInput, RawKey, RawKeyCode, RawPointer, key_names,
};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

const DOWN: ElementState = ElementState::Pressed;
const UP: ElementState = ElementState::Released;

/// A tick as text: `KeyD+` went down, `KeyD=` is still down and `KeyD-` went up.
fn tick(capture: &mut InputCapture) -> String {
    let words = capture.tick().into_iter().map(|input| match input {
        DeviceInput::Pointer {
            x,
            y,
            width,
            height,
        } => format!("Pointer({x} {y} {width}x{height})"),
        DeviceInput::Key {
            key,
            pressed,
            changed,
        } => {
            let sign = match (pressed, changed) {
                (true, true) => '+',
                (true, false) => '=',
                (false, true) => '-',
                (false, false) => '?',
            };
            format!("{key}{sign}")
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

fn ticks<const N: usize>(capture: &mut InputCapture) -> [String; N] {
    std::array::from_fn(|_| tick(capture))
}

fn key(capture: &mut InputCapture, code: KeyCode, state: ElementState) {
    capture.key(PhysicalKey::Code(code), state);
}

#[test]
fn a_held_key_is_reported_on_every_tick() {
    let mut capture = InputCapture::new();
    assert_eq!(tick(&mut capture), "");
    key(&mut capture, KeyCode::KeyD, DOWN);
    assert_eq!(ticks(&mut capture), ["KeyD+", "KeyD=", "KeyD="]);
    key(&mut capture, KeyCode::KeyD, UP);
    assert_eq!(ticks(&mut capture), ["KeyD-", ""]);
}

#[test]
fn a_tap_between_two_ticks_is_not_lost() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    key(&mut capture, KeyCode::KeyD, UP);
    assert_eq!(ticks(&mut capture), ["KeyD+", "KeyD-", ""]);
}

#[test]
fn a_double_tap_keeps_both_presses() {
    let mut capture = InputCapture::new();
    for state in [DOWN, UP, DOWN, UP] {
        key(&mut capture, KeyCode::KeyD, state);
    }
    assert_eq!(
        ticks(&mut capture),
        ["KeyD+", "KeyD-", "KeyD+", "KeyD-", ""]
    );
}

#[test]
fn held_keys_come_before_changes_and_both_keep_their_order() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    key(&mut capture, KeyCode::KeyA, DOWN);
    assert_eq!(ticks(&mut capture), ["KeyD+ KeyA+", "KeyD= KeyA="]);
    key(&mut capture, KeyCode::KeyS, DOWN);
    key(&mut capture, KeyCode::KeyD, UP);
    assert_eq!(ticks(&mut capture), ["KeyA= KeyS+ KeyD-", "KeyA= KeyS="]);
}

#[test]
fn a_waiting_change_does_not_hold_back_another_key() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    key(&mut capture, KeyCode::KeyD, UP);
    key(&mut capture, KeyCode::KeyA, DOWN);
    assert_eq!(ticks(&mut capture), ["KeyD+ KeyA+", "KeyA= KeyD-", "KeyA="]);
}

#[test]
fn mouse_buttons_are_keys_with_names() {
    let mut capture = InputCapture::new();
    for button in [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
    ] {
        capture.mouse_input(DOWN, button);
    }
    assert_eq!(
        tick(&mut capture),
        "MouseLeft+ MouseRight+ MouseMiddle+ MouseBack+ MouseForward+"
    );
    capture.mouse_input(UP, MouseButton::Right);
    assert_eq!(
        tick(&mut capture),
        "MouseLeft= MouseMiddle= MouseBack= MouseForward= MouseRight-"
    );
}

#[test]
fn only_the_last_place_of_the_pointer_counts_and_it_comes_first() {
    let mut capture = InputCapture::new();
    capture.resized(640, 360);
    key(&mut capture, KeyCode::KeyD, DOWN);
    capture.cursor_moved(1.0, 1.0);
    capture.cursor_moved(7.5, 9.0);
    assert_eq!(
        ticks(&mut capture),
        ["Pointer(7.5 9 640x360) KeyD+", "KeyD="]
    );
}

#[test]
fn a_click_keeps_its_place_and_later_movement_waits() {
    let mut capture = InputCapture::new();
    capture.resized(640, 360);
    capture.cursor_moved(1.0, 1.0);
    capture.cursor_moved(10.0, 10.0);
    capture.mouse_input(DOWN, MouseButton::Left);
    capture.cursor_moved(50.0, 10.0);
    // A key does not depend on the pointer, so it does not wait.
    key(&mut capture, KeyCode::KeyD, DOWN);
    capture.cursor_moved(90.0, 10.0);
    assert_eq!(
        ticks(&mut capture),
        [
            "Pointer(10 10 640x360) MouseLeft+ KeyD+",
            "Pointer(90 10 640x360) MouseLeft= KeyD=",
            "MouseLeft= KeyD=",
        ]
    );
}

#[test]
fn a_drag_within_one_tick_starts_and_ends_in_its_places() {
    let mut capture = InputCapture::new();
    capture.resized(640, 360);
    capture.cursor_moved(10.0, 10.0);
    capture.mouse_input(DOWN, MouseButton::Left);
    capture.cursor_moved(50.0, 10.0);
    capture.mouse_input(UP, MouseButton::Left);
    capture.cursor_moved(90.0, 10.0);
    assert_eq!(
        ticks(&mut capture),
        [
            "Pointer(10 10 640x360) MouseLeft+",
            "Pointer(50 10 640x360) MouseLeft-",
            "Pointer(90 10 640x360)",
            "",
        ]
    );
}

#[test]
fn two_buttons_in_two_places_take_two_ticks() {
    let mut capture = InputCapture::new();
    capture.resized(640, 360);
    capture.cursor_moved(10.0, 10.0);
    capture.mouse_input(DOWN, MouseButton::Left);
    capture.mouse_input(DOWN, MouseButton::Middle);
    capture.cursor_moved(50.0, 10.0);
    capture.mouse_input(DOWN, MouseButton::Right);
    assert_eq!(
        ticks(&mut capture),
        [
            "Pointer(10 10 640x360) MouseLeft+ MouseMiddle+",
            "Pointer(50 10 640x360) MouseLeft= MouseMiddle= MouseRight+",
        ]
    );
}

#[test]
fn another_window_size_reports_the_pointer_again() {
    let mut capture = InputCapture::new();
    capture.resized(640, 360);
    assert_eq!(tick(&mut capture), "", "nobody has seen the pointer yet");
    capture.cursor_moved(7.0, 9.0);
    let _ = capture.tick();
    capture.resized(320, 180);
    capture.resized(320, 180);
    assert_eq!(ticks(&mut capture), ["Pointer(7 9 320x180)", ""]);
    capture.resized(320, 180);
    assert_eq!(tick(&mut capture), "", "the size is the same");
}

#[test]
fn losing_the_focus_releases_every_key_once() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    capture.mouse_input(DOWN, MouseButton::Left);
    assert_eq!(tick(&mut capture), "KeyD+ MouseLeft+");
    capture.release_all();
    capture.release_all();
    // A release that the system still sends is dropped.
    capture.keyboard_input(PhysicalKey::Code(KeyCode::KeyD), UP, false, true);
    capture.mouse_input(UP, MouseButton::Left);
    assert_eq!(ticks(&mut capture), ["KeyD- MouseLeft-", ""]);
}

#[test]
fn losing_the_focus_right_after_a_press_keeps_the_press() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    capture.release_all();
    assert_eq!(ticks(&mut capture), ["KeyD+", "KeyD-", ""]);
}

#[test]
fn repeats_and_synthetic_presses_are_filtered() {
    let mut capture = InputCapture::new();
    let right = PhysicalKey::Code(KeyCode::ArrowRight);
    let left = PhysicalKey::Code(KeyCode::ArrowLeft);
    capture.keyboard_input(right, DOWN, true, false);
    capture.keyboard_input(left, DOWN, false, true);
    // A release of a key that never went down is dropped.
    capture.keyboard_input(left, UP, false, true);
    assert_eq!(tick(&mut capture), "");
    // A synthetic release of a key that is down counts.
    capture.key(left, DOWN);
    assert_eq!(tick(&mut capture), "ArrowLeft+");
    capture.keyboard_input(left, UP, false, true);
    assert_eq!(ticks(&mut capture), ["ArrowLeft-", ""]);
}

#[test]
fn a_second_press_or_release_is_dropped() {
    let mut capture = InputCapture::new();
    for state in [DOWN, DOWN, UP, UP] {
        key(&mut capture, KeyCode::KeyA, state);
        capture.mouse_input(state, MouseButton::Left);
    }
    assert_eq!(
        ticks(&mut capture),
        ["KeyA+ MouseLeft+", "KeyA- MouseLeft-", ""]
    );
}

#[test]
fn a_change_counts_once_when_several_ticks_are_due() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::KeyD, DOWN);
    let mut seen = Vec::new();
    let played: Result<(), ()> = capture.each_tick(3, |inputs| {
        seen.push(inputs.to_vec());
        Ok(())
    });
    let held = |changed| {
        vec![DeviceInput::Key {
            key: "KeyD",
            pressed: true,
            changed,
        }]
    };
    assert_eq!(
        (played, seen),
        (Ok(()), vec![held(true), held(false), held(false)])
    );
}

#[test]
fn a_tick_that_fails_is_the_last_one() {
    let mut ticks = 0;
    let failed = InputCapture::new().each_tick(3, |_| {
        ticks += 1;
        if ticks == 2 { Err("stopped") } else { Ok(()) }
    });
    assert_eq!((failed, ticks), (Err("stopped"), 2));
}

#[test]
fn a_key_without_a_name_is_left_out() {
    let mut capture = InputCapture::new();
    let unknown = winit::keyboard::NativeKeyCode::Unidentified;
    capture.key(PhysicalKey::Unidentified(unknown), DOWN);
    capture.mouse_input(DOWN, MouseButton::Other(9));
    assert_eq!(tick(&mut capture), "");
}

#[test]
fn scripted_input_counts_like_the_real_one() {
    let mut capture = InputCapture::new();
    key(&mut capture, KeyCode::ArrowLeft, DOWN);
    capture.push(RawInput::Key(RawKey {
        code: RawKeyCode::ArrowRight,
        pressed: true,
    }));
    capture.push(RawInput::Pointer(RawPointer::Moved { x: 3.0, y: 4.0 }));
    capture.push(RawInput::Pointer(RawPointer::Button {
        button: PointerButton::Left,
        pressed: true,
    }));
    assert_eq!(
        tick(&mut capture),
        "Pointer(3 4 0x0) ArrowLeft+ ArrowRight+ MouseLeft+"
    );
}

#[test]
fn every_key_has_one_name() {
    let names: Vec<_> = key_names().collect();
    for name in [
        "KeyD",
        "Space",
        "ArrowUp",
        "F35",
        "MouseLeft",
        "MouseForward",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    assert!(!names.contains(&"Unidentified"));
    let mut once = names.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), names.len());
}
