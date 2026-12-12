//! A working session: one mailbox, a decision log and the inventory list.
//!
//! Choosing a folder or a forward only plans a job. The mailbox is written to by
//! [`Session::run_jobs`] (and by undo of such a run) alone, and on a production mailbox it needs
//! an explicit confirmation first. Nothing is ever deleted and nothing is sent.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::actions::{self, ActionDef, Effect};
use crate::forward;
use crate::inventory::Inventory;
use crate::invoice::{Invoice, PaidStatus, analyze};
use crate::mail::{Mail, MailBackend, MailError};
use crate::rules::{RuleSet, Verdict};

mod history;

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
    /// What the rules suggested for this mail, if anything.
    pub suggested_folder: Option<String>,
    /// `true` when the person chose something other than the suggestion.
    pub overrode_suggestion: bool,
    pub paid: PaidStatus,
    pub net_cents: Option<i64>,
    /// `false` in dry run or when the backend refused.
    pub applied: bool,
    pub note: String,
    /// Lines written before there were levels count as information.
    #[serde(default)]
    pub level: Level,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("Produktivpostfach: Schreiben muss zuerst ausdrücklich bestätigt werden")]
    ProductionNotConfirmed,
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error("nichts zum Rückgängigmachen")]
    NothingToUndo,
    #[error("nichts zum Wiederherstellen")]
    NothingToRedo,
}

pub struct Session {
    backend: Box<dyn MailBackend>,
    production_confirmed: bool,
    pub inventory: Inventory,
    pub rules: RuleSet,
    pub log: Vec<LogEntry>,
    /// The steps that can be taken back (newest last), and those taken back.
    done: Vec<history::Step>,
    redone: Vec<history::Step>,
    log_path: Option<PathBuf>,
    /// The tags the person has set: mail id to its tags.
    pub tags: BTreeMap<String, Vec<String>>,
    tags_path: Option<PathBuf>,
    inventory_path: Option<PathBuf>,
    /// Set when the inventory file exists but cannot be read: it is then left alone, not overwritten.
    pub inventory_file_error: Option<String>,
    /// Set when the tags file exists but cannot be read: it is then left alone, not overwritten.
    pub tags_file_error: Option<String>,
    /// The person's actions; a mail's tags are the names of the actions set on it.
    pub actions: Vec<ActionDef>,
    actions_path: Option<PathBuf>,
    /// Set when the actions file exists but cannot be read: it is then left alone, not overwritten.
    pub actions_file_error: Option<String>,
    /// Folder for the drafts of forwards.
    outbox: Option<PathBuf>,
}

impl Session {
    pub fn new(backend: Box<dyn MailBackend>) -> Self {
        Self {
            backend,
            production_confirmed: false,
            inventory: Inventory::default(),
            rules: RuleSet::starter(),
            log: Vec::new(),
            done: Vec::new(),
            redone: Vec::new(),
            log_path: None,
            tags: BTreeMap::new(),
            tags_path: None,
            inventory_path: None,
            inventory_file_error: None,
            tags_file_error: None,
            actions: actions::default_actions(),
            actions_path: None,
            actions_file_error: None,
            outbox: None,
        }
    }

    /// Keeps the person's tags in this JSON file, reading what is already there. A file that cannot
    /// be read is never overwritten: the problem is reported in `tags_file_error` instead.
    pub fn with_tags_file(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(map) => {
                    self.tags = map;
                    self.tags_path = Some(path);
                }
                Err(err) => {
                    self.tags_file_error = Some(format!(
                        "{} ist beschädigt ({err}) und wird nicht überschrieben",
                        path.display()
                    ));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.tags_path = Some(path),
            Err(err) => {
                self.tags_file_error = Some(format!("{} nicht lesbar: {err}", path.display()));
            }
        }
        self
    }

    /// Keeps the person's actions in this JSON file, reading what is already there. A file that
    /// cannot be read is never overwritten: the problem is reported in `actions_file_error`.
    pub fn with_actions_file(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(list) => {
                    self.actions = list;
                    self.actions_path = Some(path);
                }
                Err(err) => {
                    self.actions_file_error = Some(format!(
                        "{} ist beschädigt ({err}) und wird nicht überschrieben",
                        path.display()
                    ));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.actions_path = Some(path),
            Err(err) => {
                self.actions_file_error = Some(format!("{} nicht lesbar: {err}", path.display()));
            }
        }
        self
    }

    /// Where drafts of forwards are written.
    pub fn with_outbox(mut self, dir: impl Into<PathBuf>) -> Self {
        self.outbox = Some(dir.into());
        self
    }

    /// Takes over an edited list of actions. `renames` are `(old, new)` names, so that mails keep
    /// their tags. Returns why not, if the list cannot be used or saved.
    pub fn set_actions(&mut self, list: Vec<ActionDef>, renames: &[(&str, &str)]) -> Result<(), String> {
        if let Some(problem) = actions::problem(&list) {
            return Err(problem);
        }
        // All at once, so that two actions can swap their names.
        let mut changed = false;
        for tag in self.tags.values_mut().flatten() {
            if let Some((_, new)) = renames.iter().find(|(old, new)| tag == old && old != new) {
                *tag = (*new).to_string();
                changed = true;
            }
        }
        if changed {
            self.save_tags();
            // The steps remember tags by their old names.
            self.forget_steps();
        }
        self.actions = list;
        let names: Vec<&str> = self.actions.iter().map(|a| a.name.as_str()).collect();
        let note = format!("Aktionen gespeichert: {}", names.join(", "));
        self.event(note, None);
        if let Some(path) = &self.actions_path {
            serde_json::to_string_pretty(&self.actions)
                .map_err(|e| e.to_string())
                .and_then(|json| std::fs::write(path, json).map_err(|e| e.to_string()))
                .map_err(|e| format!("Speichern fehlgeschlagen: {e}"))?;
        }
        Ok(())
    }

