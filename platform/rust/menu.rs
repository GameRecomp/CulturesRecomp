// SPDX-License-Identifier: MIT
//! The settings menu: opened over the running game (which waits meanwhile) with F12, Start and
//! Back on a gamepad; also shown by the start menu.

use crate::scale::Filter;
use crate::settings::{self, Display};
use crate::tweaks;
use crate::ui::{self, egui, tr};

/// What the user chose besides settings.
#[derive(PartialEq, Clone, Copy)]
pub enum Choice {
    None,
    /// Leave the menu.
    Back,
    /// End the game and show the start screen again.
    Launcher,
    Quit,
}

fn resolution_label(d: &Display) -> String {
    let factor = |s: i32| format!("{}", f64::from(s.max(10)) / 10.0);
    match d.game_w {
        // The window's size (the screen's in full screen) by so much.
        -1 | -2 => format!("×{}", factor(d.game_scale)),
        // Only from the environment or the file ("off").
        0 => "-".to_string(),
        w => format!("{w} × {}", d.game_h),
    }
}

fn filter_label(f: Filter) -> &'static str {
    match f {
        Filter::Sharp => tr("Pixel exact", "Pixelgenau"),
        Filter::Smooth => tr("Smooth", "Weich"),
        Filter::Bicubic => "Bicubic",
        Filter::Lanczos => "Lanczos",
        Filter::Xbr => "xBR",
        Filter::Fsr => "AMD FSR 1.0",
        Filter::Scanlines => "Scanlines",
        Filter::Crt => "CRT",
    }
}

const SIZES: [(i32, i32); 7] = [
    (1024, 768),
    (1280, 720),
    (1366, 768),
    (1600, 900),
    (1920, 1080),
    (2560, 1080),
    (2560, 1440),
];

/// The settings, on two tabs; a change is stored.
pub fn settings_rows(ui: &mut egui::Ui) {
    let id = egui::Id::new("settings tab");
    let mut tab: u8 = ui.data(|d| d.get_temp(id)).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut tab, 0, tr("Display and input", "Bild und Eingabe"));
        ui.selectable_value(&mut tab, 1, tr("Limits and comfort", "Limits und Komfort"));
    });
    ui.separator();
    ui.data_mut(|d| d.insert_temp(id, tab));
    if tab == 0 {
        display_rows(ui);
    } else {
        tweak_rows(ui);
    }
}

/// A limit: the game's own, or a number.
fn limit(ui: &mut egui::Ui, name: &str, value: &mut u32, usual: &str, most: u32) {
    ui.label(name);
    ui.horizontal(|ui| {
        let original = tr("Original", "Original");
        ui.add(
            egui::DragValue::new(value)
                .range(0..=most)
                .speed(f64::from(most) / 400.0)
                .custom_formatter(move |v, _| {
                    if v < 1.0 {
                        original.to_string()
                    } else {
                        format!("{v:.0}")
                    }
                }),
        );
        ui.weak(usual);
    });
    ui.end_row();
}

