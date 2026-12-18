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
        self.show_switch_question(ui.ctx());
        if std::mem::take(&mut self.reopen) {
            self.reopen_last(ui.ctx());
        }
        self.show_connection(ui.ctx());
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
                } else if let Some(live) = self.live.as_ref().filter(|_| self.is_fetching()) {
                    let (done, total) = live.progress.get();
                    let (fraction, text) = if total == 0 {
                        // The list is not known yet: the bar fills up on its own, never quite.
                        (Some(self.busy_fraction().min(0.9)), "Hole Mails …".to_string())
                    } else {
                        (
                            Some(done as f32 / total as f32),
                            format!("Hole Mails … {done} von {total}"),
                        )
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction.unwrap_or(0.0))
                            .desired_width(160.0)
                            .desired_height(12.0),
                    );
                    ui.label(text);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                } else if self.signing_in_silently() {
                    // Nothing to count while signing in: the bar fills up on its own, never quite.
                    let fraction = self.busy_fraction().min(0.9);
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_width(160.0)
                            .desired_height(12.0),
                    );
                    ui.label("Anmelden …");
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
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

    /// The version at the very right; a waiting update takes its place.
    pub(crate) fn show_footer_version(&mut self, ui: &mut egui::Ui) {
        match self.updater.poll().clone() {
            Status::Available { version, .. } => {
                if ui.small_button(format!("Update auf {version}")).clicked() {
                    self.updater.download(true);
                }
            }
            Status::Downloading { version } => {
                ui.weak(format!("Lädt {version}…"));
            }
            Status::Ready { version } => {
                if ui.small_button(format!("Neu starten für {version}")).clicked() {
                    self.updater.install_and_restart();
                }
            }
            _ => {
                ui.weak(format!("v{}", mailstash_core::version()));
            }
        }
        if matches!(self.updater.status(), Status::Restarting) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The menu bar at the very top. "Datei" holds what is done to the whole program: opening a
    /// source, the demo mailbox, the export and quitting; "Einstellungen" is a menu of its own.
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
                self.show_mcp_setting(ui, commands);
                ui.separator();
                if ui.button("Postfach-Verbindung…").clicked() {
                    self.open_connection();
                    ui.close();
                }
                ui.separator();
                ui.scope(|ui| {
                    ui.set_min_height(UPDATES_HEIGHT);
                    self.show_updates(ui, commands);
                });
            });
            // What protects the mailbox stays in sight: test or production, and the live switch.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.show_mode(ui);
            });
        });
    }

    /// The switch for the MCP server, and the line that connects Claude Code to it.
    fn show_mcp_setting(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        ui.horizontal(|ui| {
            let mut on = self.state.mcp;
            let hint = "Eine KI auf diesem Rechner darf Mails lesen, zeigen und vorbereiten, aber keine Jobs ausführen";
            if ui
                .checkbox(&mut on, "MCP-Server (KI-Zugriff)")
                .on_hover_text(hint)
                .changed()
            {
                commands.push(Command::SetMcp(on));
            }
            if let Some(server) = &self.mcp_server
                && ui
                    .button("Befehl kopieren")
                    .on_hover_text("Verbindet Claude Code mit Mailstash (enthält den Zugangsschlüssel)")
                    .clicked()
            {
                ui.ctx().copy_text(server.connect_command());
            }
        });
    }

    /// Test or production. Laid out from the right.
    pub(crate) fn show_mode(&mut self, ui: &mut egui::Ui) {
        let (text, color) = if self.session.backend().is_production() {
            (" PRODUKTIV ", egui::Color32::RED)
        } else {
            (" Test ", egui::Color32::from_rgb(30, 120, 60))
        };
        ui.label(
            egui::RichText::new(text)
                .color(egui::Color32::WHITE)
                .background_color(color),
        )
        .on_hover_text(self.session.backend().label());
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
            let hint = format!("{moves} verschieben, {forwards} weiterleiten (Entwurf) – danach kein Rückgängig");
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
                    self.updater.check();
                }
            }
            Status::Checking => {
                ui.spinner();
                ui.label("Checking for updates…");
            }
            Status::Available { version, .. } => {
                if ui.button(format!("Update to {version} and restart")).clicked() {
                    self.updater.download(true);
                }
            }
            Status::Downloading { version } => {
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
