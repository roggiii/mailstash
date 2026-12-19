//! The frame around the tabs: menu bar, ribbon and status line.

use crate::*;

impl MailstashApp {
    /// Draws the whole window content into `ui` and runs the commands the user triggered.
    ///
    /// Kept apart from `eframe::App` so tests can draw it with `egui_kittest` without a window.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let mut commands = Vec::new();
        self.log_finished_edits(ui);
        self.handle_undo_keys(ui);
        self.show_menu_bar(ui, &mut commands);
        self.show_header(ui);
        self.show_unfiled_warning(ui.ctx());
        self.show_run_question(ui.ctx());
        self.show_moved_question(ui.ctx());
        self.show_action_dialog(ui.ctx());
        self.show_delete_question(ui.ctx());
        self.show_agent_settings(ui.ctx(), &mut commands);
        if std::mem::take(&mut self.reopen) {
            self.reopen_last(ui.ctx());
        }
        self.show_connection(ui.ctx());
        self.show_update_popup(ui.ctx());
        self.poll_live(ui.ctx());
        self.poll_job_run(ui.ctx());
        self.poll_demo(ui.ctx());
        self.do_wanted(ui.ctx());
        if ui.input(|i| i.key_pressed(egui::Key::F9)) && !modal_open(ui.ctx()) {
            self.receive_and_wake(ui.ctx());
        }
        ui.separator();
        ui.horizontal(|ui| {
            // The first tab says which server mailbox is open; a very long name is cut off.
            let mailbox = match self.mailbox_name() {
                Some(name) if name.chars().count() > 30 => {
                    format!("Postfach: {}…", name.chars().take(29).collect::<String>())
                }
                Some(name) => format!("Postfach: {name}"),
                None => "Postfach".to_string(),
            };
            ui.selectable_value(&mut self.tab, Tab::Mailbox, mailbox);
            ui.selectable_value(&mut self.tab, Tab::Inventory, "Inventar");
            let jobs = self.session.jobs().len();
            let label = if jobs == 0 {
                "Jobliste".to_string()
            } else {
                format!("Jobliste ({jobs})")
            };
            ui.selectable_value(&mut self.tab, Tab::Jobs, label);
            ui.selectable_value(&mut self.tab, Tab::Actions, "Aktionen");
            ui.selectable_value(&mut self.tab, Tab::Log, "Log");
        });
        ui.separator();
        // The status line has its place at the bottom edge, whatever the tab holds; the tab gets what
        // is above it and is cut off there. No scroll area around the page: every column scrolls on
        // its own, and when one reaches its end the others must stay where they are.
        let all = ui.available_rect_before_wrap();
        let split = (all.bottom() - FOOTER_HEIGHT).max(all.top());
        let body = egui::Rect::from_min_max(all.min, egui::pos2(all.right(), split));
        let footer = egui::Rect::from_min_max(egui::pos2(all.left(), split), all.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.shrink_clip_rect(body);
            match self.tab {
                Tab::Mailbox => self.show_mailbox(ui),
                Tab::Jobs => self.show_jobs(ui),
                Tab::Actions => self.show_actions(ui),
                Tab::Inventory => self.show_inventory_tab(ui),
                Tab::Log => self.show_log(ui),
            }
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(footer), |ui| {
            ui.separator();
            self.show_footer(ui);
        });

