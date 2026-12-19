//! Connections to mail servers.
//!
//! Each kind of server is one module that implements [`Connector`] and is listed in [`all`]. The
//! window only knows the trait: it shows the fields, the rights and the help a connector gives and
//! runs its test or opens the mailbox. A connection moves mails and forwards them, nothing else.

pub mod microsoft;
mod vault;

pub use vault::{Keep, MemoryVault, SystemVault, Vault};

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

/// One thing the person has to fill in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
}

/// What was filled in, by [`Field::key`].
pub type Values = BTreeMap<String, String>;

/// One right the connection needs on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Right {
    pub name: &'static str,
    pub purpose: &'static str,
}

/// How the person sets the connection up on the server's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Help {
    pub url: &'static str,
    pub intro: &'static str,
    /// A remark on reading the rest.
    pub note: &'static str,
    pub sections: &'static [Section],
}

#[derive(Debug, PartialEq, Eq)]
pub struct Section {
    pub title: &'static str,
    pub blocks: &'static [Block],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    /// Where to click.
    Path(&'static str),
    Points(&'static [&'static str]),
    Table {
        head: [&'static str; 2],
        rows: &'static [[&'static str; 2]],
    },
    Warning(&'static str),
}

/// What the test found out about one right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Granted, and it worked where it could be tried.
    Ok,
    /// Needed now and not there, or it did not work.
    Failed,
    /// Not granted and not needed now.
    Later,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub right: &'static str,
    pub verdict: Verdict,
    pub note: String,
}

/// The result of a test whose sign-in worked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<String>,
    pub checks: Vec<Check>,
}

impl Report {
    /// Nothing that is needed now is missing.
    pub fn passed(&self) -> bool {
        self.checks
            .iter()
            .all(|c| matches!(c.verdict, Verdict::Ok | Verdict::Later))
    }
}

/// What a test needs from the program around it.
pub struct TestRun<'a> {
    /// Shows a web page to the person, for signing in.
    pub open_browser: &'a dyn Fn(&str),
    /// Set when the person gives up waiting.
    pub cancel: &'a AtomicBool,
}

/// A mail of the inbox as the server has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// Stays the same when the mail is moved.
    pub id: String,
    /// The whole mail as MIME; `None` when the caller already has it.
    pub mime: Option<Vec<u8>>,
}

/// How many of the newest mails of a folder are fetched at first, and how many more each time the
/// person asks for the next batch.
pub const BATCH: usize = 50;

/// How far a fetch is: `done` of `total` new mails. `total` is 0 until the list of mails is known,
/// and stays so when there is nothing new.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancelled: AtomicBool,
}

impl Progress {
    pub fn set_total(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
    }

    pub fn step(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    /// Asks the fetch to stop at the next mail; its result is no longer wanted.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// `(done, total)`.
    pub fn get(&self) -> (usize, usize) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }
}

/// An opened mailbox. It never deletes, and sends only forwards. It stays signed in as long as it
/// lives.
pub trait Connection: Send {
    /// Short name shown in the window and written to the log.
    fn label(&self) -> String;
    /// The folder tree as paths with `/`, each folder before those inside it. The inbox is
    /// `Inbox`, and comes first.
    fn folders(&mut self) -> Result<Vec<String>, String>;
    /// Moves a mail into one of these folders. Its id stays the same.
    fn move_mail(&mut self, id: &str, folder: &str) -> Result<(), String>;
    /// Sends the mail on to `to` as a mail program forwards it: `text` on top, below it the mail
    /// as it is with all its attachments.
    fn forward(&mut self, _id: &str, _to: &str, _subject: &str, _text: &str) -> Result<(), String> {
        Err("Dieses Postfach kann nicht senden".into())
    }
    /// The newest mails of the inbox, newest first. Mails in `known` come without their content.
    /// Blocks until done.
    fn fetch(&mut self, known: &HashSet<String>) -> Result<Vec<Fetched>, String>;
    /// How many of the newest mails [`Self::fetch`] returns; a connection that cannot limit them
    /// ignores it. Starts at [`BATCH`].
    fn set_limit(&mut self, _limit: usize) {}
    /// Where [`Self::fetch`] reports how far it is; connections that cannot say ignore it.
    fn watch(&mut self, _progress: Arc<Progress>) {}
    /// The folder, as [`Self::folders`] names it, that [`Self::fetch`] reads from now on.
    fn work_in(&mut self, _folder: &str) {}
    /// The folder a mail is in now, as [`Self::folders`] names it; `None` when it is gone.
    fn locate(&mut self, _id: &str) -> Result<Option<String>, String> {
        Ok(Some("Inbox".into()))
    }
    /// One whole mail as MIME.
    fn mail(&mut self, id: &str) -> Result<Vec<u8>, String> {
        Err(format!("Mail {id} nicht abrufbar"))
    }
    /// Something that did not work on opening and does not keep the mailbox from being used.
    fn remark(&self) -> Option<String> {
        None
    }
}

