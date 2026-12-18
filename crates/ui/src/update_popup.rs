//! The window that offers a new version and shows how its download is going, laid out like the
//! update prompt of the ArtCraft apps.

use crate::*;

const WIDTH: f32 = 440.0;
const ICON_SIZE: f32 = 48.0;
const BAR_HEIGHT: f32 = 4.0;

/// What the window remembers between frames.
#[derive(Default)]
pub(crate) struct UpdatePopup {
    /// "Später": stays away until it is asked for.
    later: bool,
    /// It was on screen, so it keeps its place over windows opened afterwards.
    open: bool,
    /// The update was started here, so a failure is told here too.
    started: bool,
    icon: Option<egui::TextureHandle>,
}

impl UpdatePopup {
    /// Shows the window again after "Später".
    pub(crate) fn reopen(&mut self) {
        self.later = false;
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Update,
    Restart,
    Download,
    Later,
}

impl MailstashApp {
    pub(crate) fn show_update_popup(&mut self, ctx: &egui::Context) {
        let status = self.updater.poll().clone();
        if status == Status::Restarting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let wanted = match status {
            Status::Available { .. } | Status::Downloading { .. } | Status::Ready { .. } | Status::Restarting => true,
            Status::Failed(_) => self.update_popup.started,
            _ => false,
        };
        // It does not open on top of a question that is waiting for an answer.
        if !wanted || self.update_popup.later || (!self.update_popup.open && modal_open(ctx)) {
            self.update_popup.open = false;
            return;
        }
        self.update_popup.open = true;

        let icon = self.update_popup.icon.get_or_insert_with(|| load_icon(ctx)).clone();
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::unique("update_popup")).show(ctx, |ui| {
            ui.set_width(WIDTH.min(ui.ctx().content_rect().width() - 80.0));
            ui.heading("Update verfügbar");
            ui.add_space(10.0);
            head(ui, &icon, &status);
            ui.add_space(12.0);
            body(ui, &status);
            ui.add_space(14.0);
            buttons(ui, &status, &mut choice);
        });
        // Esc and a click outside mean "Später".
        if modal.should_close() {
            choice = Some(Choice::Later);
        }

        match choice {
            Some(Choice::Update) => {
                self.update_popup.started = true;
                self.updater.download(true);
            }
            Some(Choice::Restart) => {
                self.update_popup.started = true;
                self.updater.install_and_restart();
            }
            Some(Choice::Download) => {
                let url = format!("https://github.com/{}/releases/latest", mailstash_core::UPDATE_REPO);
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            Some(Choice::Later) => {
                self.update_popup.later = true;
                // A download that goes on must not restart the program by surprise.
                self.updater.postpone_install();
            }
            None => {}
        }
        if choice.is_some() {
            ctx.request_repaint();
        }
    }
}

fn load_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let image = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png"))
        .map(|icon| {
            let size = [icon.width as usize, icon.height as usize];
            egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba)
        })
        .unwrap_or_else(|_| egui::ColorImage::filled([1, 1], OUTLOOK_BLUE));
    ctx.load_texture("update_icon", image, egui::TextureOptions::LINEAR)
}

/// Icon, name with the "Update" badge, and the running and the new version.
fn head(ui: &mut egui::Ui, icon: &egui::TextureHandle, status: &Status) {
    ui.horizontal(|ui| {
        ui.add(egui::Image::new(icon).fit_to_exact_size(egui::Vec2::splat(ICON_SIZE)));
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Mailstash");
                let badge = egui::RichText::new(" Update ")
                    .small()
                    .color(egui::Color32::WHITE)
                    .background_color(OUTLOOK_BLUE);
                ui.label(badge);
            });
            let running = mailstash_core::version();
            let line = match status {
                Status::Available { version, .. } | Status::Downloading { version, .. } | Status::Ready { version } => {
                    format!("v{running} auf {version}")
                }
                _ => format!("v{running}"),
            };
            ui.label(egui::RichText::new(line).monospace().weak());
        });
    });
}

fn body(ui: &mut egui::Ui, status: &Status) {
    match status {
        Status::Available { version, .. } => {
            ui.label(format!(
                "Mailstash {version} ist da, mit den neuesten Funktionen und Fehlerbehebungen."
            ));
            let url = format!(
                "https://github.com/{}/releases/tag/v{version}",
                mailstash_core::UPDATE_REPO
            );
            ui.hyperlink_to("Was ist neu?", url);
        }
        Status::Downloading { done, total, .. } => {
            let (fraction, caption) = match *total {
                Some(total) if total > 0 && *done >= total => (Some(1.0), "Wird geprüft und installiert…".to_string()),
                Some(total) if total > 0 => (
                    Some(*done as f32 / total as f32),
                    format!("Lädt {} von {}", megabytes(*done), megabytes(total)),
                ),
                _ => (None, "Lädt herunter…".to_string()),
            };
            progress_bar(ui, fraction, &caption);
        }
        Status::Ready { .. } => {
            ui.label("Das Update ist geladen und geprüft. Ein Neustart schließt es ab.");
        }
        Status::Failed(why) => {
            let text = format!("Das Update ist fehlgeschlagen: {why}");
            ui.colored_label(ui.visuals().error_fg_color, text);
        }
        _ => {
            ui.label("Mailstash startet neu…");
        }
    }
}

/// The buttons at the right edge, the main one first from the left.
fn buttons(ui: &mut egui::Ui, status: &Status, choice: &mut Option<Choice>) {
    let main = match status {
        Status::Available { .. } => Some(("Aktualisieren und neu starten", Choice::Update)),
        Status::Ready { .. } => Some(("Neu starten", Choice::Restart)),
        Status::Failed(_) => Some(("Erneut versuchen", Choice::Update)),
        _ => None,
    };
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y + 6.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if *status == Status::Restarting {
            return;
        }
        if ui.button("Später").clicked() {
            *choice = Some(Choice::Later);
        }
        if matches!(status, Status::Available { .. } | Status::Failed(_))
            && ui
                .button("Download")
                .on_hover_text("Öffnet die Download-Seite im Browser")
                .clicked()
        {
            *choice = Some(Choice::Download);
        }
        if let Some((label, what)) = main {
            let text = egui::RichText::new(label).color(egui::Color32::WHITE);
            if ui.add(egui::Button::new(text).fill(OUTLOOK_BLUE)).clicked() {
                *choice = Some(what);
            }
        }
    });
}

/// A slim square bar under its caption; without a fraction a piece of it runs along the track.
fn progress_bar(ui: &mut egui::Ui, fraction: Option<f32>, caption: &str) {
    ui.horizontal(|ui| {
        ui.label(caption);
        if let Some(fraction) = fraction {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("{:.0} %", fraction.clamp(0.0, 1.0) * 100.0));
            });
        }
    });
    let size = egui::vec2(ui.available_width(), BAR_HEIGHT);
    let (track, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(track, 0.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
    let (from, width) = match fraction {
        Some(fraction) => (0.0, fraction.clamp(0.0, 1.0)),
        None => {
            ui.ctx().request_repaint();
            let time = ui.input(|i| i.time);
            (((time * 0.8).fract() * 1.3) as f32 - 0.3, 0.3)
        }
    };
    let piece = egui::Rect::from_min_size(
        egui::pos2(track.left() + from * track.width(), track.top()),
        egui::vec2(width * track.width(), BAR_HEIGHT),
    );
    painter.rect_filled(piece.intersect(track), 0.0, OUTLOOK_BLUE);
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)).replace('.', ",")
}
