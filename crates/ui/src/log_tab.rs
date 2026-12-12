//! The log tab.

use crate::*;

/// Opens a file with the program the system has for it.
pub(crate) fn open_in_viewer(path: &std::path::Path) {
    let program = if cfg!(target_os = "windows") {
        "notepad"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    // Nothing to do when it cannot start: the path is shown next to the button.
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Opens a file with the program the system has for its kind.
pub(crate) fn open_with_system(path: &std::path::Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(path).spawn().map(|_| ())
}

impl MailstashApp {
    /// Writes a PDF of the mail to the temporary folder and opens it with the system's PDF program.
    /// Only what really is a PDF is handed to the system: a mail must not get a program started.
    pub(crate) fn open_pdf(&mut self, mail: &Mail, index: usize) -> Result<std::path::PathBuf, String> {
        let attachment = mail.attachments.get(index).ok_or("diesen Anhang gibt es nicht")?;
        let data = attachment
            .data
            .as_ref()
            .filter(|data| data.starts_with(b"%PDF"))
            .ok_or_else(|| format!("{} ist kein PDF", attachment.name))?;
        // The name comes from the mail: only harmless characters, and always ending in .pdf.
        let clean = |text: &str| -> String {
            text.chars()
                .map(|c| {
                    if c.is_alphanumeric() || "-_".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .take(60)
                .collect()
        };
        let stem = attachment
            .name
            .rsplit_once('.')
            .map_or(attachment.name.as_str(), |n| n.0);
        let dir = std::env::temp_dir().join("mailstash");
        let path = dir.join(format!("{}-{}.pdf", clean(&mail.id), clean(stem)));
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&path, data.as_slice()))
            .and_then(|()| (self.opener)(&path))
            .map_err(|err| format!("{} nicht geöffnet: {err}", attachment.name))?;
        self.session.event(
            format!("PDF extern geöffnet: {}", attachment.name),
            Some((&mail.id, &mail.subject)),
        );
        Ok(path)
    }

    /// Replaces what opens a file, as a test does.
    pub fn use_file_opener(&mut self, opener: fn(&std::path::Path) -> std::io::Result<()>) {
        self.opener = opener;
    }
}

/// One column of one row: the text is cut off where the column ends.
fn cell(ui: &mut egui::Ui, size: egui::Vec2, text: impl Into<egui::WidgetText>) -> egui::Response {
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut column = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout));
    column.add(egui::Label::new(text).truncate())
}

/// The details of a row, with the names standing out from the words around it.
fn details_text(ui: &egui::Ui, e: &LogEntry) -> egui::text::LayoutJob {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let plain = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
    let marked = egui::TextFormat::simple(font, ui.visuals().hyperlink_color);
    let mut job = egui::text::LayoutJob::default();
    for (piece, name) in log_details(e) {
        let format = if name { &marked } else { &plain };
        job.append(&piece, 0.0, format.clone());
    }
    job
}

impl MailstashApp {
    /// Everything that happened, newest first, earlier runs included.
    pub(crate) fn show_log(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let path = std::path::absolute(TEXT_LOG_FILE).unwrap_or_else(|_| TEXT_LOG_FILE.into());
            if ui
                .add_enabled(path.is_file(), egui::Button::new("Textdatei öffnen"))
                .clicked()
            {
                open_in_viewer(&path);
            }
            ui.add(egui::Label::new(egui::RichText::new(path.display().to_string()).weak()).truncate());
        });
        let log = &self.session.log;
        if log.is_empty() {
            ui.weak("Noch nichts passiert.");
            return;
        }
        // Time, level and event have room for their longest text; the details get the rest.
        let spacing = ui.spacing().item_spacing.x;
        let rest = (ui.available_width() - 140.0 - 80.0 - 270.0 - 4.0 * spacing - 16.0).max(200.0);
        let widths = [140.0, 80.0, 270.0, rest];
        let line_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        ui.separator();
        ui.horizontal(|ui| {
            for (width, title) in widths.into_iter().zip(["Zeit", "Level", "Ereignis", "Details"]) {
                cell(ui, egui::vec2(width, line_height), egui::RichText::new(title).strong());
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, line_height, log.len(), |ui, range| {
                for index in range {
                    let e = &log[log.len() - 1 - index];
                    let color = match e.level {
                        Level::Info => None,
                        Level::Warning => Some(ui.visuals().warn_fg_color),
                        Level::Error => Some(ui.visuals().error_fg_color),
                    };
                    if index % 2 == 1 {
                        let size = egui::vec2(ui.available_width(), line_height);
                        let row = egui::Rect::from_min_size(ui.cursor().min, size);
                        ui.painter().rect_filled(row, 0.0, ui.visuals().faint_bg_color);
                    }
                    let mut level = egui::RichText::new(level_word(e.level));
                    level = match color {
                        Some(color) => level.color(color).strong(),
                        None => level.weak(),
                    };
                    let cells: [egui::WidgetText; 4] = [
                        egui::RichText::new(time_stamp(e.unix_time)).monospace().into(),
                        level.into(),
                        egui::RichText::new(log_event(e)).strong().into(),
                        details_text(ui, e).into(),
                    ];
                    // One line each, so the rows keep their height; the whole line is in the tooltip.
                    let line = log_line(e);
                    ui.horizontal(|ui| {
                        for (width, text) in widths.into_iter().zip(cells) {
                            cell(ui, egui::vec2(width, line_height), text).on_hover_text(&line);
                        }
                    });
                }
            });
    }
}