/// The limits and comforts (`tweaks`), which hold from the next start.
fn tweak_rows(ui: &mut egui::Ui) {
    let offered = tweaks::offered();
    // In the game: only what its engine has. In the start menu nothing is running yet.
    if offered.is_some_and(|o| !o.engine) {
        ui.label(tr(
            "Cultures 1 has none of these.",
            "Für Cultures 1 gibt es hiervon nichts.",
        ));
        return;
    }
    let mut t = tweaks::chosen();
    let before = t;
    ui.weak(tr(
        "Applies from the next start. \"Original\" or a number lower than the game's own leaves it as it is.",
        "Gilt ab dem nächsten Start. „Original“ oder eine Zahl unter der des Spiels lässt es, wie es ist.",
    ));
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height((ui.ctx().content_rect().height() - 300.0).max(160.0))
        .show(ui, |ui| {
            ui.strong(tr("Limits", "Limits"));
            egui::Grid::new("limits")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    limit(ui, tr("People", "Menschen"), &mut t.humans, "1000", 20_000);
                    limit(ui, tr("Houses", "Häuser"), &mut t.houses, "400", 20_000);
                    limit(ui, tr("Animals", "Tiere"), &mut t.animals, "500", 20_000);
                    limit(ui, tr("Map objects", "Kartenobjekte"), &mut t.objects, "2000", 20_000);
                    limit(ui, tr("Pathfinders", "Wegsucher"), &mut t.pathfinders, "2000", 20_000);
                    limit(ui, tr("Path searches at once", "Wegsuchen zugleich"), &mut t.searches, "2", 1000);
                    limit(ui, tr("Missions", "Missionen"), &mut t.missions, "150 / 100", 2000);
                    limit(ui, tr("Tributes", "Tribute"), &mut t.tributes, "40 / 10", 1000);
                });
            ui.horizontal(|ui| {
                if ui.button(tr("All original", "Alle original")).clicked() {
                    (t.humans, t.houses, t.animals, t.objects) = (0, 0, 0, 0);
                    (t.pathfinders, t.searches, t.missions, t.tributes) = (0, 0, 0, 0);
                }
                if ui.button(tr("Large", "Groß")).clicked() {
                    (t.humans, t.houses, t.animals, t.objects) = (5000, 2000, 2500, 10_000);
                    (t.pathfinders, t.searches, t.missions, t.tributes) = (10_000, 22, 900, 120);
                }
            });
            ui.add_space(6.0);
            ui.strong(tr("Comfort", "Komfort"));
            ui.checkbox(&mut t.walls, tr("Walls may stand next to obstacles", "Mauern auch neben Hindernissen"));
            ui.checkbox(&mut t.exploration, tr("People explore farther", "Menschen erkunden weiter"));
            ui.checkbox(&mut t.list_filters, tr("Filters of the people list switch on and off", "Filter der Menschenliste an- und abschaltbar"));
            ui.checkbox(&mut t.shortcuts, tr("Selection keys", "Auswahltasten"))
                .on_hover_text(tr(
                    "> add a civilian, < add a scout, / next single woman, ? add one, m all soldiers, M add all soldiers",
                    "> Zivilist dazu, < Späher dazu, / nächste ledige Frau, ? eine dazu, m alle Soldaten, M alle Soldaten dazu",
                ));
            if offered.is_none_or(|o| o.assistant) {
                ui.checkbox(&mut t.even_speed, tr("No walking bonus for two tribes", "Kein Tempobonus für zwei Völker"));
                ui.add_space(6.0);
                ui.strong(tr("Assistant (8th Wonder, Saga)", "Assistent (8. Weltwunder, Saga)"));
                egui::Grid::new("assistant")
                    .num_columns(2)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        limit(ui, tr("Most that can be asked for", "Höchstens anforderbar"), &mut t.assistant_max, "20-100", 1000);
                    });
                ui.checkbox(&mut t.assistant_tens, tr("Ctrl+click counts in tens", "Strg+Klick zählt in Zehnern"));
                ui.checkbox(&mut t.assistant_fast, tr("Orders far more often", "Ordnet viel häufiger an"));
                ui.checkbox(&mut t.assistant_any_tribe, tr("Soldiers for every tribe", "Soldaten für jedes Volk"));
            }
        });
    if t != before {
        tweaks::choose(t);
    }
}

