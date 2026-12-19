//! The mailbox tab: its columns, the keys and what a click on a mail does.

use crate::*;

/// The line between two columns that can be dragged; three little dots in the middle show it.
fn column_grip(ui: &mut egui::Ui, column_height: f32, height: f32) -> egui::Response {
    let (grip, response) = ui.allocate_exact_size(egui::vec2(COLUMN_GRIP, column_height), egui::Sense::drag());
    let response = response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let line = if response.dragged() || response.hovered() {
        OUTLOOK_BLUE
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    };
    ui.painter()
        .vline(grip.center().x, grip.y_range(), egui::Stroke::new(1.0, line));
    let middle = grip.center().y.min(grip.top() + height / 2.0);
    for dy in [-8.0, 0.0, 8.0] {
        ui.painter()
            .circle_filled(egui::pos2(grip.center().x, middle + dy), 1.5, line);
    }
    response
}

/// The reading of one mail kept between frames.
pub(crate) struct AnalysisCache {
    pub(crate) mail_id: String,
    pub(crate) result: Invoice,
}

impl MailstashApp {
    pub(crate) fn run_action(&mut self, action: Action) {
        let Some(mail) = self.mails.get(self.selected).cloned() else {
            return;
        };
        match self.session.act(&mail, action) {
            Ok(entry) => {
                self.message = if entry.applied {
                    format!("OK: {} – {}", mail.subject, entry.note)
                } else {
                    format!("{} – {}", mail.subject, entry.note)
                };
                self.reload();
                if self.selected + 1 < self.mails.len() {
                    self.selected += 1;
                }
            }
            Err(err) => self.fail(Level::Error, err.to_string()),
        }
    }

    pub(crate) fn handle_shortcuts(&mut self, ui: &egui::Ui) {
        if ui.ctx().egui_wants_keyboard_input() || modal_open(ui.ctx()) {
            return;
        }
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        if pressed(egui::Key::ArrowDown) || pressed(egui::Key::J) {
            self.selected = (self.selected + 1).min(self.mails.len().saturating_sub(1));
        }
        if pressed(egui::Key::ArrowUp) || pressed(egui::Key::K) {
            self.selected = self.selected.saturating_sub(1);
        }
        self.keep_selected_in_view();
        // "I" is the keyboard way to the first action that reads the mail onto the inventory list.
        if pressed(egui::Key::I)
            && let Some(name) = self.inventory_action()
        {
            self.toggle_tag(self.selected, &name);
        }
        if pressed(egui::Key::S) {
            self.run_action(Action::Skip);
        }
        if pressed(egui::Key::U) {
            self.step_history(false);
        }
    }

    /// The list follows the keys: a selection that left the visible rows is scrolled back to the
    /// nearest edge, so the row ends up at the bottom when going down and at the top when going up.
    fn keep_selected_in_view(&mut self) {
        // Only when the selection moved: the person who scrolls with the wheel must not be pulled
        // back to the selected row.
        if std::mem::replace(&mut self.followed, self.selected) == self.selected {
            return;
        }
        let rows = self.rows_in_view.clone();
        if rows.is_empty() || rows.contains(&self.selected) {
            return;
        }
        self.scroll_to = Some(if self.selected < rows.start {
            self.selected
        } else {
            (self.selected + 1).saturating_sub(rows.len())
        });
    }

