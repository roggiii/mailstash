//! The log: what happened, kept in memory, as JSON lines and as text.

use super::*;

/// What the person can do with one mail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    MoveTo(String),
    /// Put the invoice's items on the inventory list (does not move the mail).
    AddToInventory,
    Skip,
    /// The person sets the mail's tags (the complete set after their click; empty clears them).
    /// The log keeps them, so a later model learns from what the person decided, not from a guess.
    SetTags(Vec<String>),
    /// Takes the mail's rows off the inventory list again.
    RemoveFromInventory,
    /// The person strikes a position of the mail through (or takes the strike back). `index` counts
    /// the mail's rows from 0; the description is kept for the log, so a later model sees what was
    /// left out.
    SetItemSkipped {
        index: usize,
        description: String,
        skipped: bool,
    },
    /// The person adds a position of their own to the mail's rows on the inventory list.
    AddItem {
        article: String,
        description: String,
        quantity: i64,
        net_unit_cents: i64,
    },
    /// The person takes a position of their own off the list for good (`index` counts the mail's
    /// rows from 0). One that is read from the invoice is struck through instead.
    RemoveItem {
        index: usize,
        description: String,
    },
    /// Prepares a forward of the mail to this address (an unsent draft; nothing is sent).
    Forward {
        to: String,
    },
    /// Takes the prepared forward back.
    CancelForward {
        to: String,
    },
    /// Something that happened which is not about one mail's decision (the note says what).
    Event,
}

/// How much a log entry needs the person's attention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    #[default]
    Info,
    /// Something is missing or was not done as wished.
    Warning,
    /// Something failed.
    Error,
}

/// One line of the decision log (JSONL). Later this is what a model learns from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub unix_time: u64,
    pub backend: String,
    pub mail_id: String,
    pub from: String,
    pub subject: String,
    pub folder_before: String,
    pub action: Action,
    pub net_cents: Option<i64>,
    /// `false` in dry run or when the backend refused.
    pub applied: bool,
    pub note: String,
    /// Lines written before there were levels count as information.
    #[serde(default)]
    pub level: Level,
}

/// Writes one log entry as a line of text.
pub type LineFormat = fn(&LogEntry) -> String;

/// Seconds since 1970 (UTC).
/// Appends one line. A log that cannot be written must not block the work: the log in memory stays.
pub(crate) fn append_line(path: &std::path::Path, line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        // One entry, one line, whatever a note or a subject holds.
        let _ = writeln!(file, "{}", line.replace(['\r', '\n'], " "));
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Session {
    /// Appends each decision to this JSONL file as it happens. What is already in the file is
    /// read into the log; lines that cannot be read are left where they are.
    pub fn with_log_file(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        if let Ok(text) = std::fs::read_to_string(&path) {
            let earlier = text
                .lines()
                .filter_map(|line| serde_json::from_str::<LogEntry>(line).ok());
            self.log = earlier.collect();
        }
        self.log_path = Some(path);
        self
    }

    /// Writes every entry also as a line of text to `path`. A file that is not there yet starts
    /// with what the log already holds, so call this after [`Self::with_log_file`].
    pub fn with_text_log(mut self, path: impl Into<PathBuf>, line: LineFormat) -> Self {
        let path = path.into();
        if !path.exists() {
            for entry in &self.log {
                append_line(&path, &line(entry));
            }
        }
        self.text_log = Some((path, line));
        self
    }

    /// Logs something that is not a decision about a mail, such as saving the actions. `mail` is
    /// `(id, subject)` when it concerns one.
    pub fn event(&mut self, note: impl Into<String>, mail: Option<(&str, &str)>) {
        self.report(Level::Info, note, mail);
    }

    /// Like [`Self::event`], for something that needs attention.
    pub fn report(&mut self, level: Level, note: impl Into<String>, mail: Option<(&str, &str)>) {
        let (mail_id, subject) = mail.unwrap_or_default();
        self.record(LogEntry {
            unix_time: now(),
            backend: self.backend.label(),
            mail_id: mail_id.into(),
            from: String::new(),
            subject: subject.into(),
            folder_before: String::new(),
            action: Action::Event,
            net_cents: None,
            applied: true,
            note: note.into(),
            level,
        });
    }

    pub(crate) fn record(&mut self, entry: LogEntry) {
        self.write_line(&entry);
        self.log.push(entry);
    }

    pub(crate) fn write_line(&self, entry: &LogEntry) {
        if let Some(path) = &self.log_path
            && let Ok(line) = serde_json::to_string(entry)
        {
            append_line(path, &line);
        }
        if let Some((path, line)) = &self.text_log {
            append_line(path, &line(entry));
        }
    }
}
