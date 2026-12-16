//! A connector's help: headings, tables and warnings, with air between them.

use mailstash_connect::{Block, Help};

use crate::*;

const WARNING: egui::Color32 = egui::Color32::from_rgb(176, 98, 0);
/// The share of a table's width the first column takes.
const FIRST_COLUMN: f32 = 0.38;

pub(crate) fn help_page(ui: &mut egui::Ui, help: &Help) {
    ui.label(help.intro);
    ui.weak(help.note);
    ui.add_space(4.0);
    ui.hyperlink_to("Entra Admin Center öffnen", help.url);
    for section in help.sections {
        ui.add_space(18.0);
        ui.label(
            egui::RichText::new(section.title)
                .size(16.0)
                .strong()
                .color(OUTLOOK_BLUE),
        );
        ui.separator();
        for block in section.blocks {
            ui.add_space(6.0);
            draw(ui, block);
        }
    }
    ui.add_space(12.0);
}

fn draw(ui: &mut egui::Ui, block: &Block) {
    match block {
        // Where to click in the portal.
        Block::Path(path) => boxed(ui, OUTLOOK_BLUE.gamma_multiply(0.10), |ui| {
            ui.add(egui::Label::new(egui::RichText::new(*path).strong()).wrap());
        }),
        Block::Points(points) => {
            for point in *points {
                ui.horizontal_top(|ui| {
                    ui.label("•");
                    ui.add(egui::Label::new(*point).wrap());
                });
            }
        }
        Block::Warning(text) => boxed(ui, WARNING.gamma_multiply(0.12), |ui| {
            let text = egui::RichText::new(format!("Achtung: {text}")).color(WARNING);
            ui.add(egui::Label::new(text).wrap());
        }),
        Block::Table { head, rows } => table(ui, *head, rows),
    }
}

/// A coloured box over the whole width.
fn boxed(ui: &mut egui::Ui, fill: egui::Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn table(ui: &mut egui::Ui, head: [&str; 2], rows: &[[&str; 2]]) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        row(ui, head, OUTLOOK_BLUE.gamma_multiply(0.22), true);
        for (n, cells) in rows.iter().enumerate() {
            let grey = ui.visuals().widgets.noninteractive.bg_stroke.color;
            let fill = grey.gamma_multiply(if n % 2 == 0 { 0.25 } else { 0.55 });
            row(ui, *cells, fill, false);
        }
    });
}

fn row(ui: &mut egui::Ui, cells: [&str; 2], fill: egui::Color32, head: bool) {
    boxed(ui, fill, |ui| {
        let whole = ui.available_width();
        ui.horizontal_top(|ui| {
            for (n, cell) in cells.into_iter().enumerate() {
                let width = if n == 0 {
                    whole * FIRST_COLUMN
                } else {
                    ui.available_width()
                };
                ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(width);
                    let mut text = egui::RichText::new(cell);
                    // The first column names the thing, the second says what goes with it.
                    if head || n == 0 {
                        text = text.strong();
                    }
                    ui.add(egui::Label::new(text).wrap());
                });
            }
        });
    });
}