    /// Whether the mail carries an action that reads it onto the inventory list.
    pub fn wants_inventory(&self, mail_id: &str) -> bool {
        self.tags.get(mail_id).is_some_and(|tags| self.any_inventory(tags))
    }

    fn any_inventory(&self, tags: &[String]) -> bool {
        self.actions
            .iter()
            .any(|a| a.effect == Effect::Inventory && tags.contains(&a.name))
    }

    /// The addresses the actions among `tags` forward to.
    fn addresses(&self, tags: &[String]) -> Vec<String> {
        self.actions
            .iter()
            .filter(|a| tags.contains(&a.name))
            .filter_map(|a| match &a.effect {
                Effect::Forward { to } => Some(to.trim().to_string()),
                _ => None,
            })
            .collect()
    }

    /// Sets the action `name` on the mail, or takes it off, and does what the action says. Returns
    /// a line for the person.
    pub fn toggle_tag(&mut self, mail: &Mail, name: &str) -> Result<String, SessionError> {
        let Some(def) = self.actions.iter().find(|a| a.name == name).cloned() else {
            return Ok(format!("Die Aktion \"{name}\" gibt es nicht"));
        };
        let current = self.tags.get(&mail.id).cloned().unwrap_or_default();
        let on = !current.iter().any(|t| t == name);
        let mut next: Vec<String> = current.iter().filter(|t| *t != name).cloned().collect();
        if on {
            next.push(name.to_string());
        }
        // In the order of the actions; names no action has any more stay at the end, not lost.
        next.sort_by_key(|t| self.actions.iter().position(|a| &a.name == t).unwrap_or(usize::MAX));
        let had_inventory = self.any_inventory(&current);
        // The action and what it sets off are one step for undo.
        let before = self.snapshot(mail);
        let entry = self.perform(mail, Action::SetTags(next.clone()))?;
        let label = entry.note.clone();
        let follow_up = match &def.effect {
            Effect::Mark => None,
            Effect::Inventory => match (had_inventory, self.any_inventory(&next)) {
                (false, true) => Some(Action::AddToInventory),
                (true, false) => Some(Action::RemoveFromInventory),
                _ => None,
            },
            Effect::Forward { to } => {
                let to = to.trim().to_string();
                if to.is_empty() {
                    on.then_some(Action::Forward { to: to.clone() })
                } else if on {
                    // Only planned: the draft is written when the jobs are run.
                    None
                } else {
                    let unwanted = !self.addresses(&next).contains(&to) && self.forwarded(&mail.id, &to);
                    unwanted.then_some(Action::CancelForward { to: to.clone() })
                }
            }
        };
        let Some(action) = follow_up else {
            self.remember(mail, before, label, None);
            return Ok(match &def.effect {
                Effect::Forward { to } if on => {
                    format!("{} – Weiterleitung an {} vorgemerkt", entry.note, to.trim())
                }
                _ => entry.note,
            });
        };
        let note = self.perform(mail, action);
        self.remember(mail, before, label, None);
        let note = note?.note;
        Ok(match def.effect {
            Effect::Inventory => format!("Inventar: {note}"),
            _ => note,
        })
    }

