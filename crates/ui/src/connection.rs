//! The mailbox manager: on the left the mailboxes, on the right the settings of the chosen one.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use mailstash_connect::{
    Account, Connector, Keep, MemoryVault, Report, Settings, TestRun, Values, Vault, Verdict, new_id,
};

use crate::live::SharedConnection;
use crate::switcher::{Chosen, JOBS_FIRST};
use crate::*;

/// Height of the window's two columns: the form and some spare room.
const CONTENT_HEIGHT: f32 = 600.0;
/// Width of the window's content, and the free room left and right of it.
const CONTENT_WIDTH: f32 = 1020.0;
const SIDE_ROOM: i8 = 28;
/// Width of the list of mailboxes, and of the names in front of the boxes.
const LIST_WIDTH: f32 = 290.0;
const LABEL_WIDTH: f32 = 190.0;
/// Every box of the form is this high and reaches to the same right edge.
const BOX_HEIGHT: f32 = 30.0;
/// The buttons that stand side by side are all this wide.
const BUTTON_WIDTH: f32 = 142.0;

const NAME_FIRST: &str = "Erst jedem Postfach einen Namen geben";
const NOTHING_CHANGED: &str = "Nichts geändert";

/// How a test went: what each right gave, or why the sign-in did not work.
type Outcome = Result<Report, String>;

/// What the thread of the window brings back.
enum Done {
    Tested(Outcome),
    Opened(Result<SharedConnection, String>),
}

/// A test that is running in its own thread.
struct Running {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Done>,
}

/// The buttons of the window that act on the program around it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pressed {
    Test,
    Open,
    /// Keeps the changes and closes.
    Ok,
    /// Keeps the changes and stays open.
    Save,
    /// Closes without them.
    Cancel,
}

/// The open window.
pub(crate) struct ConnectionDialog {
    connectors: Vec<Arc<dyn Connector>>,
    settings: Settings,
    running: Option<Running>,
    outcome: Option<Outcome>,
    /// The instructions are shown in place of the form.
    reading_help: bool,
    /// The question whether to remove the chosen mailbox is open.
    removing: bool,
    /// Which mailbox is being opened.
    opening: Chosen,
    /// Where sign-ins are kept.
    vault: Arc<dyn Vault>,
    /// The mailboxes as they were last saved: "Speichern" is for what differs from them.
    saved: Vec<Account>,
    /// Opens the mailbox at the start without a window: the status line shows the bar, and the
    /// browser is never opened. When it fails, the person finds out in the log.
    silent: bool,
}

impl ConnectionDialog {
    pub(crate) fn new(path: Option<&PathBuf>) -> Self {
        let settings: Settings = path.map(|p| Settings::load(p)).unwrap_or_default();
        Self {
            connectors: mailstash_connect::all(),
            saved: settings.accounts.clone(),
            settings,
            running: None,
            outcome: None,
            reading_help: false,
            removing: false,
            opening: Chosen::default(),
            vault: Arc::new(MemoryVault::default()),
            silent: false,
        }
    }

    /// Whether the mailboxes differ from what was last saved.
    fn changed(&self) -> bool {
        self.settings.accounts != self.saved
    }

    fn account(&self) -> Option<&Account> {
        self.settings.accounts.get(self.settings.selected)
    }

    /// The kind of the chosen mailbox; the first one while nothing valid is chosen.
    fn connector(&self) -> Arc<dyn Connector> {
        let id = self.account().map_or("", |a| a.connector.as_str());
        self.connectors
            .iter()
            .find(|c| c.id() == id)
            .unwrap_or(&self.connectors[0])
            .clone()
    }

    /// Another mailbox or kind: what was found out belongs to the one before.
    fn forget_result(&mut self) {
        self.outcome = None;
        self.removing = false;
    }

