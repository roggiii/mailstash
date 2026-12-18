//! The opened server mailbox: fetching happens in its own thread, the window shows what is there.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError, TryLockError, mpsc};

use mailstash_connect::{BATCH, Connection, Progress};
use mailstash_core::mail::parse_eml;
use mailstash_core::snapshot::{Mover, SharedSnapshot, Snapshot, SnapshotBackend};

use crate::*;

/// Where tags, inventory, log and drafts of the server mailbox are kept, apart from test data.
const LIVE_DIR: &str = "postfach";

/// Moving over the connection; refused while it is busy fetching, so the window does not hang.
fn mover(connection: SharedConnection) -> Mover {
    Box::new(move |id, folder| {
        let mut connection = match connection.try_lock() {
            Ok(connection) => connection,
            Err(TryLockError::Poisoned(broken)) => broken.into_inner(),
            Err(TryLockError::WouldBlock) => return Err("Gerade wird synchronisiert, gleich noch einmal".into()),
        };
        connection.move_mail(id, folder)
    })
}

/// The folder of one mailbox: each has its own tags, inventory and log.
fn live_dir(label: &str) -> String {
    let safe = |c: char| {
        if c.is_alphanumeric() || "@.-_".contains(c) {
            c
        } else {
            '_'
        }
    };
    let name: String = label.to_lowercase().chars().map(safe).collect();
    format!("{LIVE_DIR}/{}", name.trim_matches('.'))
}

/// Used by the fetching thread and for moving.
pub(crate) type SharedConnection = Arc<Mutex<Box<dyn Connection>>>;

/// A connection and what was last fetched over it.
pub(crate) struct Fetch {
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) connection: SharedConnection,
    pub(crate) content: Result<Snapshot, String>,
}

pub(crate) struct Live {
    shared: SharedSnapshot,
    connection: SharedConnection,
    running: Option<mpsc::Receiver<Fetch>>,
    /// The folder the running fetch reads.
    fetching: String,
    /// How far the running fetch is; the status line shows it.
    pub(crate) progress: Arc<Progress>,
    /// How many of the newest mails of the folder are fetched; the person asks for more.
    limit: usize,
    /// The last fetch got as many mails as were asked for, so the folder probably has more.
    more: bool,
}

/// Fetches `folder` and reads the mails; those in `have` are taken over as they are.
#[cfg(test)]
pub(crate) fn fetch(shared: SharedConnection, folder: &str, have: HashMap<String, Mail>) -> Fetch {
    fetch_with(shared, folder, have, Arc::default(), BATCH)
}

/// Like [`fetch`], and tells `progress` how far it is.
pub(crate) fn fetch_with(
    shared: SharedConnection,
    folder: &str,
    mut have: HashMap<String, Mail>,
    progress: Arc<Progress>,
    limit: usize,
) -> Fetch {
    let mut connection = shared.lock().unwrap_or_else(PoisonError::into_inner);
    connection.watch(progress);
    connection.set_limit(limit);
    let known: HashSet<String> = have.keys().cloned().collect();
    let content = connection.folders().and_then(|folders| {
        connection.work_in(folder);
        let mails = connection
            .fetch(&known)?
            .into_iter()
            .filter_map(|f| match f.mime {
                Some(mime) => Some(parse_eml(&mime, &f.id, folder)),
                None => have.remove(&f.id).map(|mail| Mail {
                    folder: folder.into(),
                    ..mail
                }),
            })
            .collect();
        Ok(Snapshot { folders, mails })
    });
    drop(connection);
    Fetch {
        connection: shared,
        content,
    }
}

