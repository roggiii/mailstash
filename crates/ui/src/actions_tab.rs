//! The actions tab and its windows.

use crate::*;

/// The action being filled in in its window.
pub(crate) struct ActionDialog {
    /// The name it had, when it is an existing one.
    pub(crate) original: Option<String>,
    pub(crate) action: ActionDef,
    /// Why it cannot be saved as it is; empty while nothing is wrong.
    pub(crate) problem: String,
}

/// How wide the card of one action is at most.
pub(crate) const ACTION_CARD_WIDTH: f32 = 620.0;

/// What an action does, as one line of its card.
pub(crate) fn effect_summary(effect: &Effect) -> String {
    match effect {
        Effect::Mark => "Nur markieren".into(),
        Effect::Forward { to } if to.trim().is_empty() => "Weiterleiten (noch ohne Adresse)".into(),
        Effect::Forward { to } => format!("Weiterleiten an {to}"),
        Effect::Inventory => "Ins Inventar".into(),
    }
}

/// The fields of one action, each with its name in front.
pub(crate) fn edit_action(ui: &mut egui::Ui, action: &mut ActionDef) {
    let label = |e: &Effect| match e {
        Effect::Mark => "nur markieren",
        Effect::Forward { .. } => "weiterleiten",
        Effect::Inventory => "ins Inventar",
    };
    // The same width for the names in both parts, so that the boxes stand in one line.
    let grid = |id: &str| {
        egui::Grid::new(id)
            .num_columns(2)
            .min_col_width(120.0)
            .spacing([14.0, 10.0])
    };
    grid("action").show(ui, |ui| {
        let title = ui.label("Name").id;
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut action.color);
            ui.add(egui::TextEdit::singleline(&mut action.name).desired_width(240.0))
                .labelled_by(title);
        });
        ui.end_row();

        let title = ui.label("Beschreibung").id;
        let field = egui::TextEdit::multiline(&mut action.description)
            .hint_text("Wofür ist diese Aktion?")
            .desired_rows(2)
            .desired_width(440.0);
        ui.add(field).labelled_by(title);
        ui.end_row();

        let title = ui.label("Löst aus").id;
        let combo = egui::ComboBox::from_id_salt("effect")
            .width(180.0)
            .selected_text(label(&action.effect))
            .show_ui(ui, |ui| {
                for effect in [Effect::Forward { to: String::new() }, Effect::Inventory, Effect::Mark] {
                    let chosen = label(&action.effect) == label(&effect);
                    if ui.selectable_label(chosen, label(&effect)).clicked() && !chosen {
                        action.effect = effect;
                    }
                }
            });
        combo.response.labelled_by(title);
        ui.end_row();
    });
    ui.add_space(10.0);

    // What goes into the mail stands apart. Only a forwarding action shows it; the part keeps its
    // room, so the window stays the same size when something else is chosen.
    let forwards = matches!(action.effect, Effect::Forward { .. });
    ui.scope(|ui| {
        if !forwards {
            ui.set_invisible();
        }
        ui.separator();
        ui.strong("E-Mail-Inhalt");
        ui.add_space(6.0);
        grid("action_mail").show(ui, |ui| {
            let title = ui.label("Weiterleiten an").id;
            let mut unused = String::new();
            let to = match &mut action.effect {
                Effect::Forward { to } => to,
                _ => &mut unused,
            };
            let field = egui::TextEdit::singleline(to)
                .hint_text("E-Mail-Adresse")
                .desired_width(360.0);
            ui.add(field).labelled_by(title);
            ui.end_row();

            let title = ui.label("Betreff").id;
            let field = egui::TextEdit::singleline(&mut action.subject)
                .hint_text("leer = WG: + originaler Betreff")
                .desired_width(420.0);
            ui.add(field)
                .labelled_by(title)
                .on_hover_text("{Betreff} setzt den originalen Betreff ein, z. B. „Beleg: {Betreff}“");
            ui.end_row();

            let title = ui.label("Mein Text").id;
            let field = egui::TextEdit::multiline(&mut action.text)
                .hint_text("Steht über der weitergeleiteten Mail")
                .desired_rows(4)
                .desired_width(420.0);
            ui.add(field).labelled_by(title);
            ui.end_row();
        });
    });
}

