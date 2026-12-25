// SPDX-License-Identifier: MIT
//! The limits and comforts of `rc_platform::tweaks` in the games on the Cultures 2 engine. The
//! code is not changed for them: at a point the value a game is about to use, or the flags a
//! jump is about to read, are exchanged, so that every one can be left off.
//!
//! What they do is what Basssiiie's cultures-saga-patches do for the Saga (with Siguza, Mikulus
//! and Tyrannica); the places were found again in each build (`tweaks_table`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rc_hle::user32::input::key_state;
use rc_platform::tweaks::{self, Tweaks};
use rc_runtime::cpu::{Cpu, EBP, ECX, EDI, ESP};
use rc_runtime::{dispatch, imports, mem, vm};

use super::tweaks_table::{KEYS, POINTS};

#[derive(Clone, Copy)]
pub enum L {
    Humans,
    Houses,
    Animals,
    Objects,
    Pathfinders,
    Missions,
    Tributes,
}

/// Where the value of the instruction before the point has gone.
#[derive(Clone, Copy)]
pub enum T {
    Reg(usize),
    Stack(u32),
    Frame(i32),
}

#[derive(Clone, Copy)]
pub enum Action {
    /// A table's size: `entries * per + extra`, of at least `default` entries.
    Limit {
        limit: L,
        to: T,
        per: u32,
        extra: u32,
        default: u32,
    },
    /// Before a loop's counter is set, and at the loop's head behind it: the first time only.
    Arm,
    Counter {
        limit: L,
        to: T,
        per: u32,
        extra: u32,
        default: u32,
    },
    /// The jump of "are two path searches running?".
    Searches,
    /// About to read a saved table: `edi` bytes of the chunk `ecx` to the address in this
    /// register. A game saved with other limits holds more or less.
    Chunk(usize),
    /// Behind that read.
    ChunkDone(usize),
    /// The jump that ends the walk over the tributes.
    Tributes {
        default: u32,
    },
    Walls,
    /// The table of how far adults, children and scouts see.
    Exploration(u32),
    SpeedBoost,
    /// A filter button: the filters before it cleared them, and after it switched its own on.
    FilterKeep(u32),
    FilterToggle {
        flags: u32,
        button: u32,
    },
    /// Around one of the assistant's caps on what was asked for, which is in this register.
    CapKeep(usize),
    CapApply(usize),
    Period {
        to: T,
        value: u32,
    },
    AnyTribe,
    InputMax,
    ByTen,
    Shortcuts,
    /// Fixes of multiplayer, always on: a message's delivery flags (`edi`) are set to
    /// "guaranteed, high priority".
    Guaranteed,
    /// The thread that sends a map or a saved game looks for work without pause: rest, by the
    /// `Sleep` at this place of the import table.
    Breathe(u32),
}

/// What a build's keys need: the point in its key handling, its managers and its functions.
pub struct Keys {
    pub hook: u32,
    pub input: u32,
    pub player: u32,
    pub array: u32,
    pub count: u32,
    pub stride: u32,
    pub selected: u32,
    pub select: u32,
    pub select_add: u32,
    pub unselect: u32,
    pub soldier: u32,
    pub female: u32,
    pub adult: u32,
}

const VK_CONTROL: u32 = 0x11;

fn down(vk: u32) -> bool {
    key_state(vk) & 0x80 != 0
}

unsafe fn put(c: &mut Cpu, to: T, value: u32) {
    match to {
        T::Reg(r) => c.r[r] = value,
        T::Stack(off) => mem::st32(c.r[ESP] + off, value),
        T::Frame(off) => mem::st32(c.r[EBP].wrapping_add_signed(off), value),
    }
}

fn entries(t: &Tweaks, limit: L, default: u32) -> u32 {
    let chosen = match limit {
        L::Humans => t.humans,
        L::Houses => t.houses,
        L::Animals => t.animals,
        L::Objects => t.objects,
        L::Pathfinders => t.pathfinders,
        L::Missions => t.missions,
        L::Tributes => t.tributes,
    };
    chosen.max(default)
}

