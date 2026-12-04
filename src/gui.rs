//! Desktop app: drop .ai files on the window, get .cdr files next to them.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use eframe::egui;

struct Item {
    input: PathBuf,
    result: Result<ai2cdr::Report, String>,
}

#[derive(Default)]
struct App {
    items: Vec<Item>,
}

/// heron.cdr, or heron-2.cdr, heron-3.cdr ... so nothing is overwritten.
fn free_output(input: &Path) -> PathBuf {
    let first = ai2cdr::default_output(input);
    if !first.exists() {
        return first;
    }
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..)
        .map(|n| input.with_file_name(format!("{stem}-{n}.cdr")))
        .find(|p| !p.exists())
        .expect("a free file name")
}

impl App {
    fn convert(&mut self, paths: Vec<PathBuf>) {
        for input in paths {
            let is_ai = input
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ai") || e.eq_ignore_ascii_case("pdf"));
            let result = if !is_ai {
                Err("Not an Illustrator (.ai) file".to_string())
            } else {
                ai2cdr::convert_file(&input, &free_output(&input)).map_err(|e| format!("{e:#}"))
            };
            self.items.insert(0, Item { input, result });
        }
    }
}

fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.convert(dropped);
        }
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());

        egui::CentralPanel::default_margins().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                ui.heading("AI → CDR");
                ui.label("Illustrator to CorelDRAW for the laser cutter");
                ui.add_space(12.0);
            });

            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), 150.0),
                egui::Sense::hover(),
            );
            let visuals = ui.visuals();
            let stroke_color = if hovering {
                visuals.selection.stroke.color
            } else {
                visuals.weak_text_color()
            };
            ui.painter().rect(
                rect,
                12.0,
                if hovering {
                    visuals.selection.bg_fill.gamma_multiply(0.3)
                } else {
                    visuals.extreme_bg_color
                },
                egui::Stroke::new(2.0, stroke_color),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if hovering {
                    "Drop to convert"
                } else {
                    "Drop .ai files here"
                },
                egui::FontId::proportional(22.0),
                stroke_color,
            );

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Choose .ai files…").clicked()
                    && let Some(paths) = rfd::FileDialog::new()
                        .add_filter("Illustrator", &["ai"])
                        .pick_files()
                {
                    self.convert(paths);
                }
                if !self.items.is_empty() && ui.button("Clear list").clicked() {
                    self.items.clear();
                }
            });
            ui.label(
                egui::RichText::new("The .cdr file is saved next to the .ai file.")
                    .small()
                    .weak(),
            );
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for item in &self.items {
                        let name = item
                            .input
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        match &item.result {
                            Ok(r) => {
                                ui.horizontal(|ui| {
                                    ui.colored_label(egui::Color32::from_rgb(40, 160, 70), "✔");
                                    let out = r
                                        .output
                                        .file_name()
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    ui.label(format!("{name} → {out}"));
                                    if ui.small_button("Show in Finder").clicked() {
                                        reveal(&r.output);
                                    }
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "    {} shapes, {} layer(s), page {:.2} × {:.2} in",
                                        r.stats.curves,
                                        r.stats.layers,
                                        r.page_inches.0,
                                        r.page_inches.1
                                    ))
                                    .small()
                                    .weak(),
                                );
                                for w in &r.warnings {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(200, 140, 0),
                                        format!("    ⚠ {w}"),
                                    );
                                }
                            }
                            Err(e) => {
                                ui.horizontal(|ui| {
                                    ui.colored_label(egui::Color32::from_rgb(200, 50, 50), "✘");
                                    ui.label(name);
                                });
                                ui.colored_label(
                                    egui::Color32::from_rgb(200, 50, 50),
                                    format!("    {e}"),
                                );
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
        });
    }
}

fn main() -> eframe::Result {
    let mut app = App::default();
    // files passed on the command line (e.g. `open -a "AI to CDR" file.ai --args`)
    let args: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect();
    if !args.is_empty() {
        app.convert(args);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AI to CDR")
            .with_inner_size([520.0, 460.0])
            .with_min_inner_size([380.0, 320.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("AI to CDR", options, Box::new(|_cc| Ok(Box::new(app))))
}
