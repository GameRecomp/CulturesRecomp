// SPDX-License-Identifier: MIT
//! DirectInput (version 3 to 7 interfaces, the A variants): the system keyboard and mouse.
//!
//! The devices follow the input the program gets through user32: the keyboard as 256 key
//! states by DirectInput key code (the PC scan code, with 0x80 for the extended keys), the
//! mouse as relative motion, wheel and four buttons. Both give their state (`GetDeviceState`)
//! and, once a buffer size is set, the changes in order (`GetDeviceData`). Other devices
//! (joysticks) are not there.
//!
//! COM objects: a guest block with the vtable and the host object's index.

use crate::api::*;
use crate::host;
use rc_runtime::clock;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

const COM: &str = "DINPUT_COM";

const DI_OK: u32 = 0;
const DI_BUFFEROVERFLOW: u32 = 1;
const DI_NOTATTACHED: u32 = 1;
const DIERR_INVALIDPARAM: u32 = 0x8007_0057;
const DIERR_NOTACQUIRED: u32 = 0x8007_000c;
const DIERR_DEVICENOTREG: u32 = 0x8004_0154;
const DIERR_UNSUPPORTED: u32 = 0x8000_4001;

const DIPROP_BUFFERSIZE: u32 = 1;
const DIGDD_PEEK: u32 = 1;
const EVENTS: u32 = 256;
const OBJECTS: usize = 16;
/// The data fields of GUID_SysKeyboard and GUID_SysMouse.
const GUID_KEYBOARD: u32 = 0x6f1d_2b61;
const GUID_MOUSE: u32 = 0x6f1d_2b60;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    DirectInput,
    Keyboard,
    Mouse,
}

#[derive(Clone, Copy)]
struct Change {
    offset: u32,
    data: u32,
    time: u32,
    sequence: u32,
}

struct Object {
    kind: Kind,
    refs: u32,
    acquired: bool,
    /// Buffered changes the program asked for, 0: none.
    buffer: u32,
    changes: VecDeque<Change>,
    overflow: bool,
}

struct Input {
    /// Index 0 stays empty.
    objects: Vec<Option<Object>>,
    keyboard: [u8; 256],
    mouse: [i32; 3],
    buttons: [u8; 4],
    last: Option<(i32, i32)>,
    sequence: u32,
}

static INPUT: Mutex<Input> = Mutex::new(Input {
    objects: Vec::new(),
    keyboard: [0; 256],
    mouse: [0; 3],
    buttons: [0; 4],
    last: None,
    sequence: 0,
});

fn input() -> MutexGuard<'static, Input> {
    lock(&INPUT)
}

fn vtable(device: bool) -> u32 {
    static TABLES: [OnceLock<u32>; 2] = [OnceLock::new(), OnceLock::new()];
    *TABLES[usize::from(device)].get_or_init(|| {
        if device {
            com_vtable(
                COM,
                "IDirectInputDevice",
                &[
                    "QueryInterface",
                    "AddRef",
                    "Release",
                    "GetCapabilities",
                    "EnumObjects",
                    "GetProperty",
                    "SetProperty",
                    "Acquire",
                    "Unacquire",
                    "GetDeviceState",
                    "GetDeviceData",
                    "SetDataFormat",
                    "SetEventNotification",
                    "SetCooperativeLevel",
                    "GetObjectInfo",
                    "GetDeviceInfo",
                    "RunControlPanel",
                    "Initialize",
                    "CreateEffect",
                    "EnumEffects",
                    "GetEffectInfo",
                    "GetForceFeedbackState",
                    "SendForceFeedbackCommand",
                    "EnumCreatedEffectObjects",
                    "Escape",
                    "Poll",
                    "SendDeviceData",
                    "EnumEffectsInFile",
                    "WriteEffectToFile",
                ],
            )
        } else {
            com_vtable(
                COM,
                "IDirectInput",
                &[
                    "QueryInterface",
                    "AddRef",
                    "Release",
                    "CreateDevice",
                    "EnumDevices",
                    "GetDeviceStatus",
                    "RunControlPanel",
                    "Initialize",
                    "FindDevice",
                    "CreateDeviceEx",
                ],
            )
        }
    })
}

/// A new object and its guest interface.
fn new_object(kind: Kind) -> u32 {
    let table = vtable(kind != Kind::DirectInput);
    let mut s = input();
    if s.objects.is_empty() {
        s.objects.push(None);
    }
    let i = match s.objects.iter().skip(1).position(Option::is_none) {
        Some(i) => i + 1,
        None if s.objects.len() < OBJECTS => {
            s.objects.push(None);
            s.objects.len() - 1
        }
        None => fatal("DirectInput: out of objects"),
    };
    s.objects[i] = Some(Object {
        kind,
        refs: 1,
        acquired: false,
        buffer: 0,
        changes: VecDeque::new(),
        overflow: false,
    });
    let g = vm::heap_alloc(0, 8, false);
    st32(g, table);
    st32(g + 4, i as u32);
    g
}

