//! Planned jobs: running them and listing them.

use crate::*;

impl MailstashApp {
    /// The button "Jobs ausführen": the way from the plan to the mailbox. It warns about tagged
    /// mails without a folder, and on a production mailbox it asks first.
    pub(crate) fn start_jobs(&mut self) {
        match self.session.tagged_without_folder() {
            Ok(unfiled) if unfiled.is_empty() => self.continue_jobs(),
            Ok(unfiled) => {
                // These mails stay where they are: show which ones, along with the warning.
                self.flash_seconds = None;
                self.flash = Some((unfiled.iter().map(|(id, _)| id.clone()).collect(), None));
                self.unfiled_warning = Some(unfiled);
            }
            Err(err) => self.fail(Level::Error, err.to_string()),
        }
    }

    fn continue_jobs(&mut self) {
        if self.session.backend().is_production() {
            self.confirm_run = true;
        } else {
            self.run_jobs();
        }
    }

    pub(crate) fn run_jobs(&mut self) {
        if !self.mails_are_in_place() {
            return;
        }
        let selected = self.mails.get(self.selected).map(|m| m.id.clone());
        match self.session.run_jobs() {
            Ok(run) => {
                let mut note = format!(
                    "Jobs ausgeführt: {} verschoben, {} Entwurf/Entwürfe in \"{OUTBOX}\" (nicht gesendet)",
                    run.moved, run.drafts
                );
                if run.moved > 0 && !self.session.backend().keeps_moves() {
                    note.push_str(" – die PST-Datei bleibt unverändert");
                }
                self.session.event(note.clone(), None);
                // The list as it stands with this run is kept as a version of its own.
                if self.save_inventory_pdf().is_some() {
                    note.push_str(" · Inventar als PDF gespeichert");
                }
                if run.problems.is_empty() {
                    self.message = note;
                } else {
                    let problems = run.problems.join("; ");
                    self.fail(Level::Error, format!("{note} – nicht erledigt: {problems}"));
                }
                self.analysis_cache = None;
                self.reload();
                if let Some(index) = self.mails.iter().position(|m| Some(&m.id) == selected.as_ref()) {
                    self.selected = index;
                }
            }
            Err(err) => self.fail(Level::Error, err.to_string()),
        }
    }