impl MailstashApp {
    /// Replaces what is shown with the server mailbox.
    pub(crate) fn open_live(&mut self, connection: SharedConnection, content: Snapshot) {
        // The first fetch asked for one batch: a full one means there may be more.
        let more = content.mails.len() >= BATCH;
        let shared = SharedSnapshot::new(Mutex::new(content));
        let label = connection.lock().unwrap_or_else(PoisonError::into_inner).label();
        let backend = SnapshotBackend::new(label.clone(), shared.clone()).with_mover(mover(connection.clone()));
        let backend = Box::new(backend);
        // Invented forwarding addresses belong to test data only.
        self.test_addresses = false;
        self.demo_open = false;
        // The folder column shows the tree of the server, not the own list of the test data.
        self.folder_list.clear();
        self.start_session(backend, &live_dir(&label), &label);
        self.report_file_problems();
        if let Some(why) = connection.lock().unwrap_or_else(PoisonError::into_inner).remark() {
            self.fail(Level::Warning, why);
        }
        self.live = Some(Live {
            shared,
            connection,
            running: None,
            fetching: String::new(),
            progress: Arc::default(),
            limit: BATCH,
            more,
        });
    }

    /// Shows the mailbox at once, empty, and fetches its mails into it: the person sees what is
    /// going on, and can no longer work in the mailbox that was shown before.
    pub(crate) fn open_empty(&mut self, connection: SharedConnection, ctx: &egui::Context) {
        let empty = Snapshot {
            folders: vec!["Inbox".into()],
            mails: Vec::new(),
        };
        self.open_live(connection, empty);
        self.fetch_live(Some(ctx.clone()));
    }