impl Input {
    fn object(&mut self, this: u32) -> &mut Object {
        let i = if this != 0 { ld32(this + 4) } else { 0 };
        match self.objects.get_mut(i as usize).and_then(Option::as_mut) {
            Some(o) => o,
            None => fatal(&format!("DirectInput: bad this pointer {this:#x}")),
        }
    }

    /// A change for every device of `kind` that buffers.
    fn push(&mut self, kind: Kind, offset: u32, data: u32) {
        let time = clock::ticks_ms() as u32;
        self.sequence += 1;
        let change = Change {
            offset,
            data,
            time,
            sequence: self.sequence,
        };
        for o in self.objects.iter_mut().flatten() {
            if o.kind != kind || o.buffer == 0 || !o.acquired {
                continue;
            }
            if o.changes.len() >= o.buffer as usize {
                o.overflow = true;
            } else {
                o.changes.push_back(change);
            }
        }
    }

    fn event(&mut self, e: &host::Event) {
        match e.kind {
            host::EV_KEY => {
                let dik = (e.scancode & 0x7f) as u32 | if e.extended != 0 { 0x80 } else { 0 };
                if dik == 0 || e.repeat != 0 {
                    return;
                }
                let v = if e.down != 0 { 0x80 } else { 0 };
                if self.keyboard[dik as usize] != v {
                    self.keyboard[dik as usize] = v;
                    self.push(Kind::Keyboard, dik, v.into());
                }
            }
            host::EV_MOUSE_MOVE => {
                if let Some((x, y)) = self.last {
                    let (dx, dy) = (e.x - x, e.y - y);
                    self.mouse[0] += dx;
                    self.mouse[1] += dy;
                    if dx != 0 {
                        self.push(Kind::Mouse, 0, dx as u32);
                    }
                    if dy != 0 {
                        self.push(Kind::Mouse, 4, dy as u32);
                    }
                }
                self.last = Some((e.x, e.y));
            }
            host::EV_MOUSE_BUTTON => {
                let b = match e.button {
                    1 => 0,
                    2 => 1,
                    3 => 2,
                    _ => 3,
                };
                self.buttons[b] = if e.down != 0 { 0x80 } else { 0 };
                let data = self.buttons[b].into();
                self.push(Kind::Mouse, 12 + b as u32, data);
            }
            host::EV_WHEEL => {
                self.mouse[2] += e.delta;
                self.push(Kind::Mouse, 8, e.delta as u32);
            }
            host::EV_FOCUS if e.down == 0 => {
                self.keyboard = [0; 256];
                self.buttons = [0; 4];
            }
            _ => {}
        }
    }
}

unsafe extern "C" fn observe(e: *const host::Event) {
    input().event(&*e);
}