    pub(crate) fn show_unfiled_warning(&mut self, ctx: &egui::Context) {
        let before = self.hovered_unfiled.take();
        let Some(unfiled) = &self.unfiled_warning else {
            return;
        };
        // Always this large, however many mails it names; the list scrolls.
        const SIZE: egui::Vec2 = egui::vec2(480.0, 340.0);
        let (mut go, mut cancel, mut open, mut hovered) = (false, false, None, None);
        let style = ctx.global_style();
        let frame = egui::Frame::popup(&style)
            .inner_margin(18.0)
            .corner_radius(0.0)
            .stroke(egui::Stroke::new(2.0, ORANGE));
        let modal = egui::Modal::new(egui::Id::unique("unfiled"))
            .frame(frame)
            .backdrop_color(egui::Color32::from_black_alpha(130))
            .show(ctx, |ui| {
                ui.set_min_size(SIZE);
                ui.set_max_size(SIZE);
                ui.label(
                    egui::RichText::new("Kein Verschiebeordner gewählt")
                        .color(ORANGE)
                        .size(18.0)
                        .strong(),
                );
                ui.label(format!(
                    "{} Mail(s) mit Tags haben keinen Zielordner und bleiben liegen.",
                    unfiled.len()
                ));
                ui.weak("Ein Klick auf eine Mail öffnet sie.");
                ui.separator();
                // What is left above the line and the buttons.
                let height = ui.available_height() - 48.0;
                egui::ScrollArea::vertical()
                    .id_salt("unfiled_mails")
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (id, subject) in unfiled {
                            let row = egui::Button::new(subject)
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), 28.0));
                            let row = ui.add(row);
                            row.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Öffnen: {subject}"))
                            });
                            if row.hovered() {
                                hovered = Some(id.clone());
                            }
                            if row.clicked() {
                                open = Some(id.clone());
                            }
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    go = ui.button("Trotzdem ausführen").clicked();
                    cancel = ui.button("Abbrechen").clicked();
                });
            });
        if hovered != before {
            // The list was drawn before this popup: draw again so it follows at once.
            ctx.request_repaint();
            // Bring the mail into sight, if it is not.
            if let Some(id) = &hovered {
                // From the first hover on only that mail is marked: two signals at once confuse.
                self.flash = None;
                self.reveal_mail(id);
            }
        }
        self.hovered_unfiled = hovered;
        if go || cancel || open.is_some() || modal.should_close() {
            self.hovered_unfiled = None;
            self.unfiled_warning = None;
            self.flash = None;
        }
        if go {
            self.continue_jobs();
        } else if let Some(id) = open {
            self.open_mail(&id);
        }
    }

    /// Selects this mail and blinks it a few times.
    pub(crate) fn open_mail(&mut self, id: &str) {
        let Some(index) = self.reveal_mail(id) else {
            self.fail(Level::Warning, "Die Mail ist nicht mehr in dieser Quelle".to_string());
            return;
        };
        self.selected = index;
        self.flash_seconds = None;
        self.flash = Some((vec![id.to_string()], None));
    }

    /// Brings the row of this mail into sight, in whichever folder it is, and returns its place
    /// there. The selection stays, unless the folder has to change.
    pub(crate) fn reveal_mail(&mut self, id: &str) -> Option<usize> {
        let folders = self.session.folders().unwrap_or_default();
        let (folder, index) = folders.into_iter().find_map(|folder| {
            let mails = self.session.list(&folder).ok()?;
            let index = mails.iter().position(|m| m.id == id)?;
            Some((folder, index))
        })?;
        let shown = self.tab == Tab::Mailbox && self.folder == folder;
        if self.folder != folder {
            self.folder = folder;
            self.reload();
            self.selected = index;
        }
        self.tab = Tab::Mailbox;
        if !shown || !self.rows_in_view.contains(&index) {
            self.scroll_to = Some(index);
        }
        Some(index)
    }

    pub(crate) fn show_run_question(&mut self, ctx: &egui::Context) {
        if !self.confirm_run {
            return;
        }
        let (moves, forwards) = self.session.runnable_jobs();
        let modal = egui::Modal::new(egui::Id::unique("run_jobs")).show(ctx, |ui| {
            ui.set_min_size(POPUP_SIZE);
            ui.strong("Produktivpostfach");
            ui.label(format!(
                "{moves} Mail(s) wirklich verschieben und {forwards} Weiterleitung(en) vorbereiten?"
            ));
            ui.horizontal(|ui| {
                if ui.button("Ja, ausführen").clicked() {
                    self.confirm_run = false;
                    self.session.confirm_production();
                    self.run_jobs();
                }
                if ui.button("Abbrechen").clicked() {
                    self.confirm_run = false;
                }
            });
        });
        if modal.should_close() {
            self.confirm_run = false;
        }
    }

    /// What is waiting to be done, grouped by what happens: where mails go and whom they are
    /// forwarded to.
    pub(crate) fn show_jobs(&mut self, ui: &mut egui::Ui) {
        let jobs = self.session.jobs();
        if jobs.is_empty() {
            ui.weak("Nichts vorgemerkt. Wählen Sie im Postfach einen Ordner oder eine Aktion.");
            return;
        }
        // (where the group stands, its heading, whether something is missing)
        let mut groups: BTreeMap<(u8, String), (bool, Vec<&Job>)> = BTreeMap::new();
        for job in &jobs {
            let (key, missing) = match &job.task {
                Task::Move { to, .. } => ((0, format!("Verschieben nach {}", folder_label(to))), false),
                Task::Action { name, effect } => match effect {
                    Effect::Forward { to } if to.trim().is_empty() => {
                        ((1, format!("Weiterleiten ({name}): keine Adresse hinterlegt")), true)
                    }
                    Effect::Forward { to } => ((1, format!("Weiterleiten an {} ({name})", to.trim())), false),
                    // Only forwards are jobs; the other actions work at once.
                    Effect::Inventory | Effect::Mark => continue,
                },
            };
            let group = groups.entry(key).or_default();
            group.0 = missing;
            group.1.push(job);
        }
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("jobs")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for ((_, heading), (missing, jobs)) in &groups {
                    let mut text = egui::RichText::new(format!("{heading}  –  {} Mail(s)", jobs.len()))
                        .size(15.0)
                        .strong();
                    if *missing {
                        text = text.color(ORANGE);
                    }
                    ui.label(text);
                    for job in jobs {
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            let button = ui.button("Entfernen");
                            button.widget_info(|| {
                                let name = format!("Entfernen: {} – {heading}", job.subject);
                                egui::WidgetInfo::labeled(egui::Role::Button, true, name)
                            });
                            if button.clicked() {
                                remove = Some((*job).clone());
                            }
                            ui.add(egui::Label::new(&job.subject).truncate());
                        });
                    }
                    ui.add_space(10.0);
                }
            });
        if let Some(job) = remove {
            self.remove_job(&job);
        }
    }

    pub(crate) fn remove_job(&mut self, job: &Job) {
        match &job.task {
            Task::Move { .. } => {
                self.session.drop_move(&job.mail_id);
                self.message = format!("{} – wird nicht verschoben", job.subject);
            }
            Task::Action { name, .. } => {
                // Taking an action off needs the mail itself, wherever it is in the source.
                let folders = self.session.folders().unwrap_or_default();
                let mail = folders
                    .iter()
                    .filter_map(|f| self.session.list(f).ok())
                    .flatten()
                    .find(|m| m.id == job.mail_id);
                let Some(mail) = mail else {
                    self.fail(Level::Warning, format!("{} ist nicht in dieser Quelle", job.subject));
                    return;
                };
                self.message = match self.session.toggle_tag(&mail, name) {
                    Ok(note) => format!("{} – {note}", mail.subject),
                    Err(err) => {
                        self.session.report(Level::Error, err.to_string(), None);
                        err.to_string()
                    }
                };
            }
        }
    }
}