    /// Keeps the inventory list in this JSON file, reading what is already there. A file that cannot
    /// be read is never overwritten: the problem is reported in `inventory_file_error` instead.
    pub fn with_inventory_file(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Inventory>(&text) {
                Ok(inventory) => {
                    self.inventory = inventory;
                    self.inventory_path = Some(path);
                }
                Err(err) => {
                    self.inventory_file_error = Some(format!(
                        "{} ist beschädigt ({err}) und wird nicht überschrieben",
                        path.display()
                    ));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.inventory_path = Some(path),
            Err(err) => {
                self.inventory_file_error = Some(format!("{} nicht lesbar: {err}", path.display()));
            }
        }
        self
    }

    /// Writes the inventory list to its file (after the person edited it, or an action changed it).
    pub fn save_inventory(&self) -> bool {
        let Some(path) = &self.inventory_path else {
            return true;
        };
        serde_json::to_string_pretty(&self.inventory)
            .ok()
            .is_some_and(|json| std::fs::write(path, json).is_ok())
    }

    /// Gives tags new names in everything stored (tags are kept by name). Returns whether anything
    /// changed; the file is rewritten then.
    pub fn rename_tags(&mut self, renames: &[(&str, &str)]) -> bool {
        // An action the person saved under an old name follows its tags.
        let mut renamed = false;
        for action in &mut self.actions {
            if let Some((_, new)) = renames.iter().find(|(old, _)| action.name == *old) {
                action.name = (*new).to_string();
                renamed = true;
            }
        }
        if renamed
            && let Some(path) = &self.actions_path
            && let Ok(json) = serde_json::to_string_pretty(&self.actions)
            && let Err(err) = std::fs::write(path, json)
        {
            self.report(Level::Error, format!("Speichern fehlgeschlagen: {err}"), None);
        }
        let mut changed = false;
        for tags in self.tags.values_mut() {
            for tag in tags.iter_mut() {
                if let Some((_, new)) = renames.iter().find(|(old, _)| tag == old) {
                    *tag = (*new).to_string();
                    changed = true;
                }
            }
        }
        if changed {
            self.save_tags();
        }
        changed
    }

    fn save_tags(&self) -> bool {
        let Some(path) = &self.tags_path else {
            return true;
        };
        serde_json::to_string_pretty(&self.tags)
            .ok()
            .is_some_and(|json| std::fs::write(path, json).is_ok())
    }

    pub fn with_rules(mut self, rules: RuleSet) -> Self {
        self.rules = rules;
        self
    }

    /// Reads the mail's invoice data and runs the user's rules over it.
    pub fn assess(&self, mail: &Mail) -> (Invoice, Verdict) {
        let mut invoice = analyze(&mail.full_text());
        let verdict = self.rules.evaluate(mail, &mut invoice);
        (invoice, verdict)
    }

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

    pub fn backend(&self) -> &dyn MailBackend {
        self.backend.as_ref()
    }

    pub fn add_folders(&mut self, folders: &[String]) -> Result<(), MailError> {
        self.backend.add_folders(folders)
    }

    /// Fetches new mail from the source.
    pub fn refresh(&mut self) -> Result<(), MailError> {
        self.backend.refresh()
    }

    /// Allows jobs to be run on a production mailbox.
    pub fn confirm_production(&mut self) {
        self.production_confirmed = true;
    }

    pub fn folders(&self) -> Result<Vec<String>, MailError> {
        self.backend.folders()
    }

    pub fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError> {
        self.backend.list(folder)
    }

    /// Where the person wants this mail to go, as long as it has not been moved there.
    pub fn planned_folder(&self, mail_id: &str) -> Option<String> {
        self.planned_move(mail_id).map(|(_, to)| to)
    }

    /// The log line of the last choice for this mail, if that move is still to be made.
    fn planned_move(&self, mail_id: &str) -> Option<(&LogEntry, String)> {
        let backend = self.backend.label();
        let last = self
            .log
            .iter()
            .rev()
            .find(|e| e.mail_id == mail_id && e.backend == backend && matches!(e.action, Action::MoveTo(_)))?;
        match &last.action {
            Action::MoveTo(to) if !last.applied && *to != last.folder_before => Some((last, to.clone())),
            _ => None,
        }
    }

    /// Whether the draft of this forward has been written (and not been taken back since).
    fn forwarded(&self, mail_id: &str, address: &str) -> bool {
        let backend = self.backend.label();
        let mut lines = self
            .log
            .iter()
            .rev()
            .filter(|e| e.mail_id == mail_id && e.backend == backend);
        lines
            .find_map(|e| match &e.action {
                Action::Forward { to } if to == address => Some(e.applied),
                Action::CancelForward { to } if to == address => Some(false),
                _ => None,
            })
            .unwrap_or(false)
    }

    /// What is waiting to be done: the moves chosen (the last choice per mail counts) and the
    /// forwards whose draft is not written yet.
    pub fn jobs(&self) -> Vec<Job> {
        let mut jobs = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for entry in self.log.iter().rev() {
            if matches!(entry.action, Action::MoveTo(_))
                && seen.insert(&entry.mail_id)
                && let Some((last, to)) = self.planned_move(&entry.mail_id)
            {
                jobs.push(Job {
                    mail_id: last.mail_id.clone(),
                    subject: last.subject.clone(),
                    task: Task::Move {
                        from: last.folder_before.clone(),
                        to,
                    },
                });
            }
        }
        jobs.reverse();
        for (id, names) in &self.tags {
            // The tags are kept by mail id; the log knows what the mail is called.
            let subject = self
                .log
                .iter()
                .rev()
                .find(|e| e.mail_id == *id && !e.subject.is_empty())
                .map_or_else(|| id.clone(), |e| e.subject.clone());
            let mut addresses = Vec::new();
            for action in self.actions.iter().filter(|a| names.contains(&a.name)) {
                let Effect::Forward { to } = &action.effect else {
                    continue;
                };
                let to = to.trim();
                // One address gets the mail once, however many actions name it.
                if !to.is_empty() && (addresses.contains(&to) || self.forwarded(id, to)) {
                    continue;
                }
                addresses.push(to);
                jobs.push(Job {
                    mail_id: id.clone(),
                    subject: subject.clone(),
                    task: Task::Action {
                        name: action.name.clone(),
                        effect: action.effect.clone(),
                    },
                });
            }
        }
        jobs
    }

    /// How many moves and forwards [`Self::run_jobs`] would do now.
    pub fn runnable_jobs(&self) -> (usize, usize) {
        let jobs = self.jobs();
        let moves = jobs.iter().filter(|j| matches!(j.task, Task::Move { .. })).count();
        let forwards = jobs.iter().filter(|j| j.address().is_some()).count();
        (moves, forwards)
    }

    /// Does the waiting jobs: writes the drafts of the forwards and moves the mails. The whole run
    /// is one step for undo. A job that fails is reported and stays waiting.
    pub fn run_jobs(&mut self) -> Result<Run, SessionError> {
        if self.backend.is_production() && !self.production_confirmed {
            return Err(SessionError::ProductionNotConfirmed);
        }
        let jobs = self.jobs();
        let mut mails = std::collections::HashMap::new();
        for folder in self.backend.folders()? {
            for mail in self.backend.list(&folder)? {
                mails.insert(mail.id.clone(), mail);
            }
        }
        let mut run = Run::default();
        let mut step = history::Step::new("Jobs ausgeführt");
        // Forwards first, while every mail is still where it was.
        for job in &jobs {
            let Some(to) = job.address() else {
                continue;
            };
            let Some(mail) = mails.get(&job.mail_id) else {
                run.problems.push(format!("{}: nicht in dieser Quelle", job.subject));
                continue;
            };
            let before = self.snapshot(mail);
            let entry = self.perform(mail, Action::Forward { to })?;
            if entry.applied {
                run.drafts += 1;
                step.add_drafts(mail, before);
            } else {
                run.problems.push(format!("{}: {}", job.subject, entry.note));
            }
        }
        for job in &jobs {
            let Task::Move { to, .. } = &job.task else {
                continue;
            };
            let Some(mail) = mails.get(&job.mail_id) else {
                run.problems.push(format!("{}: nicht in dieser Quelle", job.subject));
                continue;
            };
            let Some((planned, _)) = self.planned_move(&job.mail_id) else {
                continue;
            };
            let planned = planned.clone();
            if let Err(err) = self.backend.move_mail(&job.mail_id, to) {
                let problem = format!("{}: {err}", job.subject);
                self.report(Level::Error, problem.clone(), Some((&job.mail_id, &job.subject)));
                run.problems.push(problem);
                continue;
            }
            let entry = LogEntry {
                unix_time: now(),
                folder_before: mail.folder.clone(),
                applied: true,
                note: format!("nach {to} verschoben"),
                level: Level::Info,
                ..planned
            };
            self.record(entry.clone());
            run.moved += 1;
            step.add_move(entry, mail.folder.clone(), to.clone());
        }
        self.push_step(step);
        Ok(run)
    }

    /// Takes back a move that was only chosen: the mail stays where it is.
    pub fn drop_move(&mut self, mail_id: &str) {
        let Some((last, _)) = self.planned_move(mail_id) else {
            return;
        };
        let last = last.clone();
        let mail = Mail {
            id: last.mail_id.clone(),
            subject: last.subject.clone(),
            folder: last.folder_before.clone(),
            ..Mail::default()
        };
        let before = self.snapshot(&mail);
        let entry = LogEntry {
            unix_time: now(),
            action: Action::MoveTo(last.folder_before.clone()),
            note: "Auftrag entfernt: nicht verschieben".into(),
            level: Level::Info,
            ..last
        };
        self.record(entry.clone());
        self.remember(&mail, before, "Auftrag entfernt".into(), Some(&entry));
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
            suggested_folder: None,
            overrode_suggestion: false,
            paid: PaidStatus::Unknown,
            net_cents: None,
            applied: true,
            note: note.into(),
            level,
        });
    }

    /// Runs one action on one mail, logs it and returns the log entry.
    pub fn act(&mut self, mail: &Mail, action: Action) -> Result<LogEntry, SessionError> {
        let before = self.snapshot(mail);
        let entry = self.perform(mail, action)?;
        let label = match &entry.action {
            Action::MoveTo(folder) => format!("Verschieben nach {folder}"),
            _ => entry.note.clone(),
        };
        self.remember(mail, before, label, Some(&entry));
        Ok(entry)
    }

    fn perform(&mut self, mail: &Mail, action: Action) -> Result<LogEntry, SessionError> {
        let (invoice, verdict) = self.assess(mail);
        let suggestion = verdict.folder;
        let mut applied = false;
        let mut note = String::new();
        let mut level = Level::Info;

        match &action {
            // Only planned here; [`Session::run_jobs`] moves.
            Action::MoveTo(folder) => {
                note = if *folder == mail.folder {
                    "bleibt, wo sie ist".into()
                } else {
                    format!("vorgemerkt: nach {folder}")
                };
            }
            Action::AddToInventory => {
                let added = self.inventory.add_from_invoice(mail, &invoice);
                applied = added > 0;
                note = format!("{added} Position(en) übernommen");
                if added > 0 && invoice.lines.is_empty() && invoice.net_cents.is_none() {
                    note.push_str(" – nichts aus der Rechnung gelesen, Zeile bitte von Hand ausfüllen");
                    level = Level::Warning;
                }
                if added > 0
                    && mail
                        .attachments
                        .iter()
                        .any(|a| a.note.as_deref().is_some_and(|n| n.contains("OCR")))
                {
                    note.push_str(" (ein PDF hat keinen Text: OCR nötig)");
                    level = Level::Warning;
                }
                if added > 0 && !self.save_inventory() {
                    note.push_str(" (Speichern in der Datei fehlgeschlagen)");
                    level = Level::Error;
                }
            }
            Action::RemoveFromInventory => {
                let removed = self.inventory.remove_mail(&mail.id);
                applied = removed > 0;
                note = format!("{removed} Position(en) aus dem Inventar entfernt");
                if removed > 0 && !self.save_inventory() {
                    note.push_str(" (Speichern in der Datei fehlgeschlagen)");
                    level = Level::Error;
                }
            }
            Action::SetItemSkipped { index, skipped, .. } => {
                let row = self
                    .inventory
                    .items
                    .iter_mut()
                    .filter(|i| i.mail_id == mail.id)
                    .nth(*index);
                match row {
                    Some(item) => {
                        item.skipped = *skipped;
                        applied = true;
                        // Short in the status line; the log keeps the whole description in the action.
                        let short: String = if item.description.chars().count() > 60 {
                            let cut: String = item.description.chars().take(59).collect();
                            format!("{cut}…")
                        } else {
                            item.description.clone()
                        };
                        note = if *skipped {
                            format!("Position gestrichen: {short}")
                        } else {
                            format!("Position wieder aufgenommen: {short}")
                        };
                        if !self.save_inventory() {
                            note.push_str(" (Speichern in der Datei fehlgeschlagen)");
                            level = Level::Error;
                        }
                    }
                    None => {
                        note = "Diese Position gibt es nicht".into();
                        level = Level::Error;
                    }
                }
            }
            Action::Forward { to } => match &self.outbox {
                _ if to.is_empty() => {
                    note = "Keine Adresse hinterlegt (Reiter Aktionen): nichts vorbereitet".into();
                    level = Level::Warning;
                }
                None => {
                    note = "Kein Ausgangsordner: nichts vorbereitet".into();
                    level = Level::Error;
                }
                Some(outbox) => {
                    let path = forward::draft_path(outbox, mail, to);
                    // A draft that is already there may have been edited: it is not overwritten.
                    let written = if path.exists() {
                        Ok(())
                    } else {
                        std::fs::create_dir_all(outbox).and_then(|()| std::fs::write(&path, forward::draft(mail, to)))
                    };
                    match written {
                        Ok(()) => {
                            applied = true;
                            note = format!("Entwurf an {to} liegt in {} (noch nicht gesendet)", path.display());
                            if !forward::left_behind(mail).is_empty() {
                                note.push_str(" – nicht alle Anhänge dabei");
                                level = Level::Warning;
                            }
                        }
                        Err(err) => {
                            note = format!("Entwurf nicht geschrieben: {err}");
                            level = Level::Error;
                        }
                    }
                }
            },
            Action::CancelForward { to } => {
                // Anything but a removed draft leaves something for the person to check.
                level = Level::Warning;
                let path = self.outbox.as_ref().map(|o| forward::draft_path(o, mail, to));
                note = match path {
                    // Only a draft that is still as written is removed.
                    Some(path) if std::fs::read_to_string(&path).is_ok_and(|t| t == forward::draft(mail, to)) => {
                        applied = std::fs::remove_file(&path).is_ok();
                        level = if applied { Level::Info } else { Level::Error };
                        format!("Entwurf an {to} entfernt")
                    }
                    Some(path) if path.exists() => "Entwurf wurde geändert und bleibt liegen".into(),
                    _ => "Kein Entwurf mehr da (schon gesendet oder verschoben?)".into(),
                };
            }
            Action::Event => {}
            Action::Skip => note = "übersprungen".into(),
            Action::SetTags(tags) => {
                let before = self.tags.get(&mail.id).cloned().unwrap_or_default();
                let added: Vec<&str> = tags
                    .iter()
                    .filter(|t| !before.contains(t))
                    .map(String::as_str)
                    .collect();
                let removed: Vec<&str> = before
                    .iter()
                    .filter(|t| !tags.contains(t))
                    .map(String::as_str)
                    .collect();
                let mut parts = Vec::new();
                if !added.is_empty() {
                    parts.push(format!("Aktion gesetzt: {}", added.join(", ")));
                }
                if !removed.is_empty() {
                    parts.push(format!("Aktion entfernt: {}", removed.join(", ")));
                }
                note = parts.join(" · ");
                if tags.is_empty() {
                    self.tags.remove(&mail.id);
                } else {
                    self.tags.insert(mail.id.clone(), tags.clone());
                }
                applied = true;
                if !self.save_tags() {
                    note.push_str(" (Speichern in der Datei fehlgeschlagen)");
                    level = Level::Error;
                }
            }
        }

        let overrode = match (&action, &suggestion) {
            (Action::MoveTo(f), Some(s)) => f != s,
            (Action::MoveTo(_), None) => true,
            _ => false,
        };
        let entry = LogEntry {
            unix_time: now(),
            backend: self.backend.label(),
            mail_id: mail.id.clone(),
            from: mail.from.clone(),
            subject: mail.subject.clone(),
            folder_before: mail.folder.clone(),
            action,
            suggested_folder: suggestion,
            overrode_suggestion: overrode,
            paid: invoice.paid,
            net_cents: invoice.net_cents,
            applied,
            note,
            level,
        };
        self.record(entry.clone());
        Ok(entry)
    }

    fn record(&mut self, entry: LogEntry) {
        self.write_line(&entry);
        self.log.push(entry);
    }

    fn write_line(&self, entry: &LogEntry) {
        if let Some(path) = &self.log_path
            && let Ok(line) = serde_json::to_string(entry)
            && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path)
        {
            // A log that cannot be written must not block the work; the in-memory log remains.
            let _ = writeln!(file, "{line}");
        }
    }
}