        for command in commands {
            self.state.apply(command.clone());
            if let Command::SetTheme(theme) = command {
                apply_theme(ui.ctx(), theme);
            }
        }
    }

    /// The status line: on the left the last message, on the right the numbers to work with, the
    /// shortcuts and the version or the update that is waiting.
    pub(crate) fn show_footer(&mut self, ui: &mut egui::Ui) {
        let size = egui::vec2(ui.available_width(), FOOTER_LINE);
        let right_to_left = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(size, right_to_left, |ui| {
            ui.set_min_size(size);
            self.show_footer_version(ui);
            keyboard_sign(ui).on_hover_text(SHORTCUTS);
            ui.separator();
            let jobs = self.session.jobs().len();
            if jobs > 0 {
                let word = if jobs == 1 { "Job" } else { "Jobs" };
                let button = egui::Button::new(format!("{jobs} {word} offen")).frame(false);
                if ui.add(button).on_hover_text("Jobliste öffnen").clicked() {
                    self.tab = Tab::Jobs;
                }
                ui.weak("·");
            }
            let count = self.mails.len();
            let position = if count == 0 {
                "keine Mails".to_string()
            } else {
                format!("{} von {count}", self.selected + 1)
            };
            ui.label(position);

            // What is left: a progress bar like Outlook's while mails are fetched; otherwise nothing.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some(job_run) = &self.job_run {
                    let (done, total) = job_run.progress.get();
                    let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(160.0)
                            .desired_height(12.0),
                    );
                    ui.label(format!("{} … {done} von {total}", job_run.text()));
                } else if let Some(live) = self.live.as_ref().filter(|_| self.is_fetching() || self.is_busy()) {
                    // A circle while the server is asked; the bar only once new mails come in. A
                    // fetch that is over at once still shows for a moment.
                    let (done, total) = if self.is_fetching() {
                        live.progress.get()
                    } else {
                        (0, 0)
                    };
                    if total == 0 {
                        ui.spinner();
                        ui.label("Synchronisiere …");
                    } else {
                        ui.add(
                            egui::ProgressBar::new(done as f32 / total as f32)
                                .desired_width(160.0)
                                .desired_height(12.0),
                        );
                        ui.label(format!("Hole Mails … {done} von {total}"));
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                } else if self.signing_in_silently() {
                    ui.spinner();
                    ui.label("Anmelden …");
                } else if self.is_busy() {
                    // While the window is busy reading, the bar stands at the start; then it fills up.
                    let fraction = if self.demo_loading > 0 {
                        0.05
                    } else {
                        self.busy_fraction()
                    };
                    let bar = egui::ProgressBar::new(fraction)
                        .desired_width(160.0)
                        .desired_height(12.0);
                    ui.add(bar);
                    ui.label(self.busy_text);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                }
            });
        });
    }

    /// The version at the very right; a waiting update takes its place and opens its window.
    pub(crate) fn show_footer_version(&mut self, ui: &mut egui::Ui) {
        let label = match self.updater.poll() {
            Status::Available { version, .. } => Some(format!("Update auf {version}")),
            Status::Downloading { version, .. } => Some(format!("Lädt {version}…")),
            Status::Ready { version } => Some(format!("Neu starten für {version}")),
            _ => None,
        };
        match label {
            Some(label) => {
                if ui.small_button(label).clicked() {
                    self.update_popup.reopen();
                }
            }
            None => {
                ui.weak(format!("v{}", mailstash_core::version()));
            }
        }
    }

    /// The menu bar at the very top. "Datei" holds what is done to the whole program: opening a
    /// source, the export and quitting; "Einstellungen" is a menu of its own.
    pub(crate) fn show_menu_bar(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Datei", |ui| {
                ui.set_width(MENU_WIDTH);
                if ui.button("Inventar als CSV speichern").clicked() {
                    self.message = match std::fs::write("inventar.csv", self.session.inventory.to_csv()) {
                        Ok(()) => {
                            self.session.event("Inventar als inventar.csv gespeichert", None);
                            let path = std::path::absolute("inventar.csv").unwrap_or_else(|_| "inventar.csv".into());
                            format!("Gespeichert: {}", path.display())
                        }
                        Err(err) => {
                            let text = format!("Speichern fehlgeschlagen: {err}");
                            self.session.report(Level::Error, text.clone(), None);
                            text
                        }
                    };
                    ui.close();
                }
                ui.separator();
                if ui.button("Beenden").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            // The settings are a menu of their own, next to "Datei".
            ui.menu_button("Einstellungen", |ui| {
                ui.set_width(MENU_WIDTH);
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    for (theme, name) in [
                        (Theme::System, "System"),
                        (Theme::Light, "Hell"),
                        (Theme::Dark, "Dunkel"),
                    ] {
                        if ui.selectable_label(self.state.theme == theme, name).clicked() {
                            commands.push(Command::SetTheme(theme));
                        }
                    }
                });
                ui.separator();
                if ui.button("Postfächer…").clicked() {
                    self.open_connection();
                    ui.close();
                }
                if ui.button("Agenten-Einstellungen…").clicked() {
                    self.agent_settings_open = true;
                    ui.close();
                }
                ui.separator();
                #[cfg(debug_assertions)]
                {
                    self.show_debug_menu(ui);
                    ui.separator();
                }
                ui.scope(|ui| {
                    ui.set_min_height(UPDATES_HEIGHT);
                    self.show_updates(ui, commands);
                });
            });
            if cfg!(debug_assertions) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), show_debug_sign);
            }
        });
    }

    /// The ribbon with the large buttons.
    pub(crate) fn show_header(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        // In a narrow window the ribbon goes on in a second line instead of widening everything.
        ui.horizontal_wrapped(|ui| {
            let spacing = ui.spacing().item_spacing.x;
            self.show_mailbox_buttons(ui);
            ui.spacing_mut().item_spacing.x = spacing;
            ui.separator();
            if ribbon_button(ui, "Synchronisieren", "Neue Mails holen (F9)", sync_icon).clicked() {
                self.receive_and_wake(ui.ctx());
            }
            let (moves, forwards) = self.session.runnable_jobs();
            let how = if self.session.backend().sends() {
                "senden"
            } else {
                "Entwurf"
            };
            let hint = format!("{moves} verschieben, {forwards} weiterleiten ({how}) – danach kein Rückgängig");
            // `add_enabled`, unlike a greyed scope, leaves the line free to break.
            let run = |ui: &mut egui::Ui| ribbon_button(ui, "Jobs ausführen", &hint, run_icon);
            let clicked = ui
                .add_enabled(moves + forwards > 0 && !self.jobs_running(), run)
                .clicked();
            if clicked {
                self.start_jobs();
            }
            ui.separator();
            for redo in [false, true] {
                let (label, keys, step) = if redo {
                    ("Wiederherstellen", "Strg+Y", self.session.redo_label())
                } else {
                    ("Rückgängig", "Strg+Z", self.session.undo_label())
                };
                let hint = step
                    .as_ref()
                    .map_or_else(|| keys.to_string(), |s| format!("{s} ({keys})"));
                let icon = if redo { redo_icon } else { undo_icon };
                let button = |ui: &mut egui::Ui| ribbon_button(ui, label, &hint, icon);
                let clicked = ui.add_enabled(step.is_some(), button).clicked();
                if clicked {
                    self.step_history(redo);
                }
            }
        });
    }

    /// The update section: what is going on, and the one button that moves it on.
    pub(crate) fn show_updates(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        let status = self.updater.poll().clone();
        let mut restart = false;
        ui.horizontal(|ui| match &status {
            Status::Unavailable(_) | Status::UpToDate | Status::Idle | Status::Failed(_) => {
                if !matches!(status, Status::Unavailable(_)) && ui.button("Check for updates").clicked() {
                    self.update_popup.reopen();
                    self.updater.check();
                }
            }
            Status::Checking => {
                ui.spinner();
                ui.label("Checking for updates…");
            }
            Status::Available { version, .. } => {
                if ui.button(format!("Update to {version}…")).clicked() {
                    self.update_popup.reopen();
                    ui.close();
                }
            }
            Status::Downloading { version, .. } => {
                ui.spinner();
                ui.label(format!("Downloading {version}…"));
            }
            Status::Ready { version } => {
                if ui.button(format!("Restart to finish update to {version}")).clicked() {
                    restart = true;
                }
            }
            Status::Restarting => {
                ui.label("Restarting…");
            }
        });
        match &status {
            Status::UpToDate => {
                ui.label("Programm ist aktuell.");
            }
            Status::Failed(why) => {
                let text = format!("Update failed: {why}");
                let line = egui::RichText::new(&text).color(ui.visuals().error_fg_color);
                ui.add(egui::Label::new(line).truncate()).on_hover_text(text);
            }
            Status::Unavailable(why) => {
                let text = format!("Updates off: {why}.");
                ui.add(egui::Label::new(egui::RichText::new(&text).weak()).truncate())
                    .on_hover_text(text);
            }
            _ => {}
        }
        if !matches!(status, Status::Unavailable(_)) {
            let mut at_start = self.state.check_updates_at_start;
            if ui
                .checkbox(&mut at_start, "Check for updates when Mailstash starts")
                .changed()
            {
                commands.push(Command::SetCheckUpdatesAtStart(at_start));
            }
        }
        if restart {
            self.updater.install_and_restart();
        }
        if matches!(self.updater.status(), Status::Restarting) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// The colors of the title bar: those of the title bar of Windows 11 in the theme of the program.
struct TitleLook {
    background: egui::Color32,
    text: egui::Color32,
    hover: egui::Color32,
}

impl TitleLook {
    const CLOSE_RED: egui::Color32 = egui::Color32::from_rgb(196, 43, 28);

    fn of(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Self {
                background: egui::Color32::from_rgb(32, 32, 32),
                text: egui::Color32::WHITE,
                hover: egui::Color32::from_white_alpha(15),
            }
        } else {
            Self {
                background: egui::Color32::WHITE,
                text: egui::Color32::BLACK,
                hover: egui::Color32::from_black_alpha(26),
            }
        }
    }
}

