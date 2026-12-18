//! The button of the mailbox manager in the ribbon, and the quick change between mailboxes.
//!
//! A mailbox that was opened stays signed in while the program runs, so going back to it does not
//! need the browser again. Nothing of that is written anywhere.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError, mpsc};

use mailstash_connect::{Account, Settings};
use serde_json::{Value, json};

use crate::live::{Fetch, SharedConnection, fetch};
use crate::*;

/// The button keeps this width, whatever name stands under it.
const BUTTON_WIDTH: f32 = 112.0;

/// Which mailbox is meant: what finds its connection, and what it is called.
#[derive(Clone, Default)]
pub(crate) struct Chosen {
    id: String,
    key: String,
    name: String,
}

impl From<&Account> for Chosen {
    fn from(account: &Account) -> Self {
        Self {
            id: account.id.clone(),
            key: key(account),
            name: account.title().into(),
        }
    }
}

/// The id of the test server in place of a mailbox; it is never saved.
const TEST_SERVER_ID: &str = "test-server";

/// Open jobs belong to the mailbox they were made in and are not kept when another one is opened.
pub(crate) const JOBS_FIRST: &str = "Erst die offenen Jobs ausführen oder rückgängig machen";

#[derive(Default)]
pub(crate) struct Switcher {
    /// The connections that are signed in, by [`key`].
    opened: HashMap<String, SharedConnection>,
    /// The mailbox that is shown.
    current: Option<Chosen>,
    /// Asked for over MCP, done with the next frame.
    wanted: Option<usize>,
    sync_wanted: bool,
    /// A change that is fetching.
    running: Option<(Chosen, mpsc::Receiver<Fetch>)>,
    /// The change the person asked for while jobs are open: they are asked first, as the jobs
    /// would be thrown away.
    question: Option<Switch>,
}

/// What the person wants to change to.
#[derive(Clone, Copy)]
pub(crate) enum Switch {
    /// The mailbox at this place of the list.
    Mailbox(usize),
    /// The test mails.
    Demo,
    /// The slow server with invented mails.
    TestServer,
}

impl Switcher {
    /// A mailbox was just opened.
    pub(crate) fn opened(&mut self, chosen: Chosen, connection: SharedConnection) {
        self.opened.insert(chosen.key.clone(), connection);
        self.current = Some(chosen);
        self.running = None;
    }
}

/// What has to be the same for a connection to be used again.
fn key(account: &Account) -> String {
    format!("{}|{}|{:?}", account.connector, account.name, account.values)
}

impl MailstashApp {
    /// The two buttons: the manager, and beside it the small arrow with the mailboxes.
    pub(crate) fn show_mailbox_buttons(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.x = 1.0;
        let hint = "Postfach-Manager öffnen";
        let manager = ribbon_button_wide(ui, BUTTON_WIDTH, "Postfächer", hint, mailboxes_icon);
        if manager.clicked() {
            self.open_connection();
        }
        let arrow = drop_button(ui, "Postfach wechseln");
        let mut chosen = None;
        let mut load_demo = false;
        let mut test_server = false;
        // Centred under both buttons, and as wide as the longest name needs.
        let both = manager.rect.union(arrow.rect);
        let list = egui::Popup::menu(&arrow).anchor(both).align(egui::RectAlign::BOTTOM);
        list.show(|ui| {
            ui.set_min_width(both.width());
            let settings = self.saved_settings();
            if settings.accounts.is_empty() {
                ui.weak("Noch kein Postfach angelegt");
            }
            // The names stand a little in from the left edge.
            ui.spacing_mut().button_padding.x = 14.0;
            for (n, account) in settings.accounts.iter().enumerate() {
                let shown = self.shown_mailbox().is_some_and(|c| c.key == key(account));
                let entry = egui::Button::selectable(shown, account.title());
                if ui.add(entry).clicked() {
                    chosen = Some(n);
                    ui.close();
                }
            }
            // The invented mails are offered by debug builds and with `--simulate_mails`.
            if cfg!(debug_assertions) || self.simulating {
                ui.separator();
                if ui.button("Demo-Postfach laden").clicked() {
                    load_demo = true;
                    ui.close();
                }
                let slow = "2000 erfundene Mails, jede Mail braucht 0,1 s zum Holen oder Verschieben";
                if ui.button("Test-Server (langsam)").on_hover_text(slow).clicked() {
                    test_server = true;
                    ui.close();
                }
            }
        });
        if load_demo {
            self.change_to(ui.ctx(), Switch::Demo);
        }
        if test_server {
            self.change_to(ui.ctx(), Switch::TestServer);
        }
        if let Some(n) = chosen {
            self.change_to(ui.ctx(), Switch::Mailbox(n));
        }
    }