    /// The mailboxes in their box, with the buttons to add and remove one below.
    fn list(&mut self, ui: &mut egui::Ui, height: f32) {
        ui.label("Eintrag auswählen:");
        let mut chosen = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            let inside = egui::vec2(ui.available_width(), height - 90.0);
            egui::ScrollArea::vertical()
                .id_salt("accounts")
                .max_height(inside.y)
                .min_scrolled_height(inside.y)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_width(inside.x);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        for (n, account) in self.settings.accounts.iter().enumerate() {
                            let kind = self.connectors.iter().find(|c| c.id() == account.connector);
                            let entry = egui::Button::selectable(n == self.settings.selected, account.title());
                            let response = ui.add(entry.truncate());
                            let about = match account.description.trim() {
                                "" => kind.map_or("", |k| k.name()),
                                text => text,
                            };
                            if response.on_hover_text(about).clicked() {
                                chosen = Some(n);
                            }
                        }
                    });
                });
        });
        if let Some(n) = chosen {
            self.settings.selected = n;
            self.forget_result();
        }
        ui.horizontal(|ui| {
            if button(ui, true, "Neues Postfach").clicked() {
                self.add();
            }
            let hint = "Nimmt das Postfach aus der Liste";
            if button(ui, self.account().is_some(), "Entfernen")
                .on_hover_text(hint)
                .clicked()
            {
                self.removing = true;
            }
        });
    }

    /// A new mailbox; the app registration of the chosen one is taken over.
    fn add(&mut self) {
        let connector = self.connector();
        let taken: Values = self.account().map_or_else(Values::new, |account| {
            ["client", "tenant"]
                .into_iter()
                .filter_map(|key| Some((key.to_string(), account.values.get(key)?.clone())))
                .collect()
        });
        self.settings.accounts.push(Account {
            connector: connector.id().into(),
            values: taken,
            id: new_id(),
            ..Account::default()
        });
        self.settings.selected = self.settings.accounts.len() - 1;
        self.reading_help = false;
        self.forget_result();
    }

    /// Takes the chosen mailbox off the list.
    fn remove(&mut self) {
        if self.settings.selected < self.settings.accounts.len() {
            self.settings.accounts.remove(self.settings.selected);
        }
        let last = self.settings.accounts.len().saturating_sub(1);
        self.settings.selected = self.settings.selected.min(last);
        self.forget_result();
    }

    /// Asks before a mailbox goes.
    fn ask_to_remove(&mut self, ctx: &egui::Context) {
        let Some(account) = self.account().filter(|_| self.removing) else {
            return;
        };
        let question = format!("Postfach {} aus der Liste entfernen?", account.title());
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("remove_account")).show(ctx, |ui| {
            ui.set_min_size(POPUP_SIZE);
            ui.label(question);
            ui.weak("Mails, Tags und Inventar bleiben erhalten.");
            space_above_buttons(ui);
            ui.horizontal(|ui| {
                yes = ui.button("Ja, entfernen").clicked();
                no = ui.button("Abbrechen").clicked();
            });
        });
        if yes {
            self.remove();
        }
        if yes || no || modal.should_close() {
            self.removing = false;
        }
    }

    /// Which kind the chosen mailbox is.
    fn kind(&mut self, ui: &mut egui::Ui, title: egui::Id, width: f32) {
        let chosen = self.connector();
        let mut picked = None;
        let combo = egui::ComboBox::from_id_salt("kind")
            .width(width)
            .selected_text(chosen.name())
            .show_ui(ui, |ui| {
                for connector in &self.connectors {
                    if ui
                        .selectable_label(connector.id() == chosen.id(), connector.name())
                        .clicked()
                    {
                        picked = Some(connector.id());
                    }
                }
            });
        combo.response.labelled_by(title);
        if let Some(id) = picked.filter(|id| *id != chosen.id())
            && let Some(account) = self.settings.accounts.get_mut(self.settings.selected)
        {
            account.switch(id);
            self.forget_result();
        }
    }

    /// The kind and the fields of the chosen mailbox, one below the other.
    fn fields(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().interact_size.y = BOX_HEIGHT;
        ui.spacing_mut().item_spacing.y = 10.0;
        if let Some(account) = self.settings.accounts.get_mut(self.settings.selected) {
            row(ui, "Name *:", |ui, title, width| {
                let edit = egui::TextEdit::singleline(&mut account.name)
                    .hint_text("Pflichtfeld")
                    .align(egui::Align2::LEFT_CENTER);
                ui.add_sized([width, BOX_HEIGHT], edit).labelled_by(title);
            });
        }
        row(ui, "Art:", |ui, title, width| self.kind(ui, title, width));
        let connector = self.connector();
        let Some(account) = self.settings.accounts.get_mut(self.settings.selected) else {
            return;
        };
        for field in connector.fields() {
            row(ui, &format!("{}:", field.label), |ui, title, width| {
                let value = account.values.entry(field.key.into()).or_default();
                let edit = egui::TextEdit::singleline(value)
                    .hint_text(field.hint)
                    .align(egui::Align2::LEFT_CENTER);
                ui.add_sized([width, BOX_HEIGHT], edit).labelled_by(title);
            });
        }
        row(ui, "Beschreibung:", |ui, title, width| {
            let edit = egui::TextEdit::multiline(&mut account.description).desired_rows(3);
            ui.add_sized([width, 2.0 * BOX_HEIGHT], edit).labelled_by(title);
        });
        row(ui, "Anmeldung:", |ui, _, _| {
            let mut stay = !account.forget_sign_in;
            let hint = "Nach dem Programmstart ohne Browser öffnen. Die Anmeldung liegt im Anmeldeinformationsspeicher von Windows";
            if ui
                .checkbox(&mut stay, "Angemeldet bleiben")
                .on_hover_text(hint)
                .changed()
            {
                account.forget_sign_in = !stay;
            }
        });
    }

    /// Every mailbox has its name; without, nothing is saved.
    fn named(&self) -> bool {
        self.settings.accounts.iter().all(|a| !a.name.trim().is_empty())
    }

    /// The setup instructions, shown instead of the form.
    fn help(&self, ui: &mut egui::Ui) {
        help_page(ui, &self.connector().help());
    }

    /// Every right with what it is for and, after a test, what came out.
    fn rights(&self, ui: &mut egui::Ui) {
        let report = self.outcome.as_ref().and_then(|o| o.as_ref().ok());
        egui::Grid::new("rights")
            .num_columns(3)
            .spacing([14.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                ui.strong("Recht");
                ui.strong("Beschreibung");
                ui.strong("Ergebnis");
                ui.end_row();
                let connector = self.connector();
                for right in connector.rights() {
                    ui.monospace(right.name);
                    ui.label(right.purpose);
                    verdict(ui, report, right.name);
                    ui.end_row();
                }
            });
    }

    /// The page of the chosen mailbox: the form, and below it the rights with their test.
    fn general(&mut self, ui: &mut egui::Ui) -> Option<Pressed> {
        let idle = self.running.is_none();
        let chosen = self.account().is_some();
        if chosen {
            ui.add_enabled_ui(idle, |ui| self.fields(ui));
            ui.separator();
        } else {
            ui.weak("Mit „Neues Postfach“ eines anlegen.");
        }
        let mut test = false;
        ui.horizontal(|ui| {
            if chosen {
                test = button(ui, idle && self.named(), "Rechte testen")
                    .on_hover_text("Meldet im Browser an und liest nur, ändert nichts")
                    .on_disabled_hover_text(NAME_FIRST)
                    .clicked();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, true, "Hilfe").clicked() {
                    self.reading_help = true;
                }
            });
        });
        if chosen {
            self.show_state(ui);
            self.rights(ui);
        }
        test.then_some(Pressed::Test)
    }

    /// The right column: a box with the mailbox, or with the instructions.
    fn details(&mut self, ui: &mut egui::Ui, height: f32) -> Option<Pressed> {
        let mut pressed = None;
        egui::Frame::group(ui.style()).inner_margin(12).show(ui, |ui| {
            let inside = egui::vec2(ui.available_width(), height - 28.0);
            let mut below = inside.y;
            if self.reading_help {
                if button(ui, true, "Zurück").clicked() {
                    self.reading_help = false;
                }
                below -= BOX_HEIGHT + ui.spacing().item_spacing.y;
            }
            // Form and instructions scroll on their own, so each keeps its place.
            egui::ScrollArea::vertical()
                .id_salt(("details", self.reading_help))
                .max_height(below)
                .min_scrolled_height(below)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_width(inside.x);
                    if self.reading_help {
                        self.help(ui);
                    } else {
                        pressed = self.general(ui);
                    }
                });
        });
        pressed
    }

    /// The buttons at the bottom right, as in other server managers.
    fn closing(&self, ui: &mut egui::Ui) -> Option<Pressed> {
        let mut pressed = None;
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), BOX_HEIGHT), right, |ui| {
            if button(ui, true, "Abbrechen")
                .on_hover_text("Schließt, ohne die Änderungen zu speichern")
                .clicked()
            {
                pressed = Some(Pressed::Cancel);
            }
            if button(ui, self.named(), "OK")
                .on_hover_text("Speichert und schließt")
                .on_disabled_hover_text(NAME_FIRST)
                .clicked()
            {
                pressed = Some(Pressed::Ok);
            }
            let hint = if self.named() { NOTHING_CHANGED } else { NAME_FIRST };
            if button(ui, self.named() && self.changed(), "Speichern")
                .on_hover_text("Speichert, das Fenster bleibt offen")
                .on_disabled_hover_text(hint)
                .clicked()
            {
                pressed = Some(Pressed::Save);
            }
            let ready = self.running.is_none() && self.account().is_some() && self.named();
            if button(ui, ready, "Postfach öffnen")
                .on_hover_text("Holt Ordner und neueste Mails. Verschoben wird erst bei „Jobs ausführen“")
                .clicked()
            {
                pressed = Some(Pressed::Open);
            }
        });
        pressed
    }

    /// The whole content of the window.
    fn show(&mut self, ui: &mut egui::Ui) -> Option<Pressed> {
        let screen = ui.ctx().content_rect();
        let width = (screen.width() - 4.0 * f32::from(SIDE_ROOM)).min(CONTENT_WIDTH);
        // Always the same size, with room to spare; only a small program window shrinks it.
        let height = (screen.height() - 180.0).clamp(240.0, CONTENT_HEIGHT);
        ui.set_width(width);
        let mut pressed = None;
        ui.horizontal(|ui| {
            ui.heading("Postfach-Manager");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("×").clicked() {
                    pressed = Some(Pressed::Cancel);
                }
            });
        });
        ui.separator();
        let row = egui::Layout::left_to_right(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(width, height), row, |ui| {
            ui.set_min_height(height);
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(LIST_WIDTH, height), column, |ui| {
                ui.set_min_size(egui::vec2(LIST_WIDTH, height));
                ui.add_enabled_ui(self.running.is_none(), |ui| self.list(ui, height));
            });
            ui.add_space(8.0);
            let rest = ui.available_width();
            ui.allocate_ui_with_layout(egui::vec2(rest, height), column, |ui| {
                pressed = self.details(ui, height).or(pressed);
            });
        });
        ui.separator();
        self.closing(ui).or(pressed)
    }

    /// Tests the rights, or with `open_mailbox` opens the mailbox.
    fn start(&mut self, ctx: &egui::Context, open_mailbox: bool) {
        let connector = self.connector();
        let values = self.account().map(|a| a.values.clone()).unwrap_or_default();
        let keep = self.account().filter(|a| !a.forget_sign_in).map(|account| Keep {
            vault: self.vault.clone(),
            id: account.id.clone(),
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, result) = mpsc::channel();
        let (ctx, stop) = (ctx.clone(), cancel.clone());
        let silent = self.silent;
        std::thread::spawn(move || {
            let open = |url: &str| {
                if silent {
                    // The kept sign-in did not work: stop instead of opening the browser unasked.
                    stop.store(true, Ordering::Relaxed);
                } else {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                ctx.request_repaint();
            };
            let run = TestRun {
                open_browser: &open,
                cancel: &stop,
            };
            // Fails only when the window was closed in the meantime.
            let done = if open_mailbox {
                let opened = connector.open(&values, &run, keep.as_ref());
                Done::Opened(opened.map(|c| Arc::new(Mutex::new(c)) as SharedConnection))
            } else {
                Done::Tested(connector.test(&values, &run))
            };
            let _ = sender.send(done);
            ctx.request_repaint();
        });
        self.forget_result();
        self.opening = self.account().map(Chosen::from).unwrap_or_default();
        self.running = Some(Running { cancel, result });
    }

    /// Takes the result over once it is there.
    fn poll(&mut self) -> Option<Done> {
        let done = self.running.as_ref()?.result.try_recv().ok()?;
        self.running = None;
        Some(done)
    }

    fn show_state(&self, ui: &mut egui::Ui) {
        if self.running.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Anmeldung läuft, gegebenenfalls im Browser …");
            });
        }
        match &self.outcome {
            Some(Ok(report)) => {
                for line in &report.lines {
                    ui.label(line);
                }
            }
            Some(Err(why)) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
            None => {}
        }
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// A button as wide as its neighbours.
fn button(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let button = egui::Button::new(text).min_size(egui::vec2(BUTTON_WIDTH, BOX_HEIGHT));
    ui.add_enabled(enabled, button)
}