/// The icon of the program, shrunk once to a size that stays sharp at 16 points.
fn title_icon(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    const SIZE: usize = 48;
    let id = egui::Id::unique("title_bar_icon");
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png")).ok()?;
    let (width, height) = (icon.width as usize, icon.height as usize);
    // Every new pixel is the average of the old ones it covers, with the transparency counted in.
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (x0, x1) = (x * width / SIZE, ((x + 1) * width / SIZE).max(x * width / SIZE + 1));
            let (y0, y1) = (y * height / SIZE, ((y + 1) * height / SIZE).max(y * height / SIZE + 1));
            let (mut sum, mut count) = ([0.0_f32; 4], 0.0_f32);
            for sy in y0..y1.min(height) {
                for sx in x0..x1.min(width) {
                    let at = (sy * width + sx) * 4;
                    let alpha = f32::from(icon.rgba[at + 3]);
                    for k in 0..3 {
                        sum[k] += f32::from(icon.rgba[at + k]) * alpha;
                    }
                    sum[3] += alpha;
                    count += 1.0;
                }
            }
            let alpha = sum[3] / count.max(1.0);
            for k in 0..3 {
                rgba.push(if sum[3] > 0.0 {
                    (sum[k] / sum[3]).round() as u8
                } else {
                    0
                });
            }
            rgba.push(alpha.round() as u8);
        }
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([SIZE, SIZE], &rgba);
    let texture = ctx.load_texture("title_bar_icon", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

/// The height of the title bar that replaces the one of Windows.
const TITLE_BAR_HEIGHT: f32 = 32.0;

/// The width of a button of the title bar, as in Windows.
const WINDOW_BUTTON_WIDTH: f32 = 46.0;

/// The three buttons at the right end of the title bar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowButton {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl WindowButton {
    fn label(self) -> &'static str {
        match self {
            Self::Minimize => "Fenster minimieren",
            Self::Maximize => "Fenster maximieren",
            Self::Restore => "Fenster wiederherstellen",
            Self::Close => "Fenster schließen",
        }
    }
}