    /// Changes to what was chosen; with open jobs only after the person agreed that they go.
    fn change_to(&mut self, ctx: &egui::Context, what: Switch) {
        if self.session.jobs().is_empty() {
            self.do_change(ctx, what);
        } else {
            self.switcher.question = Some(what);
        }
    }

    fn do_change(&mut self, ctx: &egui::Context, what: Switch) {
        match what {
            Switch::Mailbox(n) => self.switch_to(ctx, n),
            Switch::Demo => self.load_demo_later(),
            Switch::TestServer => self.open_test_server(ctx),
        }
    }

    /// Opens the slow server with invented mails the way a real mailbox is opened.
    fn open_test_server(&mut self, ctx: &egui::Context) {
        let chosen = Chosen {
            id: TEST_SERVER_ID.into(),
            key: TEST_SERVER_ID.into(),
            name: fake_server::NAME.into(),
        };
        let connection: SharedConnection = Arc::new(Mutex::new(Box::new(fake_server::FakeServer::new())));
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(fetch(connection, "Inbox", HashMap::new()));
            ctx.request_repaint();
        });
        self.switcher.running = Some((chosen, receiver));
        self.message = "Hole Mails …".into();
        self.show_busy("Hole Mails …");
    }

    /// The question before open jobs are thrown away by a change.
    pub(crate) fn show_switch_question(&mut self, ctx: &egui::Context) {
        let Some(what) = self.switcher.question else {
            return;
        };
        let jobs = self.session.jobs().len();
        let (mut yes, mut no) = (false, false);
        let modal = egui::Modal::new(egui::Id::unique("switch_mailbox")).show(ctx, |ui| {
            ui.set_min_size(POPUP_SIZE);
            let word = if jobs == 1 { "offener Job" } else { "offene Jobs" };
            ui.strong(format!("{jobs} {word}"));
            ui.label("Beim Wechseln werden alle offenen Jobs verworfen. Trotzdem wechseln?");
            ui.horizontal(|ui| {
                yes = ui.button("Ja, verwerfen und wechseln").clicked();
                no = ui.button("Abbrechen").clicked();
            });
        });
        if yes {
            self.session.discard_jobs();
            self.do_change(ctx, what);
        }
        if yes || no || modal.should_close() {
            self.switcher.question = None;
        }
    }

    /// The name of the server mailbox on the screen.
    pub(crate) fn mailbox_name(&self) -> Option<&str> {
        self.shown_mailbox().map(|chosen| chosen.name.as_str())
    }

    /// The server mailbox on the screen; `None` for test data.
    fn shown_mailbox(&self) -> Option<&Chosen> {
        self.switcher.current.as_ref().filter(|_| self.live.is_some())
    }

    /// For MCP: the mailboxes by name, nothing about how they sign in.
    pub(crate) fn mailboxes(&self) -> Value {
        let shown = self.shown_mailbox().map(|c| c.id.clone());
        let list: Vec<Value> = self
            .saved_settings()
            .accounts
            .iter()
            .map(|a| {
                json!({
                    "name": a.title(),
                    "description": a.description,
                    "open": shown.as_ref() == Some(&a.id),
                    "sign_in_kept": !a.forget_sign_in && self.vault.load(&a.id).is_some(),
                })
            })
            .collect();
        json!({ "mailboxes": list, "message": self.message })
    }

    /// For MCP: only a mailbox that needs no sign-in by the person, and never over open jobs or
    /// an open manager.
    pub(crate) fn want_mailbox(&mut self, name: &str) -> Result<Value, String> {
        if !self.session.jobs().is_empty() {
            return Err(JOBS_FIRST.into());
        }
        if self.connection.is_some() {
            return Err("Der Postfach-Manager ist offen".into());
        }
        let settings = self.saved_settings();
        let n = settings.accounts.iter().position(|a| a.title() == name);
        let n = n.ok_or_else(|| format!("kein Postfach {name}"))?;
        let account = &settings.accounts[n];
        let signed_in = self.switcher.opened.contains_key(&key(account));
        if !signed_in && (account.forget_sign_in || self.vault.load(&account.id).is_none()) {
            return Err("Keine gespeicherte Anmeldung: der Mensch muss das Postfach einmal öffnen".into());
        }
        self.switcher.wanted = Some(n);
        Ok(json!("wird geöffnet"))
    }

    pub(crate) fn want_sync(&mut self) -> Value {
        self.switcher.sync_wanted = true;
        json!("wird geholt")
    }

    /// Does what was asked for over MCP; that needs the window.
    pub(crate) fn do_wanted(&mut self, ctx: &egui::Context) {
        if let Some(n) = self.switcher.wanted.take() {
            self.switch_to(ctx, n);
        }
        if std::mem::take(&mut self.switcher.sync_wanted) {
            self.receive_and_wake(ctx);
        }
    }

    fn saved_settings(&self) -> Settings {
        let path = self.connection_path.as_ref();
        path.map(|p| Settings::load(p)).unwrap_or_default()
    }

    /// Shows the mailbox at `n` of the list. One that is not signed in yet goes through the
    /// manager, which shows how the sign-in goes.
    fn switch_to(&mut self, ctx: &egui::Context, n: usize) {
        let mut settings = self.saved_settings();
        let Some(account) = settings.accounts.get(n) else {
            return;
        };
        let chosen = Chosen::from(account);
        settings.selected = n;
        self.save_connection(&settings);
        let Some(connection) = self.switcher.opened.get(&chosen.key).cloned() else {
            self.open_and_sign_in(ctx);
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = sender.send(fetch(connection, "Inbox", HashMap::new()));
            ctx.request_repaint();
        });
        self.switcher.running = Some((chosen, receiver));
        self.message = "Hole Mails …".into();
    }

    /// Notes which mailbox to open at the next start.
    pub(crate) fn remember_opened(&mut self, chosen: &Chosen) {
        let mut settings = self.saved_settings();
        settings.last_opened = Some(chosen.id.clone());
        self.save_connection(&settings);
    }

    /// At the start: the mailbox that was open last, if its sign-in was kept, is opened without a
    /// window. Without one the browser would open unasked.
    pub(crate) fn reopen_last(&mut self, ctx: &egui::Context) {
        let mut settings = self.saved_settings();
        let last = settings
            .accounts
            .iter()
            .position(|a| Some(&a.id) == settings.last_opened.as_ref());
        let Some(n) = last else {
            return;
        };
        let account = &settings.accounts[n];
        if account.forget_sign_in || self.vault.load(&account.id).is_none() {
            return;
        }
        settings.selected = n;
        self.save_connection(&settings);
        self.open_silently(ctx);
    }

    /// Takes over a finished change.
    pub(crate) fn poll_switch(&mut self, ctx: &egui::Context) {
        let Some((_, receiver)) = &self.switcher.running else {
            return;
        };
        let Ok(result) = receiver.try_recv() else {
            // In case the wake-up of the thread is missed.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        };
        let Some((chosen, _)) = self.switcher.running.take() else {
            return;
        };
        match result.content {
            // A job may have been made while the mails were fetched.
            Ok(_) if !self.session.jobs().is_empty() => self.fail(Level::Warning, JOBS_FIRST),
            Ok(content) => {
                // The test server is not a mailbox of the person: the next start must not open it.
                if chosen.id != TEST_SERVER_ID {
                    self.remember_opened(&chosen);
                }
                self.switcher.opened(chosen, result.connection.clone());
                self.open_live(result.connection, content);
            }
            Err(why) => {
                // The next try signs in again.
                self.switcher.opened.remove(&chosen.key);
                drop(result.connection.lock().unwrap_or_else(PoisonError::into_inner));
                self.fail(Level::Error, format!("Postfach nicht gewechselt: {why}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    use mailstash_connect::{Connection, Fetched};

    use super::*;

    struct Fake;

    impl Connection for Fake {
        fn label(&self) -> String {
            "Zweites".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into()])
        }

        fn move_mail(&mut self, _id: &str, _folder: &str) -> Result<(), String> {
            Ok(())
        }

        fn fetch(&mut self, _known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            Ok(vec![Fetched {
                id: "a".into(),
                mime: Some(b"Subject: hallo\r\n\r\ntext".to_vec()),
            }])
        }
    }

    #[test]
    fn a_signed_in_mailbox_is_shown_without_the_manager() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verbindung.json");
        let account = Account {
            name: "Zweites".into(),
            id: "1".into(),
            connector: "microsoft".into(),
            ..Account::default()
        };
        let settings = Settings {
            accounts: vec![account.clone()],
            selected: 0,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let mut app = MailstashApp {
            connection_path: Some(path),
            ..MailstashApp::default()
        };
        app.switcher
            .opened(Chosen::from(&account), Arc::new(Mutex::new(Box::new(Fake))));
        let ctx = egui::Context::default();
        app.switch_to(&ctx, 0);
        for _ in 0..200 {
            app.poll_switch(&ctx);
            if app.live.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.connection.is_none());
        assert_eq!(app.mails[0].subject, "hallo");
        assert_eq!(app.shown_mailbox().map(|c| c.name.as_str()), Some("Zweites"));
        let last = app.saved_settings().last_opened;
        assert_eq!(last.as_deref(), Some("1"));

        // Over MCP: listed by name, opened without a browser only.
        assert_eq!(app.mailboxes()["mailboxes"][0]["name"], "Zweites");
        assert!(app.want_mailbox("Zweites").is_ok());
        assert!(app.want_mailbox("Anderes").is_err());
        app.switcher.wanted = None;

        // The next start opens it again, but only with a kept sign-in.
        app.live = None;
        app.reopen_last(&ctx);
        assert!(app.connection.is_none());
        app.vault.store("1", "kept").unwrap();
        app.reopen_last(&ctx);
        assert!(app.connection.is_some());
    }

    #[test]
    fn a_change_with_open_jobs_asks_first_and_keeps_them_until_the_answer() {
        let ctx = egui::Context::default();
        let mut app = MailstashApp::default();
        app.use_folders(&["Posteingang", "Ablage"]);
        let mail = app.mails[0].clone();
        // Nothing waiting: the change is made at once, with no question.
        app.change_to(&ctx, Switch::Demo);
        assert!(app.switcher.question.is_none());
        // A move that is chosen but not made is a job.
        app.session.act(&mail, Action::MoveTo("Ablage".into())).unwrap();
        assert_eq!(app.session.jobs().len(), 1);
        app.change_to(&ctx, Switch::Demo);
        assert!(app.switcher.question.is_some(), "it asks");
        assert_eq!(app.session.jobs().len(), 1, "the jobs stay until the answer");
        assert_eq!(app.session.discard_jobs(), 1);
    }

    #[test]
    fn the_test_server_opens_like_a_mailbox_but_is_never_remembered_for_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verbindung.json");
        let settings = Settings {
            accounts: vec![Account {
                name: "Echt".into(),
                id: "echt".into(),
                connector: "microsoft".into(),
                ..Account::default()
            }],
            last_opened: Some("echt".into()),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let mut app = MailstashApp {
            connection_path: Some(path),
            ..MailstashApp::default()
        };
        let ctx = egui::Context::default();
        app.change_to(&ctx, Switch::TestServer);
        for _ in 0..600 {
            app.poll_switch(&ctx);
            if app.live.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.mails.len(), mailstash_connect::BATCH);
        assert_eq!(app.mailbox_name(), Some("Test-Server"));
        assert!(app.more_to_load(), "there are more than one batch");
        assert_eq!(app.saved_settings().last_opened.as_deref(), Some("echt"));
    }
}