stdcall! {
    fn create(c, _instance, _version, result, _outer) {
        static OBSERVING: AtomicBool = AtomicBool::new(false);
        if !OBSERVING.swap(true, Relaxed) {
            crate::user32::input::add_observer(observe);
        }
        st32(result, new_object(Kind::DirectInput));
        DI_OK
    }
    // Every interface version shares one vtable layout prefix: hand out the same object.
    fn query_interface(c, this, _iid, result) {
        input().object(this).refs += 1;
        st32(result, this);
        DI_OK
    }
    fn add_ref(c, this) {
        let mut s = input();
        let o = s.object(this);
        o.refs += 1;
        o.refs
    }
    fn release(c, this) {
        let mut s = input();
        let o = s.object(this);
        o.refs = o.refs.saturating_sub(1);
        let refs = o.refs;
        if refs == 0 {
            let i = ld32(this + 4) as usize;
            s.objects[i] = None;
        }
        refs
    }
    fn create_device(c, _this, guid, result, _outer) {
        let d1 = ld32(guid);
        let system = ld16(guid + 4) == 0xd5a0 && ld16(guid + 6) == 0x11cf;
        let kind = match d1 {
            GUID_KEYBOARD if system => Kind::Keyboard,
            GUID_MOUSE if system => Kind::Mouse,
            _ => {
                st32(result, 0);
                return DIERR_DEVICENOTREG;
            }
        };
        st32(result, new_object(kind));
        DI_OK
    }
    // The keyboard and mouse are not listed; programs create them by their GUIDs.
    fn enum_devices(c, _this, _kind, _callback, _reference, _flags) { DI_OK }
    fn get_device_status(c, _this, guid) {
        match ld32(guid) {
            GUID_KEYBOARD | GUID_MOUSE => DI_OK,
            _ => DI_NOTATTACHED,
        }
    }
    fn initialize(c, _this, _instance, _version) { DI_OK }

    // DIDEVCAPS: size, flags (attached, emulated), type, axes, buttons, povs.
    fn get_capabilities(c, this, caps) {
        let kind = input().object(this).kind;
        let size = ld32(caps);
        if size > 4 {
            bytes(caps + 4, size as usize - 4).fill(0);
        }
        st32(caps + 4, 0x1 | 0x4);
        if kind == Kind::Keyboard {
            st32(caps + 8, 0x0103); // DIDEVTYPE_KEYBOARD, PCENH
            st32(caps + 16, 128);
        } else {
            st32(caps + 8, 0x0102); // DIDEVTYPE_MOUSE
            st32(caps + 12, 3);
            st32(caps + 16, 4);
        }
        DI_OK
    }
    fn set_property(c, this, property, header) {
        let mut s = input();
        let o = s.object(this);
        if property == DIPROP_BUFFERSIZE {
            o.buffer = ld32(header + 16).min(EVENTS);
            o.changes.clear();
        }
        DI_OK
    }
    fn get_property(c, this, property, header) {
        if property != DIPROP_BUFFERSIZE {
            return DIERR_UNSUPPORTED;
        }
        st32(header + 16, input().object(this).buffer);
        DI_OK
    }
    fn acquire(c, this) {
        let mut s = input();
        let o = s.object(this);
        let (mouse, was) = (o.kind == Kind::Mouse, o.acquired);
        o.acquired = true;
        if mouse && !was {
            s.mouse = [0; 3];
        }
        DI_OK
    }
    fn unacquire(c, this) {
        let mut s = input();
        let o = s.object(this);
        o.acquired = false;
        o.changes.clear();
        DI_OK
    }
    fn get_device_state(c, this, size, data) {
        let mut s = input();
        let o = s.object(this);
        if !o.acquired {
            return DIERR_NOTACQUIRED;
        }
        if o.kind == Kind::Keyboard {
            let n = (size as usize).min(256);
            bytes(data, n).copy_from_slice(&s.keyboard[..n]);
        } else {
            // DIMOUSESTATE (16 bytes) or DIMOUSESTATE2 (20).
            if size < 16 {
                return DIERR_INVALIDPARAM;
            }
            bytes(data, size as usize).fill(0);
            for (i, v) in s.mouse.iter().enumerate() {
                st32(data + 4 * i as u32, *v as u32);
            }
            bytes(data + 12, 4).copy_from_slice(&s.buttons);
            s.mouse = [0; 3];
        }
        DI_OK
    }
    fn get_device_data(c, this, object_size, out, count, flags) {
        let mut s = input();
        let o = s.object(this);
        if !o.acquired {
            return DIERR_NOTACQUIRED;
        }
        let got = (ld32(count) as usize).min(o.changes.len());
        if out != 0 {
            for (i, d) in o.changes.iter().take(got).enumerate() {
                let p = out + i as u32 * object_size;
                for (k, v) in [d.offset, d.data, d.time, d.sequence].into_iter().enumerate() {
                    st32(p + 4 * k as u32, v);
                }
            }
        }
        if flags & DIGDD_PEEK == 0 {
            o.changes.drain(..got);
        }
        st32(count, got as u32);
        if std::mem::take(&mut o.overflow) { DI_BUFFEROVERFLOW } else { DI_OK }
    }
    fn set_data_format(c, _this, _format) { DI_OK }
    fn ok2(c, _this, _a) { DI_OK }
    fn ok3(c, _this, _a, _b) { DI_OK }
    fn poll_device(c, _this) { DI_OK }
}

#[no_mangle]
pub extern "C" fn rc_hle_dinput() {
    register("DINPUT.dll", &[("DirectInputCreateA", create)]);
    register(
        COM,
        &[
            ("IDirectInput::QueryInterface", query_interface),
            ("IDirectInput::AddRef", add_ref),
            ("IDirectInput::Release", release),
            ("IDirectInput::CreateDevice", create_device),
            ("IDirectInput::EnumDevices", enum_devices),
            ("IDirectInput::GetDeviceStatus", get_device_status),
            ("IDirectInput::Initialize", initialize),
            ("IDirectInputDevice::QueryInterface", query_interface),
            ("IDirectInputDevice::AddRef", add_ref),
            ("IDirectInputDevice::Release", release),
            ("IDirectInputDevice::GetCapabilities", get_capabilities),
            ("IDirectInputDevice::GetProperty", get_property),
            ("IDirectInputDevice::SetProperty", set_property),
            ("IDirectInputDevice::Acquire", acquire),
            ("IDirectInputDevice::Unacquire", unacquire),
            ("IDirectInputDevice::GetDeviceState", get_device_state),
            ("IDirectInputDevice::GetDeviceData", get_device_data),
            ("IDirectInputDevice::SetDataFormat", set_data_format),
            ("IDirectInputDevice::SetEventNotification", ok2),
            ("IDirectInputDevice::SetCooperativeLevel", ok3),
            ("IDirectInputDevice::Poll", poll_device),
        ],
    );
}
