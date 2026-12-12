//! The saved versions of the inventory: each save keeps the list as it was, as a PDF and as a
//! table in a text file (the lines of the CSV export).

use std::path::{Path, PathBuf};

use crate::*;

/// The folder the versions are kept in, in the program's working directory.
pub(crate) const PDF_DIR: &str = "inventar";
/// The side bar with the versions is always this wide.
const VERSIONS_WIDTH: f32 = 200.0;
const VERSIONS_GAP: f32 = 16.0;
const PREFIX: &str = "Inventar_";
/// The time in a file name; the names sort by it.
const NAME_TIME: &str = "%Y-%m-%d_%H-%M-%S";

/// The versions in `dir`, newest first, each with the line shown for it.
fn versions(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            // One row per version: the PDF stands for it, the text file lies beside it.
            let stem = name.strip_prefix(PREFIX)?.strip_suffix(".pdf")?;
            Some((stem.to_string(), e.path()))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    for (stem, _) in &mut found {
        // A second version within one second has a number behind the time.
        let (time, rest) = stem.split_at(stem.len().min(19));
        if let Ok(time) = chrono::NaiveDateTime::parse_from_str(time, NAME_TIME) {
            *stem = format!("{}{}", time.format("%d.%m.%Y %H:%M:%S"), rest.replace('_', " · "));
        }
    }
    found
}

impl MailstashApp {
    /// Keeps the PDF versions in `dir`, as a test does.
    pub fn use_pdf_folder(&mut self, dir: impl Into<PathBuf>) {
        self.pdf_dir = Some(dir.into());
    }

    /// Writes the list as it is now as a new version. `None` when there is nothing to write or
    /// nowhere to keep it; a failure is reported.
    pub(crate) fn save_inventory_pdf(&mut self) -> Option<PathBuf> {
        let dir = self.pdf_dir.clone()?;
        self.session.inventory.listed().next()?;
        let now = chrono::Local::now();
        let stamp = now.format("%d.%m.%Y %H:%M").to_string();
        let data = mailstash_core::inventory_pdf::to_pdf(&self.session.inventory, &stamp);
        let base = format!("{PREFIX}{}", now.format(NAME_TIME));
        // A version is never written over.
        let mut path = dir.join(format!("{base}.pdf"));
        let mut number = 2;
        while path.exists() {
            path = dir.join(format!("{base}_{number}.pdf"));
            number += 1;
        }
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(path.with_extension("txt"), self.session.inventory.to_csv()))
            .and_then(|()| std::fs::write(&path, data));
        match written {
            Ok(()) => {
                self.session
                    .event(format!("Inventar-Version gespeichert: {}", path.display()), None);
                Some(path)
            }
            Err(err) => {
                self.fail(Level::Error, format!("Inventar-Version nicht gespeichert: {err}"));
                None
            }
        }
    }

    fn open_version(&mut self, path: &Path) {
        // The system's program gets the full path: it may start elsewhere.
        let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if let Err(err) = (self.opener)(&full) {
            self.fail(Level::Error, format!("{} nicht geöffnet: {err}", path.display()));
        }
    }

    /// The inventory tab: the list, and right of it the earlier PDF versions.
    pub(crate) fn show_inventory_tab(&mut self, ui: &mut egui::Ui) {
        let Some(dir) = self.pdf_dir.clone() else {
            self.show_inventory(ui);
            return;
        };
        let full = ui.available_rect_before_wrap();
        let side = egui::Rect::from_min_max(egui::pos2(full.right() - VERSIONS_WIDTH, full.top()), full.max);
        let list = egui::Rect::from_min_max(full.min, egui::pos2(side.left() - VERSIONS_GAP, full.bottom()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            // A wide list scrolls; it does not reach under the side bar.
            ui.shrink_clip_rect(list);
            self.show_inventory(ui);
        });
        ui.painter().vline(
            side.left() - VERSIONS_GAP / 2.0,
            full.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(side), |ui| self.show_versions(ui, &dir));
        ui.advance_cursor_after_rect(full);
    }

    fn show_versions(&mut self, ui: &mut egui::Ui, dir: &Path) {
        ui.strong("Gespeicherte Versionen");
        ui.separator();
        let found = versions(dir);
        if found.is_empty() {
            ui.weak("Noch keine");
        }
        let mut wanted = None;
        egui::ScrollArea::vertical().id_salt("pdf_versions").show(ui, |ui| {
            for (name, pdf) in found {
                ui.horizontal(|ui| {
                    if file_button(ui, "PDF", &name).clicked() {
                        wanted = Some(pdf.clone());
                    }
                    let text = pdf.with_extension("txt");
                    // Versions saved before the text file was kept have none.
                    if text.exists() {
                        if file_button(ui, ".txt", &name).clicked() {
                            wanted = Some(text);
                        }
                    } else {
                        ui.add_space(FILE_BUTTON.x + ui.spacing().item_spacing.x);
                    }
                    ui.label(&name);
                });
            }
        });
        if let Some(path) = wanted {
            self.open_version(&path);
        }
    }

    /// "Speichern": keeps the list as it is now as a new version.
    pub(crate) fn show_save_button(&mut self, ui: &mut egui::Ui) {
        if self.pdf_dir.is_none() || !save_button(ui).clicked() {
            return;
        }
        if self.session.inventory.listed().next().is_none() {
            self.message = "Das Inventar ist leer".into();
        } else if let Some(path) = self.save_inventory_pdf() {
            self.message = format!("{} und .txt gespeichert", path.display());
        }
    }
}