unsafe extern "C" fn run(cpu: *mut Cpu) {
    let c = &mut *cpu;
    let Ok(at) = POINTS.binary_search_by_key(&c.eip, |p| p.0) else {
        return;
    };
    let t = tweaks::active();
    match POINTS[at].1 {
        Action::Limit {
            limit,
            to,
            per,
            extra,
            default,
        } => put(c, to, entries(&t, limit, default) * per + extra),
        Action::Arm => ARMED.store(true, Relaxed),
        Action::Counter {
            limit,
            to,
            per,
            extra,
            default,
        } => {
            if ARMED.swap(false, Relaxed) {
                put(c, to, entries(&t, limit, default) * per + extra);
            }
        }
        Action::Searches => {
            if t.searches > 2 {
                c.zf = u8::from(c.r[ECX] >= t.searches);
            }
        }
        Action::Chunk(to) => {
            let (room, held) = (c.r[EDI], mem::ld32(c.r[ECX] + 0x14));
            if held <= room {
                // Less than the table takes: the rest of it stays empty.
                c.r[EDI] = held;
            } else {
                // More: the game reads on from where this ends, so read it all, elsewhere.
                let all = vm::heap_alloc(0, held, false);
                if all != 0 {
                    *aside() = Some((c.r[to], all, room));
                    (c.r[to], c.r[EDI]) = (all, held);
                }
            }
        }
        Action::ChunkDone(to) => {
            if let Some((table, all, room)) = aside().take() {
                mem::slice(table, room as usize).copy_from_slice(mem::slice(all, room as usize));
                c.r[to] = table;
                vm::heap_free(all);
            }
        }
        Action::Tributes { default } => {
            c.cf = u8::from(c.r[rc_runtime::cpu::EDX] < entries(&t, L::Tributes, default));
        }
        Action::Walls => {
            if t.walls {
                c.zf = 1;
            }
        }
        Action::Exploration(table) => {
            if t.exploration {
                for (i, range) in [18, 8, 25].into_iter().enumerate() {
                    mem::st32(table + 4 * i as u32, range);
                }
            }
        }
        Action::SpeedBoost => {
            if t.even_speed {
                c.zf = 0;
            }
        }
        Action::FilterKeep(flags) => {
            if t.list_filters {
                let mut kept = [0; 16];
                for (i, k) in kept.iter_mut().enumerate() {
                    *k = mem::ld8(flags + i as u32);
                }
                *filters() = Some(kept);
            }
        }
        Action::FilterToggle { flags, button } => {
            // Only behind a button's own `FilterKeep`: the last button's code runs on into the
            // end all of them jump to.
            let Some(kept) = filters().take() else {
                return;
            };
            // The first six filter by kind: one at a time, as the game has it. The others
            // narrow the list further and add up.
            if button >= 6 {
                for (i, k) in kept.iter().enumerate() {
                    mem::st8(flags + i as u32, *k);
                }
            }
            mem::st8(flags + button, u8::from(kept[button as usize] == 0));
        }
        Action::CapKeep(r) => {
            if t.assistant_max != 0 {
                ASKED.store(c.r[r], Relaxed);
                c.r[r] = 0;
            }
        }
        Action::CapApply(r) => {
            if t.assistant_max != 0 {
                c.r[r] = (ASKED.load(Relaxed) as i32).min(t.assistant_max as i32) as u32;
            }
        }
        Action::Period { to, value } => {
            if t.assistant_fast {
                put(c, to, value);
            }
        }
        Action::AnyTribe => {
            if t.assistant_any_tribe {
                c.zf = 1;
            }
        }
        Action::InputMax => {
            if t.assistant_max != 0 {
                mem::st32(c.r[ESP], t.assistant_max);
            }
        }
        Action::ByTen => {
            // The command being sent: its number, and by how much (-1 or 1) to change.
            let (command, delta) = (c.r[EBP] - 0x14, c.r[EBP] - 0xc);
            let by = mem::ld32(delta) as i32;
            if t.assistant_tens && down(VK_CONTROL) && mem::ld8(command) == 0x85 && by.abs() == 1 {
                mem::st32(delta, (by * 10) as u32);
            }
        }
        Action::Guaranteed => c.r[EDI] = 0x88,
        Action::Breathe(sleep) => {
            // The point is before a call: leave the registers as they were.
            let (registers, eip) = (c.r, c.eip);
            let f = mem::ld32(sleep);
            imports::call_guest(cpu, f, &[15]);
            ((*cpu).r, (*cpu).eip) = (registers, eip);
        }
        Action::Shortcuts => {
            if t.shortcuts && !down(VK_CONTROL) {
                shortcut(cpu);
            }
        }
    }
}

/// The table being read, the buffer the chunk goes to and the room in the table.
fn aside() -> std::sync::MutexGuard<'static, Option<(u32, u32, u32)>> {
    static ASIDE: Mutex<Option<(u32, u32, u32)>> = Mutex::new(None);
    ASIDE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The filters as they were before a button's code cleared them.
