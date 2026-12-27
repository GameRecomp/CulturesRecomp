// SPDX-License-Identifier: MIT
//! The start menu: the games added, in their languages; playing one (or its editor), adding and
//! removing games, and the settings.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use rc_platform::ui::egui::{Color32, CornerRadius, RichText, Stroke, StrokeKind};
use rc_platform::ui::{self, egui, tr};
use rc_platform::{host, menu as settings_menu};

use crate::games::{self, Game};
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
        let copy = library::home().join("incoming");
        let r = host::local_file(&source, &copy).and_then(|file| {
            library::add(&library::home(), &file, &mut |d, t| {
                done.store(d, Relaxed);
                total.store(t, Relaxed);
            })
        });
        let _ = std::fs::remove_file(&copy);
        *result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(r.map(|e| e.name));
    });
    adding
}

/// One added install of a game.
struct Install {
    entry: Entry,
    language: String,
    editor: bool,
}

/// One game: its icon and what of it was added.
struct Card {
    game: &'static Game,
    installs: Vec<Install>,
    /// The install the card plays.
    chosen: usize,
}

/// The language's name, and the edition where it is not the usual one.
fn label(entry: &Entry) -> String {
    let language = shell::install_language(&entry.dir, &entry.variant).unwrap_or("?");
    if entry.variant.starts_with("gold") {
        format!("{language} (Gold)")
    } else {
        language.to_string()
    }
}

