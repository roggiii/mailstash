//! Undo and redo. Every change the person makes is one step: it remembers what the tags, the
//! inventory list, the drafts and the chosen folder were before and after.

use std::path::PathBuf;

use super::{Action, Level, LogEntry, Session, SessionError, now};
use crate::actions::Effect;
use crate::forward;
use crate::inventory::InventoryItem;
use crate::invoice::PaidStatus;
use crate::mail::Mail;

/// How many steps can be taken back.
const LIMIT: usize = 100;

/// What a step can change, as it was before the change.
pub(super) struct Snapshot {
    tags: Option<Vec<String>>,
    items: Vec<InventoryItem>,
    /// The mail's possible forward drafts: address, file and text (`None`: no file).
    drafts: Vec<(String, PathBuf, Option<String>)>,
    /// Where the person had last sent the mail.
    assigned: Option<String>,
}

/// A mail's tags; `None` when it has none.
type Tags = Option<Vec<String>>;

#[derive(Default)]
pub(super) struct Step {
    label: String,
    /// The mail the step is about; empty for a run of jobs.
    mail_id: String,
    subject: String,
    /// `(before, after)` for what the step changed.
    tags: Option<(Tags, Tags)>,
    items: Option<(Vec<InventoryItem>, Vec<InventoryItem>)>,
    drafts: Vec<Draft>,
    moves: Vec<Moved>,
}

struct Draft {
    mail_id: String,
    subject: String,
    address: String,
    path: PathBuf,
    before: Option<String>,
    after: Option<String>,
}

struct Moved {
    /// The log line of the move, as the template for the lines of undo and redo. `applied` tells a
    /// move that was made from one that was only chosen.
    entry: LogEntry,
    from: String,
    to: String,
}

impl Step {
    pub(super) fn new(label: &str) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    /// Notes the drafts of this mail that changed since `before`.
    pub(super) fn add_drafts(&mut self, mail: &Mail, before: Snapshot) {
        for (address, path, old) in before.drafts {
            let new = std::fs::read_to_string(&path).ok();
            if old != new {
                self.drafts.push(Draft {
                    mail_id: mail.id.clone(),
                    subject: mail.subject.clone(),
                    address,
                    path,
                    before: old,
                    after: new,
                });
            }
        }
    }

    pub(super) fn add_move(&mut self, entry: LogEntry, from: String, to: String) {
        self.moves.push(Moved { entry, from, to });
    }
}

impl Session {
    pub(super) fn snapshot(&self, mail: &Mail) -> Snapshot {
        let mut drafts: Vec<(String, PathBuf, Option<String>)> = Vec::new();
        if let Some(outbox) = &self.outbox {
            for action in &self.actions {
                let Effect::Forward { to } = &action.effect else {
                    continue;
                };
                let to = to.trim();
                if to.is_empty() || drafts.iter().any(|d| d.0 == to) {
                    continue;
                }
                let path = forward::draft_path(outbox, mail, to);
                let text = std::fs::read_to_string(&path).ok();
                drafts.push((to.to_string(), path, text));
            }
        }
        Snapshot {
            tags: self.tags.get(&mail.id).cloned(),
            items: self.inventory.items.clone(),
            drafts,
            assigned: self.planned_folder(&mail.id),
        }
    }

    /// Notes what changed since `before` as one step. `moved` is the log line of a chosen move.
    pub(super) fn remember(&mut self, mail: &Mail, mut before: Snapshot, label: String, moved: Option<&LogEntry>) {
        let mut step = Step {
            label,
            mail_id: mail.id.clone(),
            subject: mail.subject.clone(),
            ..Step::default()
        };
        let tags = self.tags.get(&mail.id).cloned();
        if before.tags != tags {
            step.tags = Some((before.tags.take(), tags));
        }
        if before.items != self.inventory.items {
            step.items = Some((std::mem::take(&mut before.items), self.inventory.items.clone()));
        }
        if let Some(entry) = moved
            && let Action::MoveTo(to) = &entry.action
        {
            let from = before.assigned.take().unwrap_or_else(|| entry.folder_before.clone());
            if from != *to {
                step.add_move(entry.clone(), from, to.clone());
            }
        }
        step.add_drafts(mail, before);
        self.push_step(step);
    }

    /// Notes a correction made directly in the inventory list; `before` is the list as it was.
    pub fn remember_inventory(&mut self, before: Vec<InventoryItem>, mail_id: &str, subject: &str, label: &str) {
        if before == self.inventory.items {
            return;
        }
        self.push_step(Step {
            label: label.into(),
            mail_id: mail_id.into(),
            subject: subject.into(),
            items: Some((before, self.inventory.items.clone())),
            ..Step::default()
        });
    }

    pub(super) fn push_step(&mut self, step: Step) {
        if step.tags.is_none() && step.items.is_none() && step.drafts.is_empty() && step.moves.is_empty() {
            return;
        }
        self.redone.clear();
        self.done.push(step);
        if self.done.len() > LIMIT {
            self.done.remove(0);
        }
    }