/// One line of the form: the name, and a box over the rest of the width. `add` gets the id of
/// the name and the width that is left.
fn row(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui, egui::Id, f32)) {
    ui.horizontal(|ui| {
        let left = egui::Layout::left_to_right(egui::Align::Center);
        let title = ui
            .allocate_ui_with_layout(egui::vec2(LABEL_WIDTH, BOX_HEIGHT), left, |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.label(name).id
            })
            .inner;
        let width = ui.available_width();
        add(ui, title, width);
    });
}

/// The result cell of one right; a dash before a test.
fn verdict(ui: &mut egui::Ui, report: Option<&Report>, right: &str) {
    let Some(check) = report.and_then(|r| r.checks.iter().find(|c| c.right == right)) else {
        ui.weak("–");
        return;
    };
    let (text, color) = match check.verdict {
        Verdict::Ok => ("Test OK", egui::Color32::from_rgb(30, 140, 70)),
        Verdict::Failed => (check.note.as_str(), ui.visuals().error_fg_color),
        Verdict::Later => ("–", ui.visuals().weak_text_color()),
    };
    let text = egui::RichText::new(text).color(color);
    ui.scope(|ui| {
        ui.set_max_width(200.0);
        ui.add(egui::Label::new(text).wrap());
    });
}

impl MailstashApp {
    pub(crate) fn open_connection(&mut self) {
        self.connection = Some(self.new_dialog());
    }