fn cards() -> Vec<Card> {
    let added = library::list();
    let languages = ui::languages();
    games::GAMES
        .iter()
        .map(|game| {
            let installs: Vec<Install> = added
                .iter()
                .filter(|e| e.game == game.id)
                .map(|entry| Install {
                    language: label(entry),
                    // Not on Android, where opening it crashed the app (cause not found), nor
                    // on iOS, whose app has no code for it.
                    editor: !rc_platform::PHONE
                        && code::install_file(&entry.dir, "Editor.exe").is_some(),
                    entry: entry.clone(),
                })
                .collect();
            let chosen = library::preferred(game.id, &added, &languages)
                .and_then(|p| installs.iter().position(|i| i.entry.name == p.name))
                .unwrap_or(0);
            Card {
                game,
                installs,
                chosen,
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
    icons: Vec<egui::TextureHandle>,
}

/// Games can be added. On iOS they come with the app, as their code cannot be made there.
const ADDING: bool = !cfg!(target_os = "ios");

const CARD: egui::Vec2 = egui::vec2(272.0, 238.0);
const GAP: f32 = 16.0;
const ICON: f32 = 88.0;

const CARD_FILL: Color32 = Color32::from_rgb(29, 40, 56);
const CARD_HOVER: Color32 = Color32::from_rgb(37, 52, 73);
const EDGE: Color32 = Color32::from_rgb(54, 72, 98);
const ACCENT: Color32 = Color32::from_rgb(196, 122, 44);
const ACCENT_EDGE: Color32 = Color32::from_rgb(232, 168, 88);
const FAINT: Color32 = Color32::from_rgb(140, 156, 178);

/// The look of the start menu: rounded, on a deep blue.
fn style(ui: &mut egui::Ui) {
    let spacing = ui.spacing_mut();
    spacing.item_spacing.y = 5.0;
    spacing.button_padding = egui::vec2(12.0, 5.0);
    let v = ui.visuals_mut();
    v.override_text_color = Some(Color32::from_rgb(232, 236, 242));
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(8);
    }
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(45, 60, 83);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(62, 82, 112);
}

/// The background: from dusk at the top to night.
fn background(ui: &egui::Ui) {
    let r = ui.ctx().content_rect();
    let mut mesh = egui::Mesh::default();
    let top = Color32::from_rgb(28, 44, 66);
    let bottom = Color32::from_rgb(10, 14, 21);
    for (pos, color) in [
        (r.left_top(), top),
        (r.right_top(), top),
        (r.right_bottom(), bottom),
        (r.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// A card's frame; `inside` lays out its contents, centred.
fn tile(ui: &mut egui::Ui, inside: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(CARD, egui::Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);
    ui.painter().rect(
        rect,
        CornerRadius::same(14),
        if hovered { CARD_HOVER } else { CARD_FILL },
        Stroke::new(1.0_f32, if hovered { ACCENT_EDGE } else { EDGE }),
        StrokeKind::Inside,
    );
    let layout = egui::Layout::top_down(egui::Align::Center);
    let builder = egui::UiBuilder::new()
        .max_rect(rect.shrink(10.0))
        .layout(layout);
    // A child of its own: the row goes on after the card, not after its contents.
    inside(&mut ui.new_child(builder));
}

fn primary(ui: &mut egui::Ui, label: &str) -> bool {
    let button = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
        .fill(ACCENT)
        .stroke(Stroke::new(1.0_f32, ACCENT_EDGE))
        .min_size(egui::vec2(140.0, 32.0));
    ui.add(button).clicked()
}

/// The title without the series' name, which the page's heading already gives.
fn short_title(game: &Game) -> &str {
    game.title.strip_prefix("Cultures: ").unwrap_or(game.title)
}

fn game_card(ui: &mut egui::Ui, state: &mut State, card: &mut Card, index: usize) -> bool {
    let mut removed = false;
    let icon = state.icons.get(index).map(|t| t.id());
    tile(ui, |ui| {
        if let Some(id) = icon {
            let mut image = egui::Image::new((id, egui::Vec2::splat(ICON)));
            if card.installs.is_empty() {
                image = image.tint(Color32::from_rgb(90, 90, 96));
            }
            ui.add(image);
        }
        ui.add(egui::Label::new(RichText::new(short_title(card.game)).strong()).truncate());
        let Some(install) = card.installs.get(card.chosen) else {
            if !ADDING {
                ui.label(RichText::new(tr("Not in this app", "Nicht in dieser App")).color(FAINT));
                return;
            }
            ui.label(RichText::new(tr("Not added yet", "Noch nicht hinzugefügt")).color(FAINT));
            ui.add_space(22.0);
            if ui.button(tr("Add …", "Hinzufügen …")).clicked() {
                host::open_dialog(false);
            }
            return;
        };
        // The languages: the installs of this game.
        let name = install.entry.name.clone();
        let dir = install.entry.dir.clone();
        let editor = install.editor;
        let bundled = install.entry.bundled;
        if card.installs.len() == 1 {
            let _ = ui.selectable_label(true, RichText::new(&card.installs[0].language).small());
        } else {
            let before = card.chosen;
            ui.horizontal(|ui| {
                let width = card.installs.len() as f32 * 76.0;
                ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                for (i, other) in card.installs.iter().enumerate() {
                    let text = RichText::new(&other.language).small();
                    ui.selectable_value(&mut card.chosen, i, text);
                }
            });
            if card.chosen != before
                && let Err(e) = library::choose(&card.installs[card.chosen].entry)
            {
                state.message = e;
            }
        }
        let start = |exe: Option<&str>| Start {
            dir: dir.clone(),
            exe: exe.map(str::to_string),
        };
        if primary(ui, tr("▶  Play", "▶  Spielen")) {
            state.start = Some(start(None));
        }
        let asked = state.removing.as_deref() == Some(&name);
        // What came with the program stays.
        let label = (!bundled).then(|| {
            if asked {
                RichText::new(tr("Really remove?", "Wirklich?")).color(ACCENT_EDGE)
            } else {
                RichText::new(tr("Remove", "Entfernen")).color(FAINT)
            }
        });
        let mut remove = false;
        ui.horizontal(|ui| {
            let width = match (editor, bundled) {
                (true, false) => 170.0,
                (true, true) => 70.0,
                _ => 90.0,
            };
            ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
            if editor && ui.small_button("Editor").clicked() {
                state.start = Some(start(Some("Editor.exe")));
            }
            if let Some(label) = label {
                remove = ui.small_button(label).clicked();
            }
        });
        if remove && asked {
            if let Err(e) = library::remove(&name) {
                state.message = e;
            }
            state.removing = None;
            removed = true;
        } else if remove {
            state.removing = Some(name.clone());
        }
    });
    removed
}

/// The card that adds a game, or shows one being added.
fn add_card(ui: &mut egui::Ui, state: &mut State) {
    tile(ui, |ui| {
        ui.label(RichText::new("+").size(44.0).color(ACCENT_EDGE));
        ui.label(RichText::new(tr("Add a game", "Spiel hinzufügen")).strong());
        if let Some(a) = &state.adding {
            let (done, total) = (a.done.load(Relaxed), a.total.load(Relaxed).max(1));
            ui.add_space(12.0);
            ui.label(RichText::new(tr("Unpacking …", "Wird entpackt …")).color(FAINT));
            ui.add(egui::ProgressBar::new(done as f32 / total as f32).show_percentage());
            return;
        }
        ui.label(
            RichText::new(tr("or drop it onto the window", "oder aufs Fenster ziehen"))
                .small()
                .color(FAINT),
        );
        ui.add_space(2.0);
        if ui
            .button(tr("Installer, ISO, zip …", "Installer, ISO, Zip …"))
            .clicked()
        {
            host::open_dialog(false);
        }
        // Android's dialog gives no folder a program could read.
        if !cfg!(target_os = "android")
            && ui
                .button(tr("Installed folder …", "Installierter Ordner …"))
                .clicked()
        {
            host::open_dialog(true);
        }
    });
}

fn grid(ui: &mut egui::Ui, state: &mut State, cards: &mut Vec<Card>) {
    let columns = (((ui.available_width() + GAP) / (CARD.x + GAP)) as usize).clamp(1, 3);
    let width = columns as f32 * (CARD.x + GAP) - GAP;
    let margin = ((ui.available_width() - width) / 2.0).max(0.0);
    let mut removed = false;
    // Every game, then the card that adds one.
    let tiles: Vec<usize> = (0..cards.len() + usize::from(ADDING)).collect();
    for row in tiles.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(margin);
            for &i in row {
                match cards.get_mut(i) {
                    Some(card) => removed |= game_card(ui, state, card, i),
                    None => add_card(ui, state),
                }
            }
        });
        ui.add_space(GAP - ui.spacing().item_spacing.y);
    }
    if removed {
        *cards = self::cards();
    }
}

fn contents(ctx: &egui::Context, state: &mut State, list: &mut Vec<Card>) {
    if state.icons.is_empty() {
        state.icons = games::GAMES
            .iter()
            .map(|g| {
                let image = egui::ColorImage::from_rgba_unmultiplied([256, 256], g.icon);
                ctx.load_texture(g.id, image, egui::TextureOptions::LINEAR)
            })
            .collect();
    }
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
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            style(ui);
            background(ui);
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("CULTURES")
                        .size(30.0)
                        .strong()
                        .color(ACCENT_EDGE),
                );
                let line = if state.message.is_empty() {
                    tr("Choose a game", "Wähle ein Spiel")
                } else {
                    state.message.as_str()
                };
                ui.label(RichText::new(line).color(FAINT));
                ui.add_space(8.0);
            });
            let height = ui.available_height() - 52.0;
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink(false)
                .show(ui, |ui| grid(ui, state, list));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                if ui.button(tr("⚙  Settings", "⚙  Einstellungen")).clicked() {
                    state.settings = !state.settings;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(20.0);
                    if ui.button(tr("Quit", "Beenden")).clicked() {
                        state.quit = true;
                    }
                    let version = env!("CARGO_PKG_VERSION");
                    ui.label(RichText::new(version).small().color(FAINT));
                });
            });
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