/// One kind of mail server.
pub trait Connector: Send + Sync {
    /// Never changes: it is the key the settings are saved under.
    fn id(&self) -> &'static str;
    /// The name shown to the person.
    fn name(&self) -> &'static str;
    fn fields(&self) -> &'static [Field];
    fn rights(&self) -> &'static [Right];
    fn help(&self) -> Help;
    /// Signs in and tries each right without changing anything. `Err` when it did not get as far
    /// as signing in. Blocks until done: call it from its own thread.
    fn test(&self, values: &Values, run: &TestRun) -> Result<Report, String>;
    /// Signs in and opens the mailbox for reading and moving. With `keep` a sign-in that was kept
    /// is used again, and the new one is kept. Blocks until done.
    fn open(&self, values: &Values, run: &TestRun, keep: Option<&Keep>) -> Result<Box<dyn Connection>, String>;
}

/// Every connector the program has.
pub fn all() -> Vec<Arc<dyn Connector>> {
    vec![
        Arc::new(microsoft::Microsoft::new()),
        Arc::new(microsoft::Microsoft::private()),
    ]
}

/// One mailbox the person has set up. Holds no password and no token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// Never changes; the kept sign-in hangs on it.
    pub id: String,
    /// Do not keep the sign-in between runs.
    pub forget_sign_in: bool,
    /// What the person calls it; shown in the list. Must not be empty.
    pub name: String,
    pub description: String,
    /// Id of its connector.
    pub connector: String,
    pub values: Values,
    /// What was filled in for the other kinds, by connector id, for switching back.
    pub others: BTreeMap<String, Values>,
}

/// A new id for a mailbox.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    // Without randomness from the system the sign-in would not work either.
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Account {
    /// Makes it another kind of mailbox. Each kind has its own values: a new one starts empty.
    pub fn switch(&mut self, connector: &str) {
        if connector == self.connector {
            return;
        }
        let next = self.others.remove(connector).unwrap_or_default();
        let before = std::mem::replace(&mut self.values, next);
        let kind = std::mem::replace(&mut self.connector, connector.into());
        self.others.insert(kind, before);
    }

    /// What the list shows.
    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => "(ohne Name)",
            name => name,
        }
    }
}

/// The mailboxes, kept between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub accounts: Vec<Account>,
    /// The one shown last.
    pub selected: usize,
    /// Id of the mailbox that was open last: it is opened again at the start.
    pub last_opened: Option<String>,
}

/// How the settings were saved while there was only one mailbox per kind.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Former {
    connector: String,
    values: BTreeMap<String, Values>,
    remembered: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