/// One button of the title bar with its sign drawn by hand: the font has no such signs.
fn window_button(ui: &mut egui::Ui, kind: WindowButton) -> egui::Response {
    let size = egui::vec2(WINDOW_BUTTON_WIDTH, TITLE_BAR_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, kind.label()));
    let response = response.on_hover_text(kind.label());
    let close = kind == WindowButton::Close;
    let look = TitleLook::of(ui);
    if response.hovered() {
        let fill = if close { TitleLook::CLOSE_RED } else { look.hover };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    let color = if close && response.hovered() {
        egui::Color32::WHITE
    } else {
        look.text
    };
    let line = egui::Stroke::new(1.0, color);
    // On the middle of a pixel, so that the thin lines stay sharp.
    let c = egui::pos2(rect.center().x.round() + 0.5, rect.center().y.round() + 0.5);
    let at = |dx: f32, dy: f32| c + egui::vec2(dx, dy);
    let painter = ui.painter();
    match kind {
        WindowButton::Minimize => {
            painter.line_segment([at(-5.0, 0.0), at(5.0, 0.0)], line);
        }
        WindowButton::Maximize => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(10.0, 10.0)),
                0.0,
                line,
                egui::StrokeKind::Inside,
            );
        }
        WindowButton::Restore => {
            painter.rect_stroke(
                egui::Rect::from_min_size(at(-5.0, -2.0), egui::vec2(8.0, 8.0)),
                0.0,
                line,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([at(-2.0, -5.0), at(5.0, -5.0)], line);
            painter.line_segment([at(5.0, -5.0), at(5.0, 3.0)], line);
        }
        WindowButton::Close => {
            painter.line_segment([at(-5.0, -5.0), at(5.0, 5.0)], line);
            painter.line_segment([at(-5.0, 5.0), at(5.0, -5.0)], line);
        }
    }
    response
}