fn filters() -> std::sync::MutexGuard<'static, Option<[u8; 16]>> {
    static KEPT: Mutex<Option<[u8; 16]>> = Mutex::new(None);
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}
static ASKED: AtomicU32 = AtomicU32::new(0);
/// A loop counter has just been set.
static ARMED: AtomicBool = AtomicBool::new(false);

/// Who a key is about.
#[derive(Clone, Copy)]
enum Who {
    /// The game's job number: 6 a civilian, 0x1b a scout.
    Job(u32),
    Soldiers,
    /// Grown women with neither husband nor house, not already looking for one.
    Women,
}

struct Game<'a> {
    c: *mut Cpu,
    keys: &'a Keys,
}

impl Game<'_> {
    unsafe fn call(&self, this: u32, f: u32, args: &[u32]) -> u32 {
        (*self.c).r[ECX] = this;
        imports::call_guest(self.c, f, args)
    }

    unsafe fn input(&self) -> u32 {
        mem::ld32(self.keys.input)
    }

    unsafe fn people(&self) -> u32 {
        mem::ld32(mem::ld32(self.keys.count) + 4)
    }

    /// The person in place `i`, if they are `who` and the player's own.
    unsafe fn is(&self, i: u32, who: Who) -> bool {
        let k = self.keys;
        let person = mem::ld32(k.array) + i * k.stride;
        if mem::ld8(person) == 0 || mem::ld32(person + 0x10) != mem::ld32(mem::ld32(k.player)) {
            return false;
        }
        let answers = |f| self.call(person, f, &[]) & 0xff != 0;
        match who {
            Who::Job(job) => mem::ld32(person + 0x18) == job,
            Who::Soldiers => answers(k.soldier),
            Who::Women => {
                answers(k.female)
                    && answers(k.adult)
                    && mem::ld32(person + 0xb20) == u32::MAX
                    && mem::ld32(person + 0x368) != 5
                    && mem::ld32(person + 0xb28) == u32::MAX
            }
        }
    }

    /// Select the next one after the one selected.
    unsafe fn next(&self, who: Who) {
        let n = self.people();
        let selected = self.call(self.input(), self.keys.selected, &[]);
        let start = selected.wrapping_add(1);
        for step in 0..n {
            let i = (start.wrapping_add(step)) % n;
            if self.is(i, who) {
                self.call(self.input(), self.keys.select, &[i]);
                return;
            }
        }
    }

    /// Add one more to the selection, or all.
    unsafe fn add(&self, who: Who, all: bool) {
        for i in 0..self.people() {
            if self.is(i, who)
                && self.call(self.input(), self.keys.select_add, &[i]) & 0xff != 0
                && !all
            {
                return;
            }
        }
    }
}

/// At the game's own look at a key: the character is its third argument.
unsafe fn shortcut(c: *mut Cpu) {
    let Some(keys) = KEYS.iter().find(|k| k.hook == (*c).eip) else {
        return;
    };
    let character = mem::ld32((*c).r[EBP] + 0x10) & 0xff;
    if !b"><?/mM".contains(&(character as u8)) {
        return;
    }
    let game = Game { c, keys };
    // Nothing while a tool (building, say) is in the hand.
    if mem::ld32(game.input()) != 0 {
        return;
    }
    // The point is in the middle of a function: leave the registers as they were.
    let (registers, eip) = ((*c).r, (*c).eip);
    let flags = [(*c).cf, (*c).pf, (*c).af, (*c).zf, (*c).sf, (*c).of];
    match character as u8 {
        b'>' => game.add(Who::Job(6), false),
        b'<' => game.add(Who::Job(0x1b), false),
        b'/' => game.next(Who::Women),
        b'?' => game.add(Who::Women, false),
        b'm' => {
            game.call(game.input(), keys.unselect, &[]);
            game.add(Who::Soldiers, true);
        }
        _ => game.add(Who::Soldiers, true),
    }
    ((*c).r, (*c).eip) = (registers, eip);
    [(*c).cf, (*c).pf, (*c).af, (*c).zf, (*c).sf, (*c).of] = flags;
}

pub fn register() {
    for &(at, _) in &POINTS {
        dispatch::on_point(at, run);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_every_key_point_is_in_it() {
        assert!(POINTS.windows(2).all(|w| w[0].0 < w[1].0));
        for k in &KEYS {
            let found = POINTS.binary_search_by_key(&k.hook, |p| p.0);
            assert!(found.is_ok_and(|i| matches!(POINTS[i].1, Action::Shortcuts)));
        }
    }
}
