//! A working session: one mailbox, a decision log and the inventory list.
//!
//! Choosing a folder or a forward only plans a job. The mailbox is written to by
//! [`Session::run_jobs`] alone, which cannot be undone, and on a production mailbox it needs an
//! explicit confirmation first. Nothing is ever deleted. A server mailbox sends a forward when the
//! jobs are run, and only then.

// The submodules are parts of this module, split off for size: they share its imports.
#![allow(clippy::wildcard_imports)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::actions::{self, ActionDef, Effect};
use crate::forward;
use crate::inventory::Inventory;
use crate::invoice::{Invoice, analyze};
use crate::mail::{Mail, MailBackend, MailError};

mod act;
mod history;
mod jobs;
mod log;
mod stock;
mod tags;
pub use jobs::{Job, PlannedMove, PlannedSend, Run, RunPlan, Task};
use log::now;
pub use log::{Action, Level, LineFormat, LogEntry};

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
    pub log: Vec<LogEntry>,
    /// The steps that can be taken back (newest last), and those taken back.
    done: Vec<history::Step>,
    redone: Vec<history::Step>,
    log_path: Option<PathBuf>,
    /// The same log for people to read: the file and how one entry is written as a line.
    text_log: Option<(PathBuf, LineFormat)>,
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
            log: Vec::new(),
            done: Vec::new(),
            redone: Vec::new(),
            log_path: None,
            text_log: None,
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

    /// Where drafts of forwards are written.
    pub fn with_outbox(mut self, dir: impl Into<PathBuf>) -> Self {
        self.outbox = Some(dir.into());
        self
    }

    /// Reads the mail's invoice data.
    pub fn assess(&self, mail: &Mail) -> Invoice {
        analyze(&mail.full_text())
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
}

#[cfg(test)]
mod tests;