impl MailstashApp {
    /// The title bar the program draws itself, because the one of Windows has no room for a link:
    /// the name at the left, at the right the link to GitHub and then minimize, maximize and close.
    /// Dragging it moves the window, a double click maximizes it.
    pub fn show_title_bar(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let (rect, drag) = ui.allocate_exact_size(egui::vec2(width, TITLE_BAR_HEIGHT), egui::Sense::click_and_drag());
        let look = TitleLook::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.background);
        // The icon and the name as Windows shows them: 16 points, 12 from the edge.
        let mut text_left = rect.left() + 12.0;
        if let Some(icon) = title_icon(ui.ctx()) {
            let area = egui::Rect::from_min_size(egui::pos2(text_left, rect.center().y - 8.0), egui::vec2(16.0, 16.0));
            let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(icon.id(), area, whole, egui::Color32::WHITE);
            text_left = area.right() + 8.0;
        }
        ui.painter().text(
            egui::pos2(text_left, rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Mailstash",
            egui::FontId::proportional(12.0),
            look.text,
        );
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        // Added after the drag area, so that they are on top of it.
        let ctx = bar.ctx().clone();
        if window_button(&mut bar, WindowButton::Close).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let middle = if maximized {
            WindowButton::Restore
        } else {
            WindowButton::Maximize
        };
        if window_button(&mut bar, middle).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if window_button(&mut bar, WindowButton::Minimize).clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        bar.add_space(8.0);
        show_repository_link(&mut bar);
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
    }
}

/// How far into the window its edges and corners can be taken hold of.
const RESIZE_EDGE: f32 = 8.0;
const RESIZE_CORNER: f32 = 16.0;