impl MailstashApp {
    /// The editor for the person's actions. Changes count once they are saved.
    pub(crate) fn show_actions(&mut self, ui: &mut egui::Ui) {
        ui.weak(
            "Eine Aktion ist eine Marke an der Mail, die etwas auslöst. Weiterleiten sendet die Mail bei \
             \"Jobs ausführen\" ab.",
        );
        // The cards only show; everything is changed in the window.
        let (mut edit, mut delete) = (None, None);
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 40.0).max(80.0))
            .show(ui, |ui| {
                let width = ui.available_width().min(ACTION_CARD_WIDTH);
                for (i, action) in self.session.actions.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        egui::Frame::group(ui.style()).inner_margin(12).show(ui, |ui| {
                            ui.set_width(width);
                            ui.horizontal(|ui| {
                                let (dot, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                                let [r, g, b] = action.color;
                                ui.painter()
                                    .circle_filled(dot.center(), 7.0, egui::Color32::from_rgb(r, g, b));
                                ui.strong(&action.name);
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Löschen").clicked() {
                                        delete = Some(action.name.clone());
                                    }
                                    if ui.button("Bearbeiten").clicked() {
                                        edit = Some(action.clone());
                                    }
                                });
                            });
                            ui.label(effect_summary(&action.effect));
                            if matches!(action.effect, Effect::Forward { .. }) {
                                let subject = match action.subject.trim() {
                                    "" => "WG: + originaler Betreff",
                                    own => own,
                                };
                                ui.label(format!("Betreff: {subject}"));
                                if !action.text.trim().is_empty() {
                                    ui.weak(&action.text);
                                }
                            }
                            if !action.description.is_empty() {
                                ui.weak(&action.description);
                            }
                        });
                    });
                    // Air between the cards.
                    ui.add_space(14.0);
                }
            });
        if let Some(action) = edit {
            self.action_dialog = Some(ActionDialog {
                original: Some(action.name.clone()),
                action,
                problem: String::new(),
            });
        }
        if delete.is_some() {
            self.delete_question = delete;
        }
        if ui.button("Neue Aktion").clicked() {
            self.action_dialog = Some(ActionDialog {
                original: None,
                action: ActionDef {
                    color: [110, 110, 110],
                    ..ActionDef::default()
                },
                problem: String::new(),
            });
        }
    }

    /// The window in which an action is filled in, a new one or an existing one. Saving takes
    /// effect at once.
    pub(crate) fn show_action_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.action_dialog else {
            return;
        };
        let new = dialog.original.is_none();
        let (mut save, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("action_dialog")).show(ctx, |ui| {
            ui.set_width(ACTION_CARD_WIDTH);
            ui.heading(if new { "Neue Aktion" } else { "Aktion bearbeiten" });
            ui.add_space(8.0);
            edit_action(ui, &mut dialog.action);
            ui.add_space(8.0);
            // Always a line, so the window does not grow when something is missing.
            ui.colored_label(ui.visuals().error_fg_color, dialog.problem.as_str());
            ui.horizontal(|ui| {
                save = ui.button(if new { "Hinzufügen" } else { "Speichern" }).clicked();
                cancel = ui.button("Abbrechen").clicked();
            });
        });
        if save {
            let mut action = dialog.action.clone();
            action.name = action.name.trim().to_string();
            if let Effect::Forward { to } = &mut action.effect {
                *to = to.trim().to_string();
            }
            let mut list = self.session.actions.clone();
            let place = dialog
                .original
                .as_ref()
                .and_then(|old| list.iter().position(|a| a.name == *old));
            match place {
                Some(i) => list[i] = action.clone(),
                None => list.push(action.clone()),
            }
            // Mails that carry the action keep it under its new name.
            let renames: Vec<(&str, &str)> = dialog
                .original
                .iter()
                .map(|old| (old.as_str(), action.name.as_str()))
                .collect();
            match self.session.set_actions(list, &renames) {
                Ok(()) => {
                    let word = if new { "angelegt" } else { "geändert" };
                    self.message = format!("Aktion {word}: {}", action.name);
                    self.session.event(self.message.clone(), None);
                    self.action_dialog = None;
                }
                Err(err) => dialog.problem = err,
            }
        } else if cancel || modal.should_close() {
            self.action_dialog = None;
        }
    }

    /// Asks before an action is removed.
    pub(crate) fn show_delete_question(&mut self, ctx: &egui::Context) {
        let Some(name) = self.delete_question.clone() else {
            return;
        };
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("delete_action")).show(ctx, |ui| {
            ui.set_min_size(POPUP_SIZE);
            ui.label(format!(
                "Aktion \"{name}\" löschen? Die Marke verschwindet von allen Mails."
            ));
            space_above_buttons(ui);
            ui.horizontal(|ui| {
                yes = ui.button("Ja, löschen").clicked();
                no = ui.button("Abbrechen").clicked();
            });
        });
        if yes {
            let mut list = self.session.actions.clone();
            list.retain(|a| a.name != name);
            self.message = match self.session.set_actions(list, &[]) {
                Ok(()) => format!("Aktion gelöscht: {name}"),
                Err(err) => err,
            };
            self.session.event(self.message.clone(), None);
        }
        if yes || no || modal.should_close() {
            self.delete_question = None;
        }
    }
}