/// Something that is waiting to be done with a mail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub mail_id: String,
    pub subject: String,
    pub task: Task,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// A move that is chosen but not made.
    Move { from: String, to: String },
    /// An action set on the mail, with what it does.
    Action { name: String, effect: Effect },
}

impl Job {
    /// The address, when this is a forward that can be made.
    fn address(&self) -> Option<String> {
        match &self.task {
            Task::Action {
                effect: Effect::Forward { to },
                ..
            } if !to.trim().is_empty() => Some(to.trim().to_string()),
            _ => None,
        }
    }
}

/// What one run of the jobs did.
#[derive(Debug, Default)]
pub struct Run {
    pub moved: usize,
    pub drafts: usize,
    pub problems: Vec<String>,
}

/// Seconds since 1970 (UTC).
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::MockBackend;

    fn invoice_mail(id: &str, body: &str) -> Mail {
        Mail {
            id: id.into(),
            folder: "Inbox".into(),
            from: "Lieferant".into(),
            subject: "Rechnung 1".into(),
            body: body.into(),
            ..Mail::default()
        }
    }

    fn session(production: bool, mails: Vec<Mail>) -> Session {
        struct Prod(MockBackend);
        impl MailBackend for Prod {
            fn label(&self) -> String {
                "prod".into()
            }
            fn is_production(&self) -> bool {
                true
            }
            fn folders(&self) -> Result<Vec<String>, MailError> {
                self.0.folders()
            }
            fn list(&self, f: &str) -> Result<Vec<Mail>, MailError> {
                self.0.list(f)
            }
            fn add_folders(&mut self, f: &[String]) -> Result<(), MailError> {
                self.0.add_folders(f)
            }
            fn move_mail(&mut self, id: &str, to: &str) -> Result<(), MailError> {
                self.0.move_mail(id, to)
            }
        }
        let mock = MockBackend::new(&["Inbox", "Rechnungen offen", "Rechnungen bezahlt"], mails);
        let mut rules = RuleSet::starter();
        rules.rules.push(crate::rules::Rule {
            name: "Ordner: offene Rechnung".into(),
            enabled: true,
            conditions: vec![crate::rules::Condition {
                field: crate::rules::Field::Status,
                op: crate::rules::Op::Contains,
                value: "offen".into(),
            }],
            outcome: crate::rules::Outcome {
                move_to: Some("Rechnungen offen".into()),
                ..Default::default()
            },
        });
        if production {
            Session::new(Box::new(Prod(mock))).with_rules(rules)
        } else {
            Session::new(Box::new(mock)).with_rules(rules)
        }
    }

    #[test]
    fn choosing_a_folder_only_plans_and_running_the_jobs_moves_and_can_be_undone() {
        let m = invoice_mail("1", "Rechnungsnummer: A1\nZahlbar bis 1.1.");
        let mut s = session(false, vec![m.clone()]);
        let e = s.act(&m, Action::MoveTo("Rechnungen bezahlt".into())).unwrap();
        assert!(!e.applied && e.overrode_suggestion);
        assert_eq!(s.list("Inbox").unwrap().len(), 1, "nothing moved yet");
        assert_eq!(s.runnable_jobs(), (1, 0));
        let run = s.run_jobs().unwrap();
        assert_eq!((run.moved, run.problems.len()), (1, 0), "{run:?}");
        assert_eq!(s.list("Rechnungen bezahlt").unwrap().len(), 1);
        assert!(s.jobs().is_empty() && s.planned_folder("1").is_none());
        s.undo().unwrap();
        assert_eq!(s.list("Inbox").unwrap().len(), 1);
        assert_eq!(s.jobs().len(), 1, "waiting again");
        s.redo().unwrap();
        assert_eq!(s.list("Rechnungen bezahlt").unwrap().len(), 1);
        assert!(s.jobs().is_empty());
        assert!(matches!(s.redo(), Err(SessionError::NothingToRedo)));
    }

    #[test]
    fn production_needs_confirmation_before_writing() {
        let m = invoice_mail("1", "x");
        let mut s = session(true, vec![m.clone()]);
        s.act(&m, Action::MoveTo("Rechnungen offen".into())).unwrap();
        assert!(matches!(s.run_jobs(), Err(SessionError::ProductionNotConfirmed)));
        assert_eq!(s.list("Inbox").unwrap().len(), 1);
        s.confirm_production();
        assert_eq!(s.run_jobs().unwrap().moved, 1);
    }

    #[test]
    fn inventory_action_collects_net_items_without_moving() {
        let m = invoice_mail(
            "1",
            "Rechnungsnummer: A1\n1 x Dock    50,00    50,00 EUR\nNettobetrag: 50,00 EUR",
        );
        let mut s = session(false, vec![m.clone()]);
        let e = s.act(&m, Action::AddToInventory).unwrap();
        assert!(e.applied);
        assert_eq!(s.inventory.total_net_cents(), 5_000);
        assert_eq!(s.list("Inbox").unwrap().len(), 1);
    }

    #[test]
    fn the_log_is_written_as_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_log_file(&path);
        s.act(&m, Action::Skip).unwrap();
        s.act(&m, Action::Skip).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        let back: LogEntry = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(back.action, Action::Skip);
    }

    #[test]
    fn tags_are_kept_in_a_file_and_the_log_and_an_empty_set_clears_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tags.json");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_tags_file(&file);
        let tags = vec!["Buchhaltung gezahlt".to_string(), "Inventarisieren".to_string()];
        let e = s.act(&m, Action::SetTags(tags.clone())).unwrap();
        assert!(e.applied && e.note.contains("Inventarisieren"));
        assert_eq!(s.tags.get("1"), Some(&tags));
        // A new session (the next start of the program) knows them.
        let again = session(false, vec![m.clone()]).with_tags_file(&file);
        assert_eq!(again.tags.get("1"), Some(&tags));
        // The mailbox is not touched by this.
        assert_eq!(s.list("Inbox").unwrap().len(), 1);
        assert!(s.act(&m, Action::SetTags(Vec::new())).unwrap().applied);
        assert!(s.tags.is_empty());
        assert!(session(false, vec![m]).with_tags_file(&file).tags.is_empty());
    }

    #[test]
    fn a_damaged_tags_file_is_reported_and_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tags.json");
        std::fs::write(&file, "{ kaputt").unwrap();
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_tags_file(&file);
        assert!(s.tags_file_error.is_some());
        s.act(&m, Action::SetTags(vec!["Sonstiges".into()])).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ kaputt");
        assert!(s.tags.contains_key("1"), "still works for this run");
    }

    #[test]
    fn the_inventory_list_survives_a_restart_and_a_mail_can_be_taken_off_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("inventar.json");
        let m = invoice_mail(
            "1",
            "Rechnungsnummer: A1\n1 x Dock    50,00    50,00 EUR\nNettobetrag: 50,00 EUR",
        );
        let mut s = session(false, vec![m.clone()]).with_inventory_file(&file);
        assert!(s.act(&m, Action::AddToInventory).unwrap().applied);
        let again = session(false, vec![m.clone()]).with_inventory_file(&file);
        assert_eq!(again.inventory.items.len(), 1);
        assert_eq!(again.inventory.total_net_cents(), 5_000);
        let e = s.act(&m, Action::RemoveFromInventory).unwrap();
        assert!(e.applied && e.note.contains("1 Position"));
        assert!(
            session(false, vec![m])
                .with_inventory_file(&file)
                .inventory
                .items
                .is_empty()
        );
    }

    #[test]
    fn a_damaged_inventory_file_is_not_overwritten_and_an_empty_invoice_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("inventar.json");
        std::fs::write(&file, "{ kaputt").unwrap();
        let m = invoice_mail("1", "nichts Lesbares");
        let mut s = session(false, vec![m.clone()]).with_inventory_file(&file);
        assert!(s.inventory_file_error.is_some());
        let e = s.act(&m, Action::AddToInventory).unwrap();
        assert!(e.note.contains("von Hand ausfüllen"), "{}", e.note);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ kaputt");
    }

    #[test]
    fn tags_stored_under_an_old_name_are_renamed_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tags.json");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_tags_file(&file);
        s.act(&m, Action::SetTags(vec!["Alt".into(), "Bleibt".into()])).unwrap();
        assert!(s.rename_tags(&[("Alt", "Neu")]));
        assert!(!s.rename_tags(&[("Alt", "Neu")]), "nothing left to rename");
        assert_eq!(s.tags.get("1"), Some(&vec!["Neu".to_string(), "Bleibt".to_string()]));
        let again = session(false, vec![m]).with_tags_file(&file);
        assert_eq!(again.tags.get("1"), s.tags.get("1"));
    }

    #[test]
    fn an_action_forwards_once_per_address_and_taking_it_off_removes_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("ausgang");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()])
            .with_outbox(&out)
            .with_actions_file(dir.path().join("aktionen.json"));
        let drafts = || std::fs::read_dir(&out).map_or(0, Iterator::count);
        // Without an address nothing is written, and it says why.
        let note = s.toggle_tag(&m, "Buchhaltung").unwrap();
        assert!(note.contains("Keine Adresse"), "{note}");
        assert_eq!(s.log.last().map(|e| e.level), Some(Level::Warning));
        assert_eq!(drafts(), 0);
        s.toggle_tag(&m, "Buchhaltung").unwrap();
        let mut list = s.actions.clone();
        for a in &mut list {
            if let Effect::Forward { to } = &mut a.effect {
                *to = "buha@firma.example".into();
            }
        }
        s.set_actions(list, &[]).unwrap();
        assert!(s.toggle_tag(&m, "Buchhaltung").unwrap().contains("vorgemerkt"));
        s.toggle_tag(&m, "nicht gezahlt").unwrap();
        assert_eq!(drafts(), 0, "nothing before the jobs are run");
        assert_eq!(s.runnable_jobs(), (0, 1), "one address, one job");
        assert_eq!(s.run_jobs().unwrap().drafts, 1);
        assert_eq!(drafts(), 1);
        assert!(s.jobs().is_empty());
        s.toggle_tag(&m, "Buchhaltung").unwrap();
        assert_eq!(drafts(), 1, "still wanted by the other action");
        s.toggle_tag(&m, "nicht gezahlt").unwrap();
        assert_eq!(drafts(), 0);
        assert!(s.tags.is_empty());
    }

    #[test]
    fn actions_are_saved_checked_and_renaming_keeps_the_mails_tags() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("aktionen.json");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_actions_file(&file);
        s.toggle_tag(&m, "nicht gezahlt").unwrap();
        let mut list = s.actions.clone();
        list[1].name = "offen".into();
        s.set_actions(list.clone(), &[("nicht gezahlt", "offen")]).unwrap();
        assert_eq!(s.tags.get("1"), Some(&vec!["offen".to_string()]));
        assert_eq!(session(false, vec![m.clone()]).with_actions_file(&file).actions, list);
        list[0].name = "offen".into();
        assert!(s.set_actions(list, &[]).unwrap_err().contains("doppelt"));
        std::fs::write(&file, "{ kaputt").unwrap();
        let damaged = session(false, vec![m]).with_actions_file(&file);
        assert!(damaged.actions_file_error.is_some());
        assert_eq!(damaged.actions, actions::default_actions());
    }

    #[test]
    fn the_log_keeps_earlier_runs_and_says_what_was_set_and_taken_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log.jsonl");
        let m = invoice_mail("1", "x");
        let mut s = session(false, vec![m.clone()]).with_log_file(&file);
        s.toggle_tag(&m, "Buchhaltung").unwrap();
        s.event("Regeln gespeichert", None);
        let mut again = session(false, vec![m.clone()]).with_log_file(&file);
        assert_eq!(again.log, s.log);
        again.toggle_tag(&m, "nicht gezahlt").unwrap();
        let notes: Vec<&str> = again.log.iter().map(|e| e.note.as_str()).collect();
        assert!(notes.contains(&"Regeln gespeichert"), "{notes:?}");
        assert!(notes.contains(&"Aktion gesetzt: nicht gezahlt"), "{notes:?}");
        assert!(again.log.iter().all(|e| e.unix_time > 0));
        // A line written before there were levels still loads, as information.
        let line = serde_json::to_string(&again.log[0]).unwrap();
        let old = line
            .replace(",\"level\":\"Info\"", "")
            .replace(",\"level\":\"Warning\"", "");
        assert!(!old.contains("level"), "{old}");
        assert_eq!(serde_json::from_str::<LogEntry>(&old).unwrap().level, Level::Info);
    }

    #[test]
    fn a_struck_through_position_is_not_listed_or_exported_and_the_strike_can_be_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("inventar.json");
        let m = invoice_mail(
            "1",
            "Rechnung Nr. 5\n1 Kabel    10,00    10,00 EUR\n1 Porto    5,00    5,00 EUR\nNettobetrag: 15,00 EUR",
        );
        let mut s = session(false, vec![m.clone()]).with_inventory_file(&file);
        s.act(&m, Action::AddToInventory).unwrap();
        assert_eq!(s.inventory.items.len(), 2);
        let strike = |index, skipped| Action::SetItemSkipped {
            index,
            description: String::new(),
            skipped,
        };
        let e = s.act(&m, strike(1, true)).unwrap();
        assert!(e.applied && e.note.contains("gestrichen"), "{}", e.note);
        // The row stays with its mail, but is neither counted nor exported.
        assert_eq!(s.inventory.items.len(), 2);
        assert_eq!(s.inventory.listed().count(), 1);
        assert_eq!(s.inventory.total_net_cents(), 1_000);
        assert!(!s.inventory.to_csv().contains("Porto"));
        assert!(s.inventory.to_csv().contains("Kabel"));
        // It is kept in the file.
        let again = session(false, vec![m.clone()]).with_inventory_file(&file);
        assert_eq!(again.inventory.listed().count(), 1);
        // Taking the strike back brings the row back.
        s.act(&m, strike(1, false)).unwrap();
        assert_eq!(s.inventory.listed().count(), 2);
        assert!(s.inventory.to_csv().contains("Porto"));
        // A position that does not exist changes nothing.
        let none = s.act(&m, strike(7, true)).unwrap();
        assert!(!none.applied);
    }

    #[test]
    fn undo_and_redo_take_tags_inventory_drafts_and_chosen_folders_back_and_forth() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("ausgang");
        let tags_file = dir.path().join("tags.json");
        let m = invoice_mail(
            "1",
            "Rechnung Nr. 5\n1 Kabel    10,00    10,00 EUR\nNettobetrag: 10,00 EUR",
        );
        let mut s = session(false, vec![m.clone()])
            .with_outbox(&out)
            .with_tags_file(&tags_file);
        for a in &mut s.actions {
            if let Effect::Forward { to } = &mut a.effect {
                *to = "buha@firma.example".into();
            }
        }
        let drafts = || std::fs::read_dir(&out).map_or(0, Iterator::count);
        s.toggle_tag(&m, "Inventarisieren").unwrap();
        s.toggle_tag(&m, "Buchhaltung").unwrap();
        s.act(&m, Action::MoveTo("Rechnungen offen".into())).unwrap();
        s.act(&m, Action::MoveTo("Rechnungen bezahlt".into())).unwrap();
        let strike = Action::SetItemSkipped {
            index: 0,
            description: "Kabel".into(),
            skipped: true,
        };
        s.act(&m, strike).unwrap();
        assert_eq!((s.inventory.listed().count(), drafts(), s.jobs().len()), (0, 0, 2));
        s.run_jobs().unwrap();
        assert_eq!((drafts(), s.jobs().len()), (1, 0));
        s.undo().unwrap();
        assert_eq!((drafts(), s.jobs().len()), (0, 2), "the run is taken back as a whole");

        s.undo().unwrap();
        assert_eq!(s.inventory.listed().count(), 1, "the strike is taken back");
        s.undo().unwrap();
        let target = |s: &Session| s.planned_folder("1");
        assert_eq!(target(&s).as_deref(), Some("Rechnungen offen"));
        s.undo().unwrap();
        assert_eq!(s.jobs().len(), 1, "no move left");
        s.undo().unwrap();
        assert!(s.jobs().is_empty());
        s.undo().unwrap();
        assert!(s.tags.is_empty() && s.inventory.items.is_empty());
        assert!(
            session(false, vec![m.clone()])
                .with_tags_file(&tags_file)
                .tags
                .is_empty()
        );
        assert!(s.undo_label().is_none());

        while s.redo_label().is_some() {
            s.redo().unwrap();
        }
        assert_eq!((s.inventory.listed().count(), drafts(), s.jobs().len()), (0, 1, 0));
        assert_eq!(s.list("Rechnungen bezahlt").unwrap().len(), 1);

        // A new change ends what could be done again.
        s.undo().unwrap();
        s.toggle_tag(&m, "Buchhaltung").unwrap();
        assert!(s.redo_label().is_none());
    }

    #[test]
    fn jobs_list_the_last_chosen_move_and_the_set_actions_until_they_are_dropped() {
        let mail = invoice_mail("a", "Text");
        let mut s = session(false, vec![mail.clone()]);
        assert!(s.jobs().is_empty());
        s.act(&mail, Action::MoveTo("Rechnungen offen".into())).unwrap();
        s.act(&mail, Action::MoveTo("Rechnungen bezahlt".into())).unwrap();
        s.toggle_tag(&mail, "Buchhaltung").unwrap();
        let jobs = s.jobs();
        assert_eq!(jobs.len(), 2, "{jobs:?}");
        assert_eq!(
            jobs[0].task,
            Task::Move {
                from: "Inbox".into(),
                to: "Rechnungen bezahlt".into()
            }
        );
        assert!(matches!(&jobs[1].task, Task::Action { name, .. } if name == "Buchhaltung"));
        assert_eq!(jobs[1].subject, "Rechnung 1");
        s.drop_move("a");
        s.toggle_tag(&mail, "Buchhaltung").unwrap();
        assert!(s.jobs().is_empty(), "{:?}", s.jobs());
    }
}