impl Former {
    fn accounts(mut self) -> Settings {
        // A private account was first entered on the tab for companies.
        if let Some(old) = self.values.get_mut("microsoft") {
            let word = |key: &str, word: &str| old.get(key).is_some_and(|v| v.eq_ignore_ascii_case(word));
            if word("personal", "ja") || word("tenant", "consumers") {
                old.remove("personal");
                old.remove("tenant");
                let taken = old.clone();
                self.values.remove("microsoft");
                self.values.entry("microsoft_privat".into()).or_insert(taken);
                self.connector = "microsoft_privat".into();
            }
        }
        let mut settings = Settings::default();
        for (connector, values) in self.values {
            let filled = |key: &str| values.get(key).is_some_and(|v| !v.trim().is_empty());
            // A company mailbox is one with an address; a private one may do without.
            let mut known: Vec<String> = self
                .remembered
                .get(&connector)
                .and_then(|fields| fields.get("mailbox"))
                .cloned()
                .unwrap_or_default();
            if filled("mailbox") {
                known.retain(|k| !k.eq_ignore_ascii_case(&values["mailbox"]));
                known.insert(0, values["mailbox"].clone());
            }
            if known.is_empty() && connector == "microsoft_privat" && filled("client") {
                known.push(String::new());
            }
            for (n, mailbox) in known.into_iter().enumerate() {
                if n == 0 && connector == self.connector {
                    settings.selected = settings.accounts.len();
                }
                let mut values = values.clone();
                values.insert("mailbox".into(), mailbox);
                settings.accounts.push(Account {
                    connector: connector.clone(),
                    values,
                    ..Account::default()
                });
            }
        }
        settings
    }
}

impl Settings {
    /// The saved settings; empty when there is no file yet or it cannot be read.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let settings: Self = serde_json::from_str(&text).unwrap_or_default();
        if settings.accounts.is_empty() {
            serde_json::from_str::<Former>(&text)
                .unwrap_or_default()
                .accounts()
                .named()
        } else {
            settings.named()
        }
    }

    /// Mailboxes saved before they had names are called by their address. A private one no
    /// longer has an address to fill in.
    fn named(mut self) -> Self {
        for account in &mut self.accounts {
            if account.id.is_empty() {
                account.id = new_id();
            }
            if account.name.trim().is_empty() {
                let address = account
                    .values
                    .get("mailbox")
                    .map(|v| v.trim())
                    .filter(|v| !v.is_empty());
                account.name = address.unwrap_or("Postfach").to_string();
            }
            if account.connector == "microsoft_privat" {
                account.values.remove("mailbox");
            }
        }
        self
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip_and_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verbindung.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let settings = Settings {
            accounts: vec![Account {
                name: "Rechnungen".into(),
                id: "1".into(),
                connector: "microsoft".into(),
                values: [("mailbox".to_string(), "rechnung@example.invalid".to_string())].into(),
                ..Account::default()
            }],
            selected: 0,
            last_opened: Some("1".into()),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn another_kind_starts_empty_and_going_back_restores() {
        let mut account = Account {
            connector: "microsoft".into(),
            values: [("client".to_string(), "abc".to_string())].into(),
            ..Account::default()
        };
        account.switch("microsoft_privat");
        assert!(account.values.is_empty());
        account.switch("microsoft");
        assert_eq!(account.values["client"], "abc");
    }

    #[test]
    fn what_was_saved_before_becomes_mailboxes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verbindung.json");
        let old = r#"{"connector":"microsoft_privat",
            "values":{"microsoft":{"client":"abc"},"microsoft_privat":{"client":"abc","mailbox":"b@example.invalid"}},
            "remembered":{"microsoft_privat":{"mailbox":["a@example.invalid","b@example.invalid"]}}}"#;
        std::fs::write(&path, old).unwrap();
        let settings = Settings::load(&path);
        let names: Vec<&str> = settings.accounts.iter().map(Account::title).collect();
        assert_eq!(names, ["b@example.invalid", "a@example.invalid"]);
        assert_eq!(settings.selected, 0);
    }

    #[test]
    fn a_private_account_from_the_company_tab_is_taken_as_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verbindung.json");
        let old = r#"{"values":{"microsoft":{"client":"abc","personal":"ja"}}}"#;
        std::fs::write(&path, old).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.accounts.len(), 1);
        assert_eq!(settings.accounts[0].connector, "microsoft_privat");
    }

    #[test]
    fn connector_ids_and_field_keys_are_unique() {
        let ids: Vec<_> = all().iter().map(|c| c.id()).collect();
        for connector in all() {
            assert_eq!(ids.iter().filter(|id| **id == connector.id()).count(), 1);
            let mut keys: Vec<_> = connector.fields().iter().map(|f| f.key).collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), connector.fields().len());
        }
    }
}