    pub(crate) fn show_mailbox(&mut self, ui: &mut egui::Ui) {
        let selected = self.mails.get(self.selected).cloned();
        if let Some(m) = &selected
            && self.shown_mail != m.id
        {
            self.shown_mail.clone_from(&m.id);
            // Show the PDF first: the first attachment is often a logo or signature picture.
            self.pdf_attachment = m.attachments.iter().position(|a| a.data.is_some()).unwrap_or(0);
            self.pdf_page = 0;
        }
        self.handle_shortcuts(ui);
        // The mail is only read for the inventory when it carries the tag for that.
        let selected = self.mails.get(self.selected).cloned();
        let wants_inventory = selected.as_ref().is_some_and(|m| self.session.wants_inventory(&m.id));
        let inventory_action = self.inventory_action();
        // The positions are always shown; before the mail is on the list they are only a preview.
        let analysis = selected.as_ref().map(|m| self.cached_assess(m));

        let height = (ui.available_height() - 8.0).max(160.0);
        // The list keeps a fixed width (all tags in one line), so the tags never wrap; the other two
        // columns share what is left. Only when those would get too narrow (half a screen) does the
        // list give up some of its width, so that nothing sticks out of the window.
        let gap = ui.spacing().item_spacing.x;
        let total = ui.available_width();
        let narrow = total < MAIL_LIST_WIDTH + FOLDER_WIDTH + 2.0 * MIN_COLUMN + 40.0;
        let min_column = if narrow { 132.0 } else { MIN_COLUMN };
        let gaps = 5.0 * gap + 2.0 * COLUMN_GRIP;
        let base = if narrow { NARROW_FOLDER_WIDTH } else { FOLDER_WIDTH };
        let fixed = base + gaps;
        // Never below nothing: a window can come back tiny, and a negative width is a crash.
        let list_width = MAIL_LIST_WIDTH.min(total - 2.0 * min_column - fixed).max(0.0);
        // Between the preview and the inventory column sits a grip the width of a few pixels.
        let rest = (total - list_width - fixed).max(2.0 * min_column);
        // The two are split as if the folder column had its usual width. What the person adds to
        // or takes from that column comes out of the mail preview only: the inventory stays.
        let split_width = (rest * self.column_split).clamp(min_column, rest - min_column);
        let folder_room = (base + split_width - min_column).max(NARROW_FOLDER_WIDTH);
        let folder_width = if narrow {
            base
        } else {
            self.folder_width.clamp(NARROW_FOLDER_WIDTH, folder_room)
        };
        let preview_width = split_width + base - folder_width;
        let inventory_width = rest - split_width;
        // A row of columns is only as high as a line unless the columns are given their height.
        let column_height = ui.available_height();
        // A position the person clicked in the inventory column: (index among the mail's rows, description, strike?).
        let mut strike: Option<(usize, String, bool)> = None;
        // A position of the person's own, from the form beside it.
        let mut add: Option<Action> = None;
        ui.horizontal_top(|ui| {
            let column = |ui: &mut egui::Ui, width: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, column_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.set_max_width(width);
                        add(ui);
                    },
                );
            };
            // A line in the gap after a column sets it apart from the next one.
            let divider = |ui: &egui::Ui| {
                let x = ui.cursor().left() - gap / 2.0;
                let y = ui.cursor().top();
                ui.painter()
                    .vline(x, y..=y + column_height, ui.visuals().widgets.noninteractive.bg_stroke);
            };
            column(ui, list_width, &mut |ui| self.show_mail_list(ui, height));
            divider(ui);
            column(ui, folder_width, &mut |ui| self.show_folders(ui, height));
            let response = column_grip(ui, column_height, height);
            if response.dragged() && !narrow {
                self.folder_width = (folder_width + response.drag_delta().x).clamp(NARROW_FOLDER_WIDTH, folder_room);
            }
            if response.drag_stopped() {
                self.save_layout();
            }
            let Some(mail) = selected else {
                return;
            };
            column(ui, preview_width, &mut |ui| self.show_original(ui, &mail, height));
            let response = column_grip(ui, column_height, height);
            if response.dragged() {
                // Not so far that the preview gets too narrow beside a wide folder column.
                let least = ((min_column + folder_width - base) / rest).clamp(0.2, 0.8);
                self.column_split = ((split_width + response.drag_delta().x) / rest).clamp(least, 0.8);
            }
            if response.drag_stopped() {
                self.save_layout();
            }
            column(ui, inventory_width, &mut |ui| {
                let Some(invoice) = &analysis else {
                    return;
                };
                let rows = self.session.inventory.preview(&mail, invoice);
                let listed = wants_inventory && self.session.inventory.has_mail(&mail.id);
                let list = ListState {
                    listed,
                    action: inventory_action.as_deref(),
                };
                let click = Self::show_analysis(ui, &mail, &rows, list, &mut self.item_form, height);
                if let Some(index) = click.strike {
                    strike = Some((index, rows[index].description.clone(), !rows[index].skipped));
                }
                add = click.add;
            });
        });
        if let Some(action) = add
            && let Some(mail) = self.mails.get(self.selected).cloned()
        {
            self.message = match self.session.act(&mail, action) {
                Ok(entry) => format!("{} - {}", mail.subject, entry.note),
                Err(err) => {
                    self.session.report(Level::Error, err.to_string(), None);
                    err.to_string()
                }
            };
        }
        if let Some((index, description, skipped)) = strike
            && let Some(mail) = self.mails.get(self.selected).cloned()
        {
            let action = Action::SetItemSkipped {
                index,
                description,
                skipped,
            };
            self.message = match self.session.act(&mail, action) {
                Ok(entry) => format!("{} - {}", mail.subject, entry.note),
                Err(err) => {
                    self.session.report(Level::Error, err.to_string(), None);
                    err.to_string()
                }
            };
        }
    }

    /// Keeps the dividers in this file (the app chooses it at start; tests choose their own).
    pub fn set_layout_file(&mut self, path: &std::path::Path) {
        self.layout_path = Some(path.to_path_buf());
    }

    /// Reads the saved position of the dividers; a missing or damaged file leaves the defaults.
    pub fn load_layout(&mut self) {
        let Some(path) = &self.layout_path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        if let Ok(layout) = serde_json::from_str::<serde_json::Value>(&text) {
            let get = |key: &str| layout.get(key).and_then(serde_json::Value::as_f64).map(|v| v as f32);
            if let Some(v) = get("split").filter(|v| (0.15..=0.85).contains(v)) {
                self.split = v;
            }
            if let Some(v) = get("column_split").filter(|v| (0.2..=0.8).contains(v)) {
                self.column_split = v;
            }
            if let Some(v) = get("folder_width").filter(|v| (NARROW_FOLDER_WIDTH..=2000.0).contains(v)) {
                self.folder_width = v;
            }
        }
    }

    /// Keeps the position of the dividers; called when a drag ends.
    pub fn save_layout(&self) {
        if let Some(path) = &self.layout_path {
            let json = serde_json::json!({
                "split": self.split,
                "column_split": self.column_split,
                "folder_width": self.folder_width,
            });
            let _ = std::fs::write(path, json.to_string());
        }
    }

    /// `Session::assess`, remembered for the open mail: reading a large invoice takes a moment, and
    /// the window is redrawn many times a second. The reading is repeated when the mail changes.
    pub(crate) fn cached_assess(&mut self, mail: &Mail) -> Invoice {
        if let Some(c) = &self.analysis_cache
            && c.mail_id == mail.id
        {
            return c.result.clone();
        }
        let result = self.session.assess(mail);
        self.analysis_cache = Some(AnalysisCache {
            mail_id: mail.id.clone(),
            result: result.clone(),
        });
        result
    }

    /// Takes a row off the inventory list by striking it through: it stays with its mail, where the
    /// inventory column shows it with the red cross and a click takes it back. Goes through the
    /// session, so the decision is in the log.
    pub(crate) fn strike_row(&mut self, row: usize) {
        let Some(item) = self.session.inventory.items.get(row).cloned() else {
            return;
        };
        let index = self.session.inventory.items[..row]
            .iter()
            .filter(|i| i.mail_id == item.mail_id)
            .count();
        // A position of the person's own is taken off for good; one from the invoice is struck through.
        let action = if item.manual {
            Action::RemoveItem {
                index,
                description: item.description.clone(),
            }
        } else {
            Action::SetItemSkipped {
                index,
                description: item.description.clone(),
                skipped: true,
            }
        };
        match self.mails.iter().find(|m| m.id == item.mail_id).cloned() {
            Some(mail) => {
                self.message = match self.session.act(&mail, action) {
                    Ok(entry) => format!("{} - {}", mail.subject, entry.note),
                    Err(err) => {
                        self.session.report(Level::Error, err.to_string(), None);
                        err.to_string()
                    }
                };
            }
            // The mail is not in this folder's list: the flag is set directly.
            None => {
                let before = self.session.inventory.items.clone();
                if item.manual {
                    self.session.inventory.items.remove(row);
                } else {
                    self.session.inventory.items[row].skipped = true;
                }
                self.session.save_inventory();
                self.message = format!("Position gestrichen: {}", item.description);
                let message = self.message.clone();
                self.session
                    .remember_inventory(before, &item.mail_id, &item.description, &message);
            }
        }
    }

    /// The first action that reads a mail onto the inventory list.
    pub(crate) fn inventory_action(&self) -> Option<String> {
        let mut actions = self.session.actions.iter();
        actions.find(|a| a.effect == Effect::Inventory).map(|a| a.name.clone())
    }

    /// Clicks the action `name` of the mail at `index` of the list: on if it was off, off if it
    /// was on. What the action does happens right away.
    pub fn toggle_tag(&mut self, index: usize, name: &str) {
        let Some(mail) = self.mails.get(index).cloned() else {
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
