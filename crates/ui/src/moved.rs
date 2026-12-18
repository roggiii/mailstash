//! Before jobs run on a server mailbox: is every mail still where it was when the job was made?
//!
//! Somebody may have moved or deleted it in another program in the meantime. Nothing is done with
//! such a mail until the person has decided.

use std::collections::HashMap;

use crate::job_run::Located;
use crate::*;

/// A mail that is not where it was.
struct Elsewhere {
    mail_id: String,
    subject: String,
    /// The folder it is in now; `None` when it is gone for good.
    found: Option<String>,
    /// Where the job wants it.
    target: String,
}

#[derive(Default)]
pub(crate) struct Moved {
    /// Waiting for a decision.
    open: Vec<Elsewhere>,
    /// Mails that may be moved out of the folder named here.
    allowed: HashMap<String, String>,
}

/// What the person chose for one mail.
#[derive(Clone, Copy)]
enum Choice {
    MoveAnyway,
    Leave,
}

impl MailstashApp {
    /// Takes over where the server says the mails of the waiting jobs are. `true` when the jobs
    /// may run; otherwise there is a question on the screen.
    pub(crate) fn check_located(&mut self, located: Vec<Located>) -> Result<bool, String> {
        let open = self.open_from(located);
        self.moved.allowed.clear();
        let open = open?;
        for mail in &open {
            let place = mail.found.as_deref().map_or("gelöscht", folder_label);
            let text = format!("{}: nicht verschoben, liegt inzwischen: {place}", mail.subject);
            self.session
                .report(Level::Warning, text, Some((&mail.mail_id, &mail.subject)));
        }
        self.moved.open = open;
        Ok(self.moved.open.is_empty())
    }

    /// The moves whose mail is not where expected. Mails that are still there but no longer among
    /// those shown are taken over from the look-up, so their jobs can run.
    fn open_from(&mut self, located: Vec<Located>) -> Result<Vec<Elsewhere>, String> {
        let mut open = Vec::new();
        let mut places: HashMap<String, Located> = located.into_iter().map(|l| (l.mail_id.clone(), l)).collect();
        for job in self.session.jobs() {
            let Some(looked) = places.get_mut(&job.mail_id) else {
                continue;
            };
            let found = looked.found.clone();
            let mime = looked.mime.take();
            let Task::Move { from, to } = &job.task else {
                // A forward needs the mail itself, wherever it is.
                if let Some(folder) = &found {
                    self.put_mail_with(&job.mail_id, folder, mime)?;
                }
                continue;
            };
            let expected = self.moved.allowed.get(&job.mail_id).unwrap_or(from);
            match &found {
                Some(folder) if folder == expected => self.put_mail_with(&job.mail_id, folder, mime)?,
                _ => open.push(Elsewhere {
                    mail_id: job.mail_id.clone(),
                    subject: job.subject.clone(),
                    found,
                    target: to.clone(),
                }),
            }
        }
        Ok(open)
    }

    /// The question about the mails that are elsewhere. Runs the jobs once all are decided.
    pub(crate) fn show_moved_question(&mut self, ctx: &egui::Context) {
        if self.moved.open.is_empty() {
            return;
        }
        let mut chosen = None;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("moved_mails")).show(ctx, |ui| {
            ui.set_min_size(POPUP_SIZE);
            ui.set_width(560.0_f32.min(ui.ctx().content_rect().width() - 60.0));
            ui.heading("Inzwischen verschoben");
            ui.label("Diese Mails liegen nicht mehr dort, wo sie beim Vormerken waren.");
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for (n, mail) in self.moved.open.iter().enumerate() {
                    ui.separator();
                    if let Some(choice) = question(ui, mail) {
                        chosen = Some((n, choice));
                    }
                }
            });
            ui.separator();
            cancel = ui.button("Abbrechen, nichts ausführen").clicked();
        });
        if cancel || modal.should_close() {
            self.moved = Moved::default();
        } else if let Some((n, choice)) = chosen {
            self.decide(n, choice);
        }
    }

    fn decide(&mut self, n: usize, choice: Choice) {
        let mail = self.moved.open.remove(n);
        match (choice, mail.found) {
            (Choice::MoveAnyway, Some(folder)) => {
                self.moved.allowed.insert(mail.mail_id, folder);
            }
            (_, found) => self.leave(&mail.mail_id, found),
        }
        if !self.moved.open.is_empty() {
            return;
        }
        if self.session.jobs().is_empty() {
            self.message = "Keine Jobs mehr offen".into();
            self.moved.allowed.clear();
        } else {
            // The run looks the mails up in the background; the answers count until it has.
            self.run_jobs();
        }
    }

    /// The job goes; the list shows the mail where it is now.
    fn leave(&mut self, mail_id: &str, found: Option<String>) {
        self.session.drop_move(mail_id);
        if let Some(folder) = found
            && let Err(why) = self.put_mail(mail_id, &folder)
        {
            self.fail(Level::Warning, why);
        }
        self.reload();
    }
}