    pub(crate) fn show_connection(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.connection.take() else {
            return;
        };
        match dialog.poll() {
            Some(Done::Tested(outcome)) => {
                self.note_test(dialog.connector().name(), &outcome);
                dialog.outcome = Some(outcome);
            }
            Some(Done::Opened(opened)) => match opened {
                // The window has done its work: the mailbox is shown at once, the mails come in.
                Ok(connection) => {
                    self.remember_opened(&dialog.opening);
                    self.switcher.opened(dialog.opening, connection.clone());
                    self.open_empty(connection, ctx);
                    return;
                }
                Err(why) => {
                    self.fail(Level::Error, format!("Postfach nicht geöffnet: {why}"));
                    if dialog.silent {
                        return;
                    }
                    dialog.outcome = Some(Err(why));
                }
            },
            None => {}
        }
        if dialog.silent {
            // No window: the bar in the status line shows how far it is.
            self.connection = Some(dialog);
            return;
        }
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(SIDE_ROOM);
        let window = egui::Modal::new(egui::Id::unique("connection_window")).frame(frame);
        let modal = window.show(ctx, |ui| dialog.show(ui));
        let mut pressed = modal.inner;
        dialog.ask_to_remove(ctx);
        // Esc closes, a click beside the window does not: it would throw the person out while
        // copying the IDs. Esc must not end a running sign-in either.
        if dialog.running.is_none() && modal.should_close() && !modal.backdrop_response.clicked() {
            pressed = Some(Pressed::Cancel);
        }
        let Some(pressed) = pressed else {
            self.connection = Some(dialog);
            return;
        };
        if pressed != Pressed::Cancel {
            self.save_connection(&dialog.settings);
            dialog.saved.clone_from(&dialog.settings.accounts);
        }
        if matches!(pressed, Pressed::Ok | Pressed::Cancel) {
            dialog.stop();
            return;
        }
        if pressed == Pressed::Save {
            self.connection = Some(dialog);
            return;
        }
        if pressed == Pressed::Open && !self.session.jobs().is_empty() {
            dialog.outcome = Some(Err(JOBS_FIRST.into()));
        } else {
            dialog.start(ctx, pressed == Pressed::Open);
        }
        self.connection = Some(dialog);
    }

