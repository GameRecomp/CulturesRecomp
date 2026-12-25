// SPDX-License-Identifier: MIT
//! The five games: what the program knows of each beyond its manifest.

pub struct Game {
    pub id: &'static str,
    pub title: &'static str,
    /// The main executable's names; the first of them an install has is run.
    pub executables: &'static [&'static str],
    /// Sets up the game's patches.
    pub patches: fn(),
    /// 256 x 256 pixels, straight-alpha RGBA.
    pub icon: &'static [u8],
}

macro_rules! icon {
    ($id:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $id, ".rgba"))
    };
}

pub const GAMES: [Game; 5] = [
    Game {
        id: "cultures1",
        title: "Cultures: Discovery of Vinland",
        executables: &["Cultures.exe"],
        patches: crate::patches::cultures1,
        icon: icon!("cultures1"),
    },
    Game {
        id: "cultures2",
        title: "Cultures 2: The Gates of Asgard",
        executables: &["Cultures2.exe"],
        patches: crate::patches::c2engine,
        icon: icon!("cultures2"),
    },
    Game {
        id: "northland",
        title: "Cultures: Northland",
        executables: &["Game.exe"],
        patches: crate::patches::c2engine,
        icon: icon!("northland"),
    },
    Game {
        id: "eighthwonder",
        title: "Cultures: 8th Wonder of the World",
        executables: &["Game.exe"],
        patches: crate::patches::c2engine,
        icon: icon!("eighthwonder"),
    },
    Game {
        id: "saga",
        title: "Cultures: Die Saga",
        executables: &["GameSaga.exe", "Game.exe"],
        patches: crate::patches::c2engine,
        icon: icon!("saga"),
    },
];

pub fn by_id(id: &str) -> Option<&'static Game> {
    GAMES.iter().find(|g| g.id == id)
}

/// Where the programs believe they are installed.
pub const GUEST_DIR: &str = "C:\\Cultures";
