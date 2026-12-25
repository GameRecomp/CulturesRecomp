// SPDX-License-Identifier: MIT
//! Gamepad and touch, from SDL events pushed into its queue (no window, no devices).

use super::*;

fn drain() -> Vec<Event> {
    std::iter::from_fn(poll).collect()
}

fn push(mut ev: SDL_Event) {
    // SAFETY: a whole event, copied by SDL.
    assert!(unsafe { SDL_PushEvent(&mut ev) });
}

fn button(b: SDL_GamepadButton, down: bool) {
    let mut ev = SDL_Event::default();
    ev.gbutton.r#type = if down {
        SDL_EVENT_GAMEPAD_BUTTON_DOWN
    } else {
        SDL_EVENT_GAMEPAD_BUTTON_UP
    };
    ev.gbutton.button = b.0 as u8;
    ev.gbutton.down = down;
    push(ev);
}

fn finger(kind: SDL_EventType, id: u64, x: f32, y: f32) {
    let mut ev = SDL_Event::default();
    ev.tfinger.r#type = kind;
    ev.tfinger.touchID = SDL_TouchID(1);
    ev.tfinger.fingerID = SDL_FingerID(id);
    (ev.tfinger.x, ev.tfinger.y) = (x, y);
    push(ev);
}

/// The press SDL makes of a finger.
fn touch_press() {
    let mut ev = SDL_Event::default();
    ev.button.r#type = SDL_EVENT_MOUSE_BUTTON_DOWN;
    ev.button.which = SDL_TOUCH_MOUSEID;
    ev.button.button = SDL_BUTTON_LEFT as u8;
    ev.button.down = true;
    (ev.button.x, ev.button.y) = (100.0, 80.0);
    push(ev);
}

#[test]
fn gamepad_and_gestures() {
    // SAFETY: SDL's start, with drivers that need no display.
    unsafe {
        SDL_SetHint(SDL_HINT_VIDEO_DRIVER, c"dummy".as_ptr());
        assert!(SDL_Init(SDL_INIT_VIDEO | SDL_INIT_EVENTS));
    }
    drain();

    // Buttons: A clicks, B right-clicks, the shoulders turn the wheel, the pad scrolls.
    button(SDL_GAMEPAD_BUTTON_SOUTH, true);
    button(SDL_GAMEPAD_BUTTON_EAST, true);
    button(SDL_GAMEPAD_BUTTON_RIGHT_SHOULDER, true);
    button(SDL_GAMEPAD_BUTTON_DPAD_LEFT, true);
    let got: Vec<_> = drain()
        .iter()
        .map(|e| (e.kind, e.button, e.delta, e.vk, e.down))
        .collect();
    assert_eq!(
        got,
        [
            (EV_MOUSE_BUTTON, 1, 0, 0, 1),
            (EV_MOUSE_BUTTON, 2, 0, 0, 1),
            (EV_WHEEL, 0, 120, 0, 0),
            (EV_KEY, 0, 0, 0x25, 1),
        ]
    );

    // A finger resting is a right click.
    touch_press();
    assert!(drain().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(LONG_PRESS_MS + 50));
    let got: Vec<_> = drain()
        .iter()
        .map(|e| (e.button, e.down, e.x, e.y))
        .collect();
    assert_eq!(got, [(2, 1, 100, 80), (2, 0, 100, 80)]);

    // Two fingers dragged to the right hold the left arrow until they are lifted.
    finger(SDL_EVENT_FINGER_DOWN, 1, 0.3, 0.5);
    finger(SDL_EVENT_FINGER_DOWN, 2, 0.4, 0.5);
    finger(SDL_EVENT_FINGER_MOTION, 1, 0.5, 0.5);
    finger(SDL_EVENT_FINGER_MOTION, 2, 0.6, 0.5);
    let got: Vec<_> = drain().iter().map(|e| (e.vk, e.down)).collect();
    assert_eq!(got, [(0x25, 1)]);
    finger(SDL_EVENT_FINGER_UP, 1, 0.5, 0.5);
    finger(SDL_EVENT_FINGER_UP, 2, 0.6, 0.5);
    let got: Vec<_> = drain().iter().map(|e| (e.vk, e.down)).collect();
    assert_eq!(got, [(0x25, 0)]);
}