/// One mail with what can be done about it.
fn question(ui: &mut egui::Ui, mail: &Elsewhere) -> Option<Choice> {
    let target = folder_label(&mail.target);
    ui.add(egui::Label::new(egui::RichText::new(&mail.subject).strong()).truncate());
    let movable = mail.found.as_ref().is_some_and(|found| *found != mail.target);
    let found = mail.found.as_deref().map(folder_label);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        match &found {
            None => {
                ui.label("Wurde inzwischen gelöscht.");
            }
            Some(_) if !movable => {
                ui.label("Liegt schon im Ordner ");
                folder_name(ui, target);
                ui.label(".");
            }
            Some(found) => {
                ui.label("Liegt jetzt im Ordner ");
                folder_name(ui, found);
                ui.label(". Vorgemerkt war: nach Ordner ");
                folder_name(ui, target);
                ui.label(".");
            }
        }
    });
    let mut choice = None;
    ui.horizontal(|ui| {
        if movable && ui.button(format!("Nach „{target}“ verschieben")).clicked() {
            choice = Some(Choice::MoveAnyway);
        }
        let leave = match &found {
            Some(found) if movable => format!("In „{found}“ lassen"),
            _ => "Job entfernen".to_string(),
        };
        if ui.button(leave).clicked() {
            choice = Some(Choice::Leave);
        }
    });
    choice
}