    /// Forgets all steps, when something changed that they cannot restore.
    pub(super) fn forget_steps(&mut self) {
        self.done.clear();
        self.redone.clear();
    }

    /// What [`Self::undo`] would take back.
    pub fn undo_label(&self) -> Option<String> {
        self.done.last().map(describe)
    }

    /// What [`Self::redo`] would do again.
    pub fn redo_label(&self) -> Option<String> {
        self.redone.last().map(describe)
    }

    /// Takes the newest step back. Returns the mail's id and a line for the person.
    pub fn undo(&mut self) -> Result<(String, String), SessionError> {
        let step = self.done.pop().ok_or(SessionError::NothingToUndo)?;
        match self.apply(&step, false) {
            Ok(note) => {
                let result = (step.mail_id.clone(), note);
                self.redone.push(step);
                Ok(result)
            }
            Err(err) => {
                self.done.push(step);
                Err(err)
            }
        }
    }

    /// Does the step taken back last once more.
    pub fn redo(&mut self) -> Result<(String, String), SessionError> {
        let step = self.redone.pop().ok_or(SessionError::NothingToRedo)?;
        match self.apply(&step, true) {
            Ok(note) => {
                let result = (step.mail_id.clone(), note);
                self.done.push(step);
                Ok(result)
            }
            Err(err) => {
                self.redone.push(step);
                Err(err)
            }
        }
    }

    fn apply(&mut self, step: &Step, forward: bool) -> Result<String, SessionError> {
        let word = if forward { "Wiederhergestellt" } else { "Rückgängig" };
        let note = format!("{word}: {}", describe(step));
        let mut problems: Vec<String> = Vec::new();
        for moved in &step.moves {
            let target = if forward { &moved.to } else { &moved.from };
            let made = moved.entry.applied;
            if made && let Err(err) = self.backend.move_mail(&moved.entry.mail_id, target) {
                problems.push(format!("{}: {err}", moved.entry.subject));
                continue;
            }
            // A run that is taken back leaves its moves waiting, as they were before it.
            let (folder, applied) = if made {
                (moved.to.clone(), forward)
            } else {
                (target.clone(), false)
            };
            self.record(LogEntry {
                unix_time: now(),
                action: Action::MoveTo(folder),
                applied,
                note: note.clone(),
                level: Level::Info,
                ..moved.entry.clone()
            });
        }
        if let Some((before, after)) = &step.tags {
            match if forward { after } else { before } {
                Some(tags) => self.tags.insert(step.mail_id.clone(), tags.clone()),
                None => self.tags.remove(&step.mail_id),
            };
            if !self.save_tags() {
                problems.push("Speichern in der Datei fehlgeschlagen".into());
            }
        }
        if let Some((before, after)) = &step.items {
            self.inventory.items.clone_from(if forward { after } else { before });
            if !self.save_inventory() {
                problems.push("Speichern in der Datei fehlgeschlagen".into());
            }
        }
        for draft in &step.drafts {
            let (expected, wanted) = if forward {
                (&draft.before, &draft.after)
            } else {
                (&draft.after, &draft.before)
            };
            // A draft that was edited, sent or removed by hand is left alone.
            if std::fs::read_to_string(&draft.path).ok() != *expected {
                problems.push("Entwurf wurde inzwischen geändert und bleibt, wie er ist".into());
                continue;
            }
            let written = match wanted {
                Some(text) => draft
                    .path
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&draft.path, text)),
                None => std::fs::remove_file(&draft.path),
            };
            if written.is_err() {
                problems.push("Entwurf konnte nicht geändert werden".into());
                continue;
            }
            let to = draft.address.clone();
            let action = if wanted.is_some() {
                Action::Forward { to }
            } else {
                Action::CancelForward { to }
            };
            self.note_step(&draft.mail_id, &draft.subject, action, Level::Info, note.clone());
        }
        let (level, note) = if problems.is_empty() {
            (Level::Info, note)
        } else {
            (Level::Warning, format!("{note} – {}", problems.join(", ")))
        };
        self.note_step(&step.mail_id, &step.subject, Action::Event, level, note.clone());
        Ok(note)
    }

    fn note_step(&mut self, mail_id: &str, subject: &str, action: Action, level: Level, note: String) {
        self.record(LogEntry {
            unix_time: now(),
            backend: self.backend.label(),
            mail_id: mail_id.into(),
            from: String::new(),
            subject: subject.into(),
            folder_before: String::new(),
            action,
            suggested_folder: None,
            overrode_suggestion: false,
            paid: PaidStatus::Unknown,
            net_cents: None,
            applied: true,
            note,
            level,
        });
    }
}

fn describe(step: &Step) -> String {
    if step.subject.is_empty() {
        step.label.clone()
    } else {
        format!("{} ({})", step.label, step.subject)
    }
}