    /// The result of a test goes to the status line and the log.
    fn note_test(&mut self, name: &str, outcome: &Outcome) {
        let (level, text) = if outcome.as_ref().is_ok_and(Report::passed) {
            (Level::Info, format!("Verbindungstest {name}: erfolgreich"))
        } else {
            (
                Level::Warning,
                format!("Verbindungstest {name}: nicht alles in Ordnung"),
            )
        };
        self.message = text.clone();
        self.session.report(level, text, None);
    }

    /// Opens the manager and, in it, the chosen mailbox.
    pub(crate) fn open_and_sign_in(&mut self, ctx: &egui::Context) {
        let mut dialog = self.new_dialog();
        dialog.start(ctx, true);
        self.connection = Some(dialog);
    }

    /// Whether the mailbox is being signed in to without a window.
    pub(crate) fn signing_in_silently(&self) -> bool {
        self.connection.as_ref().is_some_and(|d| d.silent)
    }

    /// Opens the chosen mailbox on its kept sign-in without showing the manager.
    pub(crate) fn open_silently(&mut self, ctx: &egui::Context) {
        let mut dialog = self.new_dialog();
        dialog.silent = true;
        dialog.start(ctx, true);
        self.connection = Some(dialog);
    }

    fn new_dialog(&self) -> ConnectionDialog {
        let mut dialog = ConnectionDialog::new(self.connection_path.as_ref());
        dialog.vault = self.vault.clone();
        dialog
    }

