// SPDX-License-Identifier: MIT
//! The start menu: the games added, in their languages; playing one (or its editor), adding and
//! removing games, and the settings.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use rc_platform::ui::{self, egui, tr};
use rc_platform::{host, menu as settings_menu};

use crate::games;
use crate::library::{self, Entry};
use crate::{code, shell};

/// What to play.
pub struct Start {
    pub dir: PathBuf,
    pub exe: Option<String>,
}

/// A game being added, on a thread of its own.
struct Adding {
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    result: Arc<Mutex<Option<Result<String, String>>>>,
}

fn add(source: PathBuf) -> Adding {
    let adding = Adding {
        done: Arc::default(),
        total: Arc::default(),
        result: Arc::default(),
    };
    let (done, total, result) = (
        adding.done.clone(),
        adding.total.clone(),
        adding.result.clone(),
    );
    std::thread::spawn(move || {
        let r = library::add(&source, &mut |d, t| {
            done.store(d, Relaxed);
            total.store(t, Relaxed);
        });
        *result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r.map(|e| e.name));
    });
    adding
}

struct Card {
    entry: Entry,
    title: &'static str,
    language: &'static str,
    editor: bool,
}

fn cards() -> Vec<Card> {
    library::list()
        .into_iter()
        .map(|entry| {
            let title = games::by_id(&entry.game).map_or("?", |g| g.title);
            let language = shell::install_language(&entry.dir, &entry.variant).unwrap_or("");
            let editor = code::install_file(&entry.dir, "Editor.exe").is_some();
            Card {
                entry,
                title,
                language,
                editor,
            }
        })
        .collect()
}

#[derive(Default)]
struct State {
    adding: Option<Adding>,
    message: String,
    settings: bool,
    /// The entry whose removal is asked about.
    removing: Option<String>,
    start: Option<Start>,
    quit: bool,
}

fn game_list(ui: &mut egui::Ui, state: &mut State, cards: &mut Vec<Card>) {
    if cards.is_empty() {
        ui.label(tr(
            "No game added yet. Add the installer of a game you own (GOG), a zip of an installed copy, or an installed folder. You can also drop it onto this window.",
            "Noch kein Spiel hinzugefügt. Füge den Installer eines Spiels hinzu, das dir gehört (GOG), ein Zip einer installierten Kopie oder einen installierten Ordner. Du kannst ihn auch auf dieses Fenster ziehen.",
        ));
    }
    let mut removed = false;
    egui::ScrollArea::vertical()
        .max_height(ui.available_height() - 90.0)
        .show(ui, |ui| {
            for card in cards.iter() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.strong(card.title);
                            ui.small(format!("{}  ·  {}", card.language, card.entry.variant));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let start = |exe: Option<&str>| Start {
                                dir: card.entry.dir.clone(),
                                exe: exe.map(str::to_string),
                            };
                            if ui.button(tr("Play", "Spielen")).clicked() {
                                state.start = Some(start(None));
                            }
                            if card.editor && ui.button("Editor").clicked() {
                                state.start = Some(start(Some("Editor.exe")));
                            }
                            if state.removing.as_deref() == Some(&card.entry.name) {
                                if ui
                                    .button(tr("Really remove", "Wirklich entfernen"))
                                    .clicked()
                                {
                                    if let Err(e) = library::remove(&card.entry.name) {
                                        state.message = e;
                                    }
                                    state.removing = None;
                                    removed = true;
                                }
                            } else if ui.button(tr("Remove", "Entfernen")).clicked() {
                                state.removing = Some(card.entry.name.clone());
                            }
                        });
                    });
                });
            }
        });
    if removed {
        *cards = self::cards();
    }
}

fn contents(ctx: &egui::Context, state: &mut State, list: &mut Vec<Card>) {
    let dropped = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
    let chosen = dropped.or_else(host::dialog_result);
    if let Some(path) = chosen.filter(|_| state.adding.is_none()) {
        state.message.clear();
        state.adding = Some(add(path));
    }
    if let Some(adding) = &state.adding {
        let result = adding
            .result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(r) = result {
            state.message = match r {
                Ok(name) => format!("{}: {name}", tr("Added", "Hinzugefügt")),
                Err(e) => e,
            };
            state.adding = None;
            *list = cards();
        }
    }
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.heading("Cultures");
        ui.separator();
        game_list(ui, state, list);
        ui.separator();
        match &state.adding {
            Some(a) => {
                let (done, total) = (a.done.load(Relaxed), a.total.load(Relaxed).max(1));
                let bar = egui::ProgressBar::new(done as f32 / total as f32).show_percentage();
                ui.label(tr("Unpacking the game ...", "Das Spiel wird entpackt ..."));
                ui.add(bar);
            }
            None => {
                ui.horizontal(|ui| {
                    if ui
                        .button(tr(
                            "Add installer or zip …",
                            "Installer oder Zip hinzufügen …",
                        ))
                        .clicked()
                    {
                        host::open_dialog(false);
                    }
                    if ui
                        .button(tr("Add folder …", "Ordner hinzufügen …"))
                        .clicked()
                    {
                        host::open_dialog(true);
                    }
                    if ui.button(tr("Settings", "Einstellungen")).clicked() {
                        state.settings = !state.settings;
                    }
                    if ui.button(tr("Quit", "Beenden")).clicked() {
                        state.quit = true;
                    }
                });
            }
        }
        if !state.message.is_empty() {
            ui.label(state.message.as_str());
        }
    });
    if state.settings {
        let mut open = true;
        egui::Window::new(tr("Settings", "Einstellungen"))
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, settings_menu::settings_rows);
        state.settings = open && !ctx.input(|i| i.key_pressed(egui::Key::Escape));
    }
}

/// Show the menu until a game is chosen (`None`: the user left).
pub fn open() -> Result<Option<Start>, String> {
    let home = library::home();
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    if !rc_platform::init("Cultures") {
        return Err("no display".into());
    }
    rc_platform::settings::display_load(Some(&home));
    if !rc_platform::window(1024, 720) {
        return Err("no window".into());
    }
    rc_platform::show(true);
    let mut state = State::default();
    let mut list = cards();
    let end = ui::run(false, |ctx| {
        contents(ctx, &mut state, &mut list);
        // Not while a game is being unpacked.
        state.adding.is_none() && (state.quit || state.start.is_some())
    });
    Ok(if end == ui::End::Quit {
        None
    } else {
        state.start
    })
}