/// A folder in a sentence: in quotes and blue, so it is not read as a word of the sentence.
fn folder_name(ui: &mut egui::Ui, name: &str) {
    ui.label(egui::RichText::new(format!("„{name}“")).strong().color(OUTLOOK_BLUE));
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    use mailstash_connect::microsoft::TestMail;
    use mailstash_connect::{Account, Connection, Fetched, Keep, Settings, SystemVault, TestRun, all};

    use super::*;
    use crate::live::fetch;

    /// A server on which the only mail has been moved to the archive by somebody else.
    struct Server(Arc<Mutex<Vec<String>>>);

    impl Connection for Server {
        fn label(&self) -> String {
            "Server".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into(), "Ablage".into(), "Archiv".into()])
        }

        fn move_mail(&mut self, id: &str, folder: &str) -> Result<(), String> {
            self.0.lock().unwrap().push(format!("{id} {folder}"));
            Ok(())
        }

        fn fetch(&mut self, _known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            Ok(vec![Fetched {
                id: "a".into(),
                mime: Some(b"Subject: hallo\r\n\r\ntext".to_vec()),
            }])
        }

        fn locate(&mut self, _id: &str) -> Result<Option<String>, String> {
            Ok(Some("Archiv".into()))
        }
    }

    fn planned() -> (MailstashApp, Arc<Mutex<Vec<String>>>) {
        let moves = Arc::new(Mutex::new(Vec::new()));
        let mut app = MailstashApp::default();
        let server = Box::new(Server(moves.clone()));
        let fetched = fetch(Arc::new(Mutex::new(server)), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        let mail = app.mails[0].clone();
        app.session.act(&mail, Action::MoveTo("Ablage".into())).unwrap();
        app.session.confirm_production();
        app.run_jobs();
        app.wait_for_jobs();
        (app, moves)
    }

    #[test]
    fn a_mail_moved_elsewhere_is_only_moved_after_asking() {
        let (mut app, moves) = planned();
        assert_eq!(app.moved.open.len(), 1);
        assert!(moves.lock().unwrap().is_empty());
        app.decide(0, Choice::MoveAnyway);
        app.wait_for_jobs();
        assert_eq!(*moves.lock().unwrap(), ["a Ablage"]);
        assert!(app.session.jobs().is_empty());
    }

    /// The mailbox "Test": its connector and values, and where its sign-in is kept.
    fn test_account() -> (Account, Keep) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testlauf/verbindung.json");
        let name = std::env::var("MAILSTASH_TEST_MAILBOX").unwrap_or_else(|_| "Test".into());
        let settings = Settings::load(&path);
        let account = settings.accounts.iter().find(|a| a.name.eq_ignore_ascii_case(&name));
        let account = account.expect("no mailbox of this name").clone();
        let keep = Keep {
            vault: Arc::new(SystemVault),
            id: account.id.clone(),
        };
        (account, keep)
    }

    fn test_mailbox() -> Box<dyn Connection> {
        let (account, keep) = test_account();
        let connector = all().into_iter().find(|c| c.id() == account.connector).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let no_browser = |_: &str| panic!("no kept sign-in: open the mailbox once in the program");
        let run = TestRun {
            open_browser: &no_browser,
            cancel: &cancel,
        };
        connector.open(&account.values, &run, Some(&keep)).unwrap()
    }

    /// One run of the whole way: a job, the mail moved by somebody else, "Jobs ausführen", the
    /// answer. Returns the folder Microsoft has the mail in afterwards, and deletes it.
    fn play(choice: Choice, target: &str, elsewhere: &str) -> String {
        let (account, keep) = test_account();
        // Dropped at the end, also when a check fails: that deletes it.
        let own = TestMail::create(&account.connector, &account.values, &keep).unwrap();
        let mut app = MailstashApp::default();
        let fetched = fetch(Arc::new(Mutex::new(test_mailbox())), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        let mail = app
            .mails
            .iter()
            .find(|m| m.id == own.id)
            .expect("the test mail is in the inbox")
            .clone();
        app.session.act(&mail, Action::MoveTo(target.into())).unwrap();

        let mut other = test_mailbox();
        other.folders().unwrap();
        other.move_mail(&mail.id, elsewhere).unwrap();
        app.session.confirm_production();
        app.run_jobs();
        app.wait_for_jobs();
        let asked = app.moved.open.len();
        if asked == 1 {
            app.decide(0, choice);
            app.wait_for_jobs();
        }
        // Asked over a connection of its own: what Microsoft says, not what the program believes.
        let end = other.locate(&mail.id);
        assert_eq!(asked, 1, "the question comes");
        assert!(app.session.jobs().is_empty());
        end.unwrap().expect("the mail is still there")
    }

    /// Both answers on the real test mailbox: run by `scripts\test-mailbox.cmd`.
    #[test]
    #[ignore = "moves a mail in a real mailbox"]
    fn real_mailbox_asks_before_moving_a_mail_that_was_moved_elsewhere() {
        let folders = test_mailbox().folders().unwrap();
        let find = |start: &str| folders.iter().find(|f| f.starts_with(start)).expect("folder is needed");
        let (target, elsewhere) = (find("Archiv"), find("Überordner"));
        assert_eq!(&play(Choice::Leave, target, elsewhere), elsewhere, "left where it was");
        assert_eq!(&play(Choice::MoveAnyway, target, elsewhere), target, "moved after all");
    }

    #[test]
    fn leaving_it_there_removes_the_job() {
        let (mut app, moves) = planned();
        app.decide(0, Choice::Leave);
        app.wait_for_jobs();
        assert!(moves.lock().unwrap().is_empty());
        assert!(app.session.jobs().is_empty());
    }
}
