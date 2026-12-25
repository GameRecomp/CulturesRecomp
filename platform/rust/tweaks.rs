// SPDX-License-Identifier: MIT
//! Limits and comforts the games do not have of themselves, from `tweaks.json` in the user
//! directory and from `RC_TWEAKS` ("humans=5000,walls=1"). All are off until chosen, and what is
//! chosen holds from the next start: the games size their tables once.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::state::Global;

/// A limit of 0 is the game's own; a lower one than the game's is the game's own too.
#[derive(Clone, Copy, PartialEq, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tweaks {
    pub humans: u32,
    pub houses: u32,
    pub animals: u32,
    /// Objects that move or change on the map.
    pub objects: u32,
    pub pathfinders: u32,
    /// How many path searches may run for a player at once.
    pub searches: u32,
    pub missions: u32,
    pub tributes: u32,
    /// Walls may stand next to obstructions, wherever roads can.
    pub walls: bool,
    /// Adults, children and scouts see farther.
    pub exploration: bool,
    /// No tribe walks faster than the others.
    pub even_speed: bool,
    /// The buttons of the list of people switch a filter on and off.
    pub list_filters: bool,
    /// Keys that select civilians, scouts, women and soldiers.
    pub shortcuts: bool,
    /// The most the assistant can be asked for of each kind; 0 for the game's caps.
    pub assistant_max: u32,
    /// With Ctrl, the assistant's buttons count in tens.
    pub assistant_tens: bool,
    /// The assistant orders babies and soldiers far more often.
    pub assistant_fast: bool,
    /// The assistant orders soldiers for every tribe.
    pub assistant_any_tribe: bool,
}

/// What the running game has to offer.
#[derive(Clone, Copy, Default)]
pub struct Offered {
    /// The Cultures 2 engine, which the tweaks are made for.
    pub engine: bool,
    /// The assistant of 8th Wonder and the Saga.
    pub assistant: bool,
}

struct Stored {
    path: Option<PathBuf>,
    /// What the file holds, and the menu changes.
    saved: Tweaks,
    /// `None` while no game runs (the start menu).
    offered: Option<Offered>,
}

static STORED: Global<Stored> = Global::new(Stored {
    path: None,
    saved: Tweaks {
        humans: 0,
        houses: 0,
        animals: 0,
        objects: 0,
        pathfinders: 0,
        searches: 0,
        missions: 0,
        tributes: 0,
        walls: false,
        exploration: false,
        even_speed: false,
        list_filters: false,
        shortcuts: false,
        assistant_max: 0,
        assistant_tens: false,
        assistant_fast: false,
        assistant_any_tribe: false,
    },
    offered: None,
});

static ACTIVE: OnceLock<Tweaks> = OnceLock::new();

/// Set one value of `RC_TWEAKS`.
fn set(t: &mut Tweaks, key: &str, value: &str) {
    let n: u32 = value.parse().unwrap_or(0);
    let on = matches!(value, "1" | "yes" | "true");
    match key {
        "humans" => t.humans = n,
        "houses" => t.houses = n,
        "animals" => t.animals = n,
        "objects" => t.objects = n,
        "pathfinders" => t.pathfinders = n,
        "searches" => t.searches = n,
        "missions" => t.missions = n,
        "tributes" => t.tributes = n,
        "walls" => t.walls = on,
        "exploration" => t.exploration = on,
        "even_speed" => t.even_speed = on,
        "list_filters" => t.list_filters = on,
        "shortcuts" => t.shortcuts = on,
        "assistant_max" => t.assistant_max = n,
        "assistant_tens" => t.assistant_tens = on,
        "assistant_fast" => t.assistant_fast = on,
        "assistant_any_tribe" => t.assistant_any_tribe = on,
        _ => eprintln!("RC_TWEAKS: unknown key {key}"),
    }
}

/// Keep a limit from a file or the environment within what a 32-bit game can address.
fn bounded(mut t: Tweaks) -> Tweaks {
    for v in [
        &mut t.humans,
        &mut t.houses,
        &mut t.animals,
        &mut t.objects,
        &mut t.pathfinders,
    ] {
        *v = (*v).min(20_000);
    }
    t.searches = t.searches.min(1000);
    t.missions = t.missions.min(2000);
    t.tributes = t.tributes.min(1000);
    t.assistant_max = t.assistant_max.min(1000);
    t
}

/// Read the file of `user_dir`.
pub fn load(user_dir: Option<&Path>) {
    let path = user_dir.map(|d| d.join("tweaks.json"));
    let saved: Tweaks = path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let stored = STORED.get();
    (stored.path, stored.saved) = (path, saved);
}

/// The settings of this run: those chosen when the game first asked, and `RC_TWEAKS`.
pub fn active() -> Tweaks {
    *ACTIVE.get_or_init(|| {
        let mut t = STORED.get().saved;
        if let Ok(list) = std::env::var("RC_TWEAKS") {
            for entry in list.split(',').filter(|e| !e.trim().is_empty()) {
                let (key, value) = entry.split_once('=').unwrap_or((entry, "1"));
                set(&mut t, key.trim(), value.trim());
            }
        }
        bounded(t)
    })
}

/// The settings for the next run, as the menu shows them.
pub fn chosen() -> Tweaks {
    STORED.get().saved
}

pub fn choose(t: Tweaks) {
    let stored = STORED.get();
    stored.saved = bounded(t);
    if let (Some(path), Ok(mut text)) = (&stored.path, serde_json::to_string_pretty(&stored.saved))
    {
        text.push('\n');
        // A file that cannot be written keeps the old settings.
        let _ = std::fs::write(path, text);
    }
}

pub fn offer(o: Offered) {
    STORED.get().offered = Some(o);
}

pub fn offered() -> Option<Offered> {
    STORED.get().offered
}