/// Without the frame of Windows the program itself offers its edges for changing the window size.
pub(crate) fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon as Cursor, ResizeDirection as Side};
    let filling = ctx.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true));
    if filling {
        return;
    }
    let all = ctx.content_rect();
    let (left, right, top, bottom) = (all.left(), all.right(), all.top(), all.bottom());
    let (e, c) = (RESIZE_EDGE, RESIZE_CORNER);
    let area = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    // The upper corners are small: the button that closes the window sits in one of them.
    let spots = [
        (
            Side::North,
            Cursor::ResizeNorth,
            area(left + e, top, right - e, top + e),
        ),
        (
            Side::South,
            Cursor::ResizeSouth,
            area(left + c, bottom - e, right - c, bottom),
        ),
        (
            Side::West,
            Cursor::ResizeWest,
            area(left, top + e, left + e, bottom - c),
        ),
        (
            Side::East,
            Cursor::ResizeEast,
            area(right - e, top + e, right, bottom - c),
        ),
        (
            Side::NorthWest,
            Cursor::ResizeNorthWest,
            area(left, top, left + e, top + e),
        ),
        (
            Side::NorthEast,
            Cursor::ResizeNorthEast,
            area(right - e, top, right, top + e),
        ),
        (
            Side::SouthWest,
            Cursor::ResizeSouthWest,
            area(left, bottom - c, left + c, bottom),
        ),
        (
            Side::SouthEast,
            Cursor::ResizeSouthEast,
            area(right - c, bottom - c, right, bottom),
        ),
    ];
    for (index, (side, cursor, spot)) in spots.into_iter().enumerate() {
        egui::Area::new(egui::Id::unique(("resize_edge", index)))
            .order(egui::Order::Foreground)
            .fixed_pos(spot.min)
            .constrain(false)
            .show(ctx, |ui| {
                let response = ui.allocate_response(spot.size(), egui::Sense::drag());
                let held = response.is_pointer_button_down_on();
                if response.on_hover_and_drag_cursor(cursor).is_pointer_button_down_on()
                    && held
                    && ui.input(|i| i.pointer.primary_pressed())
                {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(side));
                }
            });
    }
}

/// Where the program is kept.
const REPOSITORY: &str = "https://github.com/roggiii/mailstash";

/// A small sign and "GitHub": opens the page of the program in the browser.
fn show_repository_link(ui: &mut egui::Ui) {
    let font = egui::FontId::proportional(12.0);
    let color = TitleLook::of(ui).text;
    let galley = ui.painter().layout_no_wrap("GitHub".into(), font, color);
    let icon = 14.0;
    let size = egui::vec2(icon + 5.0 + galley.size().x + 8.0, galley.size().y.max(icon) + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, "GitHub"));
    let response = response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Mailstash auf GitHub öffnen");
    let tint = if response.hovered() { OUTLOOK_BLUE } else { color };
    let painter = ui.painter();
    let area = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 4.0, rect.center().y - icon / 2.0),
        egui::vec2(icon, icon),
    );
    repository_icon(painter, area, tint);
    painter.galley(
        egui::pos2(area.right() + 5.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tint,
    );
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(REPOSITORY));
    }
}

/// Says in large letters that this is a debug build.
fn show_debug_sign(ui: &mut egui::Ui) {
    let text = egui::RichText::new(" DEBUG ")
        .size(22.0)
        .strong()
        .color(egui::Color32::WHITE)
        .background_color(ORANGE);
    ui.label(text);
}

#[cfg(test)]
mod resize_tests {
    use super::*;

    #[test]
    fn every_edge_of_the_window_starts_a_resize() {
        let mut h = egui_kittest::Harness::new_ui(|ui| resize_edges(ui.ctx()));
        h.run();
        let all = h.ctx.content_rect();
        let middle = all.center();
        for (at, side) in [
            (egui::pos2(all.left() + 3.0, middle.y), egui::ResizeDirection::West),
            (egui::pos2(all.right() - 3.0, middle.y), egui::ResizeDirection::East),
            (egui::pos2(middle.x, all.bottom() - 3.0), egui::ResizeDirection::South),
            (all.max - egui::vec2(12.0, 12.0), egui::ResizeDirection::SouthEast),
        ] {
            h.hover_at(at);
            h.step();
            h.drag_at(at);
            h.step();
            let commands = &h.output().viewport_output[&egui::ViewportId::ROOT].commands;
            assert!(
                commands.contains(&egui::ViewportCommand::BeginResize(side)),
                "{side:?}: {commands:?}"
            );
            h.drop_at(at);
            h.step();
        }
    }
}