/// The display's and input's rows; a change is applied and stored.
fn display_rows(ui: &mut egui::Ui) {
    let mut d = crate::display_get();
    let before = d;
    egui::Grid::new("settings")
        .num_columns(2)
        .spacing([24.0, 10.0])
        .show(ui, |ui| {
            ui.label(tr("Full screen", "Vollbild"));
            ui.checkbox(&mut d.fullscreen, "");
            ui.end_row();

            ui.label(tr("Game resolution", "Spielauflösung"));
            egui::ComboBox::from_id_salt("resolution")
                .selected_text(resolution_label(&d))
                .width(220.0)
                .show_ui(ui, |ui| {
                    let mut choose = |ui: &mut egui::Ui, w: i32, h: i32, scale: i32| {
                        let entry = Display {
                            game_w: w,
                            game_h: h,
                            game_scale: scale,
                            ..d
                        };
                        let selected =
                            d.game_w == w && d.game_h == h && (w >= 0 || d.game_scale == scale);
                        if ui
                            .selectable_label(selected, resolution_label(&entry))
                            .clicked()
                        {
                            d = entry;
                        }
                    };
                    for scale in [10, 15, 20, 25, 30] {
                        choose(ui, -1, -1, scale);
                    }
                    for (w, h) in SIZES {
                        choose(ui, w, h, 10);
                    }
                });
            ui.end_row();

            ui.label(tr("Scaling", "Skalierung"));
            egui::ComboBox::from_id_salt("filter")
                .selected_text(filter_label(d.filter))
                .width(220.0)
                .height(460.0)
                .show_ui(ui, |ui| {
                    for f in Filter::ALL
                        .into_iter()
                        .filter(|f| f.by_card() || crate::video::filters_available())
                    {
                        ui.selectable_value(&mut d.filter, f, filter_label(f));
                    }
                });
            ui.end_row();

            ui.label(tr("Frames per second", "Bilder pro Sekunde"));
            ui.horizontal(|ui| {
                for fps in [30, 60, 120] {
                    ui.selectable_value(&mut d.max_fps, fps, fps.to_string());
                }
                ui.selectable_value(&mut d.max_fps, 0, tr("No limit", "Unbegrenzt"));
            });
            ui.end_row();

            ui.label(tr("Frame rate display", "FPS-Anzeige"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut d.overlay, 0, tr("Off", "Aus"));
                ui.selectable_value(&mut d.overlay, 1, "FPS");
                ui.selectable_value(&mut d.overlay, 2, tr("Extended", "Erweitert"));
            });
            ui.end_row();

            ui.label(tr("System mouse pointer", "Mauszeiger des Systems"));
            ui.checkbox(&mut d.hardware_cursor, "");
            ui.end_row();

            ui.label(tr("Pointer size", "Zeigergröße"));
            ui.add_enabled_ui(d.hardware_cursor, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut d.cursor_size,
                        0,
                        tr("Like the picture", "Wie das Bild"),
                    );
                    for n in 1..=crate::video::largest_pointer() {
                        ui.selectable_value(&mut d.cursor_size, n, format!("{n}×"));
                    }
                });
            });
            ui.end_row();

            ui.label(tr("Skip intro and logos", "Intro und Logos überspringen"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.skip_intro, "");
                ui.weak(tr("from the next start", "ab dem nächsten Start"));
            });
            ui.end_row();

            ui.label(tr("Screenshot", "Bildschirmfoto"));
            ui.weak(tr("Print or F11 key (PNG)", "Taste Druck oder F11 (PNG)"));
            ui.end_row();

            ui.label(tr("Gamepad", "Gamepad"));
            ui.checkbox(&mut d.gamepad, "");
            ui.end_row();

            ui.label(tr("Touch gestures", "Touch-Gesten"));
            ui.checkbox(&mut d.touch_gestures, "");
            ui.end_row();
        });
    if d != before {
        settings::change(&d);
        // The window has changed coordinates for the new settings; the menu keeps its own.
        crate::video::frame_coordinates(false);
    }
}

fn contents(ctx: &egui::Context) -> Choice {
    let mut choice = Choice::None;
    egui::Window::new(tr("Settings", "Einstellungen"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            settings_rows(ui);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(tr("Continue", "Weiter")).clicked() {
                    choice = Choice::Back;
                }
                // A phone's program cannot start itself again.
                if !cfg!(target_os = "android")
                    && ui
                        .button(tr("Back to launcher", "Zurück zum Launcher"))
                        .clicked()
                {
                    choice = Choice::Launcher;
                }
                if ui.button(tr("Quit game", "Spiel beenden")).clicked() {
                    choice = Choice::Quit;
                }
            });
            ui.small(tr(
                "Some settings apply when the game next changes its screen.",
                "Manches gilt erst, wenn das Spiel das nächste Mal sein Bild umstellt.",
            ));
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        choice = Choice::Back;
    }
    choice
}

/// Show the menu over the game until it is left.
pub fn open() -> Choice {
    let mut choice = Choice::None;
    let end = ui::run(true, |ctx| {
        choice = contents(ctx);
        choice != Choice::None
    });
    if end == ui::End::Quit {
        choice = Choice::Quit;
    }
    choice
}