    /// Starts fetching what is new, unless that is already going on.
    pub(crate) fn fetch_live(&mut self, ctx: Option<egui::Context>) {
        let Some(live) = &mut self.live else {
            return;
        };
        if live.running.is_some() {
            return;
        }
        let connection = live.connection.clone();
        let folder = self.folder.clone();
        live.fetching.clone_from(&folder);
        let have: HashMap<String, Mail> = live
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mails
            .iter()
            .map(|m| (m.id.clone(), m.clone()))
            .collect();
        let (sender, receiver) = mpsc::channel();
        live.progress = Arc::default();
        let progress = live.progress.clone();
        let limit = live.limit;
        std::thread::spawn(move || {
            // Fails only when another source was opened in the meantime.
            let _ = sender.send(fetch_with(connection, &folder, have, progress, limit));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        live.running = Some(receiver);
        self.message = "Hole Mails …".into();
        self.show_busy("Hole Mails …");
    }

    /// Asks the server something while no fetch is running.
    fn ask_server<T>(&self, ask: impl FnOnce(&mut dyn Connection) -> Result<T, String>) -> Result<T, String> {
        let live = self.live.as_ref().ok_or("Kein Postfach geöffnet")?;
        let mut connection = match live.connection.try_lock() {
            Ok(connection) => connection,
            Err(TryLockError::Poisoned(broken)) => broken.into_inner(),
            Err(TryLockError::WouldBlock) => return Err("Gerade wird synchronisiert, gleich noch einmal".into()),
        };
        ask(connection.as_mut())
    }

    /// What a thread needs to work with the server: the connection and the ids of the mails shown.
    pub(crate) fn live_parts(&self) -> Option<(SharedConnection, HashSet<String>)> {
        let live = self.live.as_ref()?;
        let known = live
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mails
            .iter()
            .map(|m| m.id.clone())
            .collect();
        Some((live.connection.clone(), known))
    }

    /// Notes in the mails shown that the server has moved the mail.
    pub(crate) fn mark_moved(&self, id: &str, folder: &str) {
        let Some(live) = &self.live else {
            return;
        };
        let mut content = live.shared.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(mail) = content.mails.iter_mut().find(|m| m.id == id) {
            mail.folder = folder.into();
        }
    }

    /// Notes that the mail is in `folder`, fetching it when it is not among those shown.
    pub(crate) fn put_mail(&mut self, id: &str, folder: &str) -> Result<(), String> {
        self.put_mail_with(id, folder, None)
    }

    /// Like [`Self::put_mail`], with the mail already fetched, when it is not among those shown.
    pub(crate) fn put_mail_with(&mut self, id: &str, folder: &str, raw: Option<Vec<u8>>) -> Result<(), String> {
        let Some(shared) = self.live.as_ref().map(|live| live.shared.clone()) else {
            return Ok(());
        };
        let known = shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .mails
            .iter()
            .any(|m| m.id == id);
        let fetched = if known {
            None
        } else {
            let raw = match raw {
                Some(raw) => raw,
                None => self.ask_server(|c| c.mail(id))?,
            };
            Some(parse_eml(&raw, id, folder))
        };
        let mut content = shared.lock().unwrap_or_else(PoisonError::into_inner);
        if !content.folders.iter().any(|f| f == folder) {
            content.folders.push(folder.into());
        }
        content.mails.extend(fetched);
        if let Some(mail) = content.mails.iter_mut().find(|m| m.id == id) {
            mail.folder = folder.into();
        }
        Ok(())
    }

    /// Shows the mails of `folder`; a server is asked for the newest ones.
    pub(crate) fn work_in(&mut self, folder: String, ctx: &egui::Context) {
        // While the jobs run the mailbox is not touched.
        if self.jobs_running() {
            return;
        }
        if let Some(live) = &mut self.live {
            live.limit = BATCH;
            // A fetch of the folder that was left is stopped and its result thrown away.
            if live.running.take().is_some() {
                live.progress.cancel();
            }
        }
        self.folder = folder;
        self.selected = 0;
        self.analysis_cache = None;
        self.reload();
        self.fetch_live(Some(ctx.clone()));
    }

    /// Whether the folder probably has more mails than are shown: the last fetch got as many as
    /// were asked for. Offered only for a server mailbox.
    pub(crate) fn more_to_load(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.more)
    }

    /// Asks the server for the next batch of the folder's mails.
    pub(crate) fn load_more(&mut self, ctx: &egui::Context) {
        if let Some(live) = &mut self.live {
            live.limit += BATCH;
        }
        self.fetch_live(Some(ctx.clone()));
    }

    /// Whether mails are being fetched right now.
    pub(crate) fn is_fetching(&self) -> bool {
        self.live.as_ref().is_some_and(|live| live.running.is_some())
    }

    /// F9 and the button: a server is asked in the background, any other source reads at once.
    pub(crate) fn receive_and_wake(&mut self, ctx: &egui::Context) {
        if self.jobs_running() {
            return;
        }
        if self.live.is_some() {
            self.fetch_live(Some(ctx.clone()));
        } else {
            self.receive();
        }
    }

    /// Takes over a finished fetch.
    pub(crate) fn poll_live(&mut self, ctx: &egui::Context) {
        let Some(live) = &mut self.live else {
            return;
        };
        let Some(receiver) = &live.running else {
            return;
        };
        let Ok(result) = receiver.try_recv() else {
            // In case the wake-up of the thread is missed.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        };
        live.running = None;
        match result.content {
            Ok(mut content) => {
                let selected = self.mails.get(self.selected).map(|m| m.id.clone());
                let mut shared = live.shared.lock().unwrap_or_else(PoisonError::into_inner);
                let old: HashSet<&str> = shared.mails.iter().map(|m| m.id.as_str()).collect();
                let new = content.mails.iter().filter(|m| !old.contains(m.id.as_str())).count();
                // What was read from other folders before stays, so jobs can still show their mails.
                let fetched: HashSet<String> = content.mails.iter().map(|m| m.id.clone()).collect();
                live.more = fetched.len() >= live.limit;
                let others = shared.mails.iter();
                let others = others.filter(|m| m.folder != live.fetching && !fetched.contains(&m.id));
                content.mails.extend(others.cloned());
                *shared = content;
                drop(shared);
                self.analysis_cache = None;
                self.reload();
                if let Some(index) = self.mails.iter().position(|m| Some(&m.id) == selected.as_ref()) {
                    self.selected = index;
                }
                self.message = format!("Synchronisiert: {new} neu");
                self.session.event(self.message.clone(), None);
            }
            Err(why) => self.fail(Level::Error, format!("Synchronisieren fehlgeschlagen: {why}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use mailstash_connect::Fetched;

    use super::*;

    struct Fake;

    impl Connection for Fake {
        fn label(&self) -> String {
            "Server".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into(), "Inbox/Ablage".into()])
        }

        fn move_mail(&mut self, _id: &str, _folder: &str) -> Result<(), String> {
            Ok(())
        }

        fn fetch(&mut self, known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            let mail = |id: &str| Fetched {
                id: id.into(),
                mime: (!known.contains(id)).then(|| format!("Subject: {id}\r\n\r\ntext").into_bytes()),
            };
            Ok(vec![mail("zwei"), mail("eins")])
        }
    }

    /// One mail in each folder, named like it.
    struct PerFolder(String);

    impl Connection for PerFolder {
        fn label(&self) -> String {
            "Server".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into(), "Archiv".into()])
        }

        fn move_mail(&mut self, _id: &str, _folder: &str) -> Result<(), String> {
            Ok(())
        }

        fn work_in(&mut self, folder: &str) {
            self.0 = folder.into();
        }

        fn fetch(&mut self, _known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            Ok(vec![Fetched {
                id: self.0.clone(),
                mime: Some(format!("Subject: {}\r\n\r\ntext", self.0).into_bytes()),
            }])
        }
    }

    /// A folder with 120 mails that gives as many of the newest as it is asked for.
    struct Big {
        limit: usize,
    }

    impl Connection for Big {
        fn label(&self) -> String {
            "Server".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into()])
        }

        fn move_mail(&mut self, _id: &str, _folder: &str) -> Result<(), String> {
            Ok(())
        }

        fn set_limit(&mut self, limit: usize) {
            self.limit = limit;
        }

        fn fetch(&mut self, known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            Ok((0..120usize.min(self.limit))
                .map(|n| {
                    let id = format!("m{n:03}");
                    let mime = (!known.contains(&id)).then(|| format!("Subject: {id}\r\n\r\ntext").into_bytes());
                    Fetched { id, mime }
                })
                .collect())
        }
    }