const FILE_BUTTON: egui::Vec2 = egui::vec2(24.0, 26.0);

/// "Speichern" behind a floppy disk.
fn save_button(ui: &mut egui::Ui) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui
        .painter()
        .layout_no_wrap("Speichern".into(), font, egui::Color32::PLACEHOLDER);
    let padding = ui.spacing().button_padding;
    let (disk, gap) = (14.0, 6.0);
    let size = egui::vec2(
        padding.x * 2.0 + disk + gap + text.size().x,
        (text.size().y.max(disk) + padding.y * 2.0).max(ui.spacing().interact_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let visuals = ui.style().interact(&response);
    let color = visuals.fg_stroke.color;
    ui.painter()
        .rect_filled(rect, visuals.corner_radius, visuals.weak_bg_fill);
    let sheet = egui::Rect::from_center_size(
        egui::pos2(rect.left() + padding.x + disk / 2.0, rect.center().y),
        egui::Vec2::splat(disk),
    );
    let stroke = egui::Stroke::new(1.3, color);
    // The disk with its cut corner, the shutter above and the label below.
    let outline = vec![
        sheet.left_top(),
        sheet.right_top() - egui::vec2(3.0, 0.0),
        sheet.right_top() + egui::vec2(0.0, 3.0),
        sheet.right_bottom(),
        sheet.left_bottom(),
    ];
    ui.painter().add(egui::Shape::closed_line(outline, stroke));
    let shutter = egui::Rect::from_min_size(sheet.min + egui::vec2(3.5, 0.0), egui::vec2(6.0, 4.5));
    ui.painter().rect_filled(shutter, 0.0, color);
    let label = egui::Rect::from_min_max(
        sheet.left_bottom() + egui::vec2(3.0, -6.0),
        sheet.max - egui::vec2(3.0, 0.0),
    );
    ui.painter().rect_stroke(label, 0.0, stroke, egui::StrokeKind::Middle);
    let at = egui::pos2(sheet.right() + gap, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(at, text, color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Speichern"));
    response.on_hover_text(
        "Hält den jetzigen Stand des Inventars als PDF und als Textdatei fest.\n\
         Frühere Versionen bleiben erhalten und stehen rechts.\n\
         \"Jobs ausführen\" speichert automatisch auch eine.",
    )
}

/// A small sheet of paper with the kind of file written on it.
fn file_button(ui: &mut egui::Ui, kind: &str, version: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(FILE_BUTTON, egui::Sense::click());
    let visuals = ui.style().interact(&response);
    let stroke = egui::Stroke::new(1.0, visuals.fg_stroke.color);
    let sheet = rect.shrink2(egui::vec2(2.0, 1.0));
    let fold = 6.0;
    let corner = sheet.right_top();
    let outline = vec![
        sheet.left_top(),
        corner - egui::vec2(fold, 0.0),
        corner + egui::vec2(0.0, fold),
        sheet.right_bottom(),
        sheet.left_bottom(),
    ];
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 3.0, visuals.weak_bg_fill);
    }
    ui.painter().add(egui::Shape::closed_line(outline, stroke));
    ui.painter().text(
        sheet.center() + egui::vec2(0.0, 3.0),
        egui::Align2::CENTER_CENTER,
        kind,
        egui::FontId::proportional(8.0),
        visuals.fg_stroke.color,
    );
    let label = format!("{kind} öffnen: {version}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    response.on_hover_text(label.as_str())
}
