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

/// What SDL makes of a finger: the pointer pressed, moved and lifted.
fn pointer(kind: SDL_EventType, x: f32, y: f32) {
    let mut ev = SDL_Event::default();
    if kind == SDL_EVENT_MOUSE_MOTION {
        ev.motion.r#type = kind;
        ev.motion.which = SDL_TOUCH_MOUSEID;
        (ev.motion.x, ev.motion.y) = (x, y);
    } else {
        ev.button.r#type = kind;
        ev.button.which = SDL_TOUCH_MOUSEID;
        ev.button.button = SDL_BUTTON_LEFT as u8;
        ev.button.down = kind == SDL_EVENT_MOUSE_BUTTON_DOWN;
        (ev.button.x, ev.button.y) = (x, y);
    }
    push(ev);
}

fn mouse() -> Vec<(i32, i32, i32, i32, i32)> {
    drain()
        .iter()
        .map(|e| (e.kind, e.button, e.down, e.x, e.y))
        .collect()
}

fn rest() {
    std::thread::sleep(std::time::Duration::from_millis(LONG_PRESS_MS + 50));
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

    const PRESS: (i32, i32, i32) = (EV_MOUSE_BUTTON, 1, 1);
    const LIFT: (i32, i32, i32) = (EV_MOUSE_BUTTON, 1, 0);
    let at = |e: (i32, i32, i32), x, y| (e.0, e.1, e.2, x, y);
    let moved = |x, y| (EV_MOUSE_MOVE, 0, 0, x, y);

    // A tap clicks.
    pointer(SDL_EVENT_MOUSE_BUTTON_DOWN, 100.0, 80.0);
    pointer(SDL_EVENT_MOUSE_BUTTON_UP, 100.0, 80.0);
    assert_eq!(mouse(), [at(PRESS, 100, 80), at(LIFT, 100, 80)]);

    // A finger resting and lifted is a right click.
    pointer(SDL_EVENT_MOUSE_BUTTON_DOWN, 100.0, 80.0);
    assert!(mouse().is_empty());
    rest();
    assert!(mouse().is_empty());
    pointer(SDL_EVENT_MOUSE_BUTTON_UP, 100.0, 80.0);
    assert_eq!(
        mouse(),
        [
            (EV_MOUSE_BUTTON, 2, 1, 100, 80),
            (EV_MOUSE_BUTTON, 2, 0, 100, 80)
        ]
    );

    // Moved at once, on the map (the game claims the press): the map's drag, the pointer stays.
    pointer(SDL_EVENT_MOUSE_BUTTON_DOWN, 100.0, 80.0);
    pointer(SDL_EVENT_MOUSE_MOTION, 130.0, 80.0);
    assert_eq!(mouse(), [at(PRESS, 100, 80), moved(130, 80)]);
    assert!(claim());
    pointer(SDL_EVENT_MOUSE_MOTION, 150.0, 90.0);
    pointer(SDL_EVENT_MOUSE_BUTTON_UP, 150.0, 90.0);
    assert_eq!(mouse(), [at(LIFT, 100, 80)]);
    assert!(dragged() && !claimed());
    // Lifted while moving: the map glides on the same way, and comes to rest.
    let first = take_drag();
    assert!(first.0 >= 50 && first.1 >= 10, "{first:?}");
    std::thread::sleep(std::time::Duration::from_millis(30));
    let next = take_drag();
    assert!(next.0 > 0 && next.1 >= 0, "{next:?}");
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        take_drag();
    }
    assert_eq!(take_drag(), (0, 0));

    // Rested, then moved: a frame, nothing for the map to claim.
    pointer(SDL_EVENT_MOUSE_BUTTON_DOWN, 100.0, 80.0);
    assert!(mouse().is_empty());
    rest();
    pointer(SDL_EVENT_MOUSE_MOTION, 150.0, 90.0);
    assert_eq!(mouse(), [at(PRESS, 100, 80), moved(150, 90)]);
    assert!(!claim() && !dragged());
    pointer(SDL_EVENT_MOUSE_BUTTON_UP, 150.0, 90.0);
    assert_eq!(mouse(), [at(LIFT, 150, 90)]);
    assert_eq!(take_drag(), (0, 0));

    // The pen: it hovers, and with its button held the tip draws a frame at once.
    let pen = |kind: SDL_EventType, button: i32, x: f32, y: f32| {
        let mut ev = SDL_Event::default();
        if kind == SDL_EVENT_MOUSE_MOTION {
            ev.motion.r#type = kind;
            ev.motion.which = SDL_PEN_MOUSEID;
            (ev.motion.x, ev.motion.y) = (x, y);
        } else {
            ev.button.r#type = kind;
            ev.button.which = SDL_PEN_MOUSEID;
            ev.button.button = button as u8;
            ev.button.down = kind == SDL_EVENT_MOUSE_BUTTON_DOWN;
            (ev.button.x, ev.button.y) = (x, y);
        }
        push(ev);
    };
    pen(SDL_EVENT_MOUSE_MOTION, 0, 50.0, 60.0);
    assert_eq!(mouse(), [moved(50, 60)]);
    pen(SDL_EVENT_MOUSE_BUTTON_DOWN, SDL_BUTTON_RIGHT, 50.0, 60.0);
    pen(SDL_EVENT_MOUSE_BUTTON_DOWN, SDL_BUTTON_LEFT, 50.0, 60.0);
    assert_eq!(mouse(), [at(PRESS, 50, 60)]);
    assert!(!claim());
    pen(SDL_EVENT_MOUSE_MOTION, 0, 90.0, 99.0);
    pen(SDL_EVENT_MOUSE_BUTTON_UP, SDL_BUTTON_LEFT, 90.0, 99.0);
    pen(SDL_EVENT_MOUSE_BUTTON_UP, SDL_BUTTON_RIGHT, 90.0, 99.0);
    assert_eq!(mouse(), [moved(90, 99), at(LIFT, 90, 99)]);

    // Two fingers dragged to the right move the map with them; three tapped do nothing.
    finger(SDL_EVENT_FINGER_DOWN, 1, 0.3, 0.5);
    finger(SDL_EVENT_FINGER_DOWN, 2, 0.4, 0.5);
    finger(SDL_EVENT_FINGER_MOTION, 1, 0.5, 0.5);
    finger(SDL_EVENT_FINGER_MOTION, 2, 0.6, 0.5);
    assert!(drain().is_empty());
    let (dx, dy) = take_drag();
    assert!(dx > 0 && dy == 0, "{dx} {dy}");
    finger(SDL_EVENT_FINGER_DOWN, 3, 0.5, 0.5);
    for id in 1..=3 {
        finger(SDL_EVENT_FINGER_UP, id, 0.5, 0.5);
    }
    assert!(drain().is_empty());
    assert!(!INPUT.get().menu_wanted);
}