    fn wait_for_fetch(app: &mut MailstashApp, ctx: &egui::Context) {
        for _ in 0..300 {
            app.poll_live(ctx);
            if !app.is_fetching() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the fetch did not finish");
    }

    /// The inbox is slow: its fetch goes on until it is cancelled. The other folder is quick.
    struct Slow {
        folder: String,
        progress: Option<Arc<Progress>>,
    }

    impl Connection for Slow {
        fn label(&self) -> String {
            "Server".into()
        }

        fn folders(&mut self) -> Result<Vec<String>, String> {
            Ok(vec!["Inbox".into(), "Archiv".into()])
        }

        fn move_mail(&mut self, _id: &str, _folder: &str) -> Result<(), String> {
            Ok(())
        }

        fn work_in(&mut self, folder: &str) {
            self.folder = folder.into();
        }

        fn watch(&mut self, progress: Arc<Progress>) {
            self.progress = Some(progress);
        }

        fn fetch(&mut self, _known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
            if self.folder == "Inbox" {
                let progress = self.progress.clone().ok_or("no progress")?;
                for _ in 0..500 {
                    if progress.is_cancelled() {
                        return Err("Abgebrochen".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                return Err("never cancelled".into());
            }
            Ok(vec![Fetched {
                id: "a".into(),
                mime: Some(b"Subject: Archiv\r\n\r\ntext".to_vec()),
            }])
        }
    }

    #[test]
    fn another_folder_can_be_chosen_while_a_slow_fetch_is_running() {
        let mut app = MailstashApp::default();
        let first = Fetch {
            connection: Arc::new(Mutex::new(Box::new(Slow {
                folder: "Archiv".into(),
                progress: None,
            }))),
            content: Ok(Snapshot {
                folders: vec!["Inbox".into(), "Archiv".into()],
                mails: Vec::new(),
            }),
        };
        app.open_live(first.connection, first.content.unwrap());
        let ctx = egui::Context::default();
        // The inbox is fetched and hangs on ...
        app.work_in("Inbox".into(), &ctx);
        assert!(app.is_fetching());
        // ... and the person goes to the other folder at once, not after the slow one is done.
        let started = std::time::Instant::now();
        app.work_in("Archiv".into(), &ctx);
        wait_for_fetch(&mut app, &ctx);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "no waiting for the inbox"
        );
        let shown: Vec<&str> = app.mails.iter().map(|m| m.subject.as_str()).collect();
        assert_eq!(shown, ["Archiv"]);
        assert_eq!(app.folder, "Archiv");
    }

    #[test]
    fn the_next_batch_is_asked_for_until_the_folder_has_no_more() {
        let mut app = MailstashApp::default();
        let fetched = fetch(
            Arc::new(Mutex::new(Box::new(Big { limit: 0 }))),
            "Inbox",
            HashMap::new(),
        );
        app.open_live(fetched.connection, fetched.content.unwrap());
        let ctx = egui::Context::default();
        // Opening the mailbox got the first batch; as many as asked for means there may be more.
        assert_eq!(app.mails.len(), BATCH);
        assert!(app.more_to_load());
        app.load_more(&ctx);
        wait_for_fetch(&mut app, &ctx);
        assert_eq!(app.mails.len(), 2 * BATCH);
        assert!(app.more_to_load());
        // The last batch has only 20 mails left: nothing more to ask for.
        app.load_more(&ctx);
        wait_for_fetch(&mut app, &ctx);
        assert_eq!(app.mails.len(), 120);
        assert!(!app.more_to_load());
        // Another folder starts with the first batch again.
        app.work_in("Inbox".into(), &ctx);
        wait_for_fetch(&mut app, &ctx);
        assert_eq!(app.mails.len(), BATCH);
        assert!(app.more_to_load());
    }

    #[test]
    fn another_working_folder_shows_its_mails_and_keeps_the_others() {
        let mut app = MailstashApp::default();
        let server = Box::new(PerFolder("Inbox".into()));
        let fetched = fetch(Arc::new(Mutex::new(server)), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        let ctx = egui::Context::default();
        app.work_in("Archiv".into(), &ctx);
        for _ in 0..200 {
            app.poll_live(&ctx);
            if !app.is_fetching() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let shown: Vec<&str> = app.mails.iter().map(|m| m.subject.as_str()).collect();
        assert_eq!(shown, ["Archiv"]);
        assert_eq!(app.session.list("Inbox").unwrap().len(), 1);
    }

    #[test]
    fn every_mailbox_has_its_own_folder_inside_the_live_one() {
        assert_eq!(
            live_dir("Microsoft A@example.invalid"),
            "postfach/microsoft_a@example.invalid"
        );
        assert_eq!(live_dir("../..\\x"), "postfach/_.._x");
    }

    #[test]
    fn an_opened_mailbox_replaces_the_test_mails_and_keeps_the_order() {
        let mut app = MailstashApp::default();
        let fetched = fetch(Arc::new(Mutex::new(Box::new(Fake))), "Inbox", HashMap::new());
        app.use_folders(&["Testordner"]);
        app.open_live(fetched.connection, fetched.content.unwrap());
        assert_eq!(app.session.folders().unwrap(), ["Inbox", "Inbox/Ablage"]);
        assert!(app.folder_list.is_empty());
        let subjects: Vec<&str> = app.mails.iter().map(|m| m.subject.as_str()).collect();
        assert_eq!(subjects, ["zwei", "eins"]);
        assert!(app.session.backend().is_production());

        app.selected = 1;
        app.fetch_live(None);
        let ctx = egui::Context::default();
        for _ in 0..200 {
            app.poll_live(&ctx);
            if app.message.starts_with("Synchronisiert") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.message, "Synchronisiert: 0 neu");
        assert_eq!((app.mails.len(), app.selected), (2, 1));
    }
}