    /// Saves the mailboxes. The kept sign-in of one that is gone or no longer wants it is removed.
    pub(crate) fn save_connection(&mut self, settings: &Settings) {
        let Some(path) = &self.connection_path else {
            return;
        };
        for old in Settings::load(path).accounts {
            if !settings.accounts.iter().any(|a| a.id == old.id && !a.forget_sign_in) {
                self.vault.forget(&old.id);
            }
        }
        if let Err(err) = settings.save(path) {
            self.fail(Level::Error, format!("Verbindung nicht gespeichert: {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use mailstash_connect::{Check, Help};

    use super::*;

    /// The window after a test, with every kind of result; the fonts must have all its characters.
    #[test]
    fn every_verdict_and_the_help_can_be_drawn() {
        let mut dialog = ConnectionDialog::new(None);
        dialog.add();
        let checks = [
            ("User.Read", Verdict::Ok),
            ("Mail.Read.Shared", Verdict::Failed),
            ("Mail.ReadWrite.Shared", Verdict::Later),
        ]
        .map(|(right, verdict)| Check {
            right,
            verdict,
            note: "Notiz".into(),
        });
        dialog.outcome = Some(Ok(Report {
            lines: vec!["Angemeldet als person@example.invalid".into()],
            checks: checks.into(),
        }));
        let help: Vec<Help> = dialog.connectors.iter().map(|c| c.help()).collect();
        let mut h = Harness::builder()
            .with_size(egui::vec2(800.0, 4000.0))
            .build_ui(move |ui| {
                for page in &help {
                    help_page(ui, page);
                }
                dialog.rights(ui);
                dialog.show_state(ui);
            });
        h.run();
        for text in ["Test OK", "Notiz", "–"] {
            assert!(h.query_all_by_label(text).next().is_some(), "{text}");
        }
    }

    #[test]
    fn a_new_mailbox_takes_the_registration_over_and_can_be_removed() {
        let mut dialog = ConnectionDialog::new(None);
        dialog.add();
        let first = &mut dialog.settings.accounts[0].values;
        first.insert("client".into(), "app".into());
        first.insert("mailbox".into(), "a@example.invalid".into());
        dialog.add();
        assert_eq!(dialog.settings.selected, 1);
        let second = &dialog.settings.accounts[1].values;
        assert_eq!(second.get("client").map(String::as_str), Some("app"));
        assert!(!second.contains_key("mailbox"));
        dialog.remove();
        assert_eq!(dialog.settings.accounts.len(), 1);
        assert_eq!(dialog.settings.selected, 0);
    }

    /// The mailbox that is opened at the start has no window: while it signs in the dialog only
    /// waits and the bar runs; when it fails there is a note and no window.
    #[test]
    fn a_silent_sign_in_shows_no_window_and_ends_with_a_note_when_it_fails() {
        let ctx = egui::Context::default();
        let mut app = MailstashApp::default();
        let (sender, result) = mpsc::channel();
        let mut dialog = ConnectionDialog::new(None);
        dialog.silent = true;
        dialog.running = Some(Running {
            cancel: Arc::default(),
            result,
        });
        app.connection = Some(dialog);
        let frame = |app: &mut MailstashApp| {
            let mut out = ctx.run_ui(Default::default(), |ui| app.show_connection(ui.ctx()));
            out.textures_delta.clear();
        };
        frame(&mut app);
        assert!(app.connection.is_some(), "still signing in");
        assert!(app.signing_in_silently(), "the bar runs");
        assert!(ctx.memory(|m| m.top_modal_layer()).is_none(), "no window is open");
        sender.send(Done::Opened(Err("abgelaufen".into()))).unwrap();
        frame(&mut app);
        assert!(app.connection.is_none(), "nothing is left open");
        assert!(
            app.message.contains("Postfach nicht geöffnet: abgelaufen"),
            "{}",
            app.message
        );
    }
}
