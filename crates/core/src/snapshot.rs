//! A server mailbox as last fetched. Moving a mail goes to the server; nothing is created there.

use std::sync::{Arc, Mutex, PoisonError};

use crate::mail::{Mail, MailBackend, MailError};

/// What was fetched from a server.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Folder paths with `/`, each before those inside it.
    pub folders: Vec<String>,
    pub mails: Vec<Mail>,
}

/// Whoever fetches anew puts it here.
pub type SharedSnapshot = Arc<Mutex<Snapshot>>;

/// Moves the mail with this id into this folder on the server.
pub type Mover = Box<dyn FnMut(&str, &str) -> Result<(), String>>;

pub struct SnapshotBackend {
    label: String,
    shared: SharedSnapshot,
    /// Without one the mailbox is only read.
    mover: Option<Mover>,
}

impl SnapshotBackend {
    pub fn new(label: impl Into<String>, shared: SharedSnapshot) -> Self {
        Self {
            label: label.into(),
            shared,
            mover: None,
        }
    }

    pub fn with_mover(mut self, mover: Mover) -> Self {
        self.mover = Some(mover);
        self
    }

    fn snapshot(&self) -> std::sync::MutexGuard<'_, Snapshot> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl MailBackend for SnapshotBackend {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn is_production(&self) -> bool {
        true
    }

    fn keeps_moves(&self) -> bool {
        self.mover.is_some()
    }

    /// A mailbox that is written to also sends. The window does that over the connection, in the
    /// background: [`MailBackend::forward`] is not used for it.
    fn sends(&self) -> bool {
        self.mover.is_some()
    }

    fn folders(&self) -> Result<Vec<String>, MailError> {
        Ok(self.snapshot().folders.clone())
    }

    fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError> {
        let snapshot = self.snapshot();
        if !snapshot.folders.iter().any(|f| f == folder) {
            return Err(MailError::NoSuchFolder(folder.into()));
        }
        Ok(snapshot.mails.iter().filter(|m| m.folder == folder).cloned().collect())
    }

    fn move_mail(&mut self, id: &str, to_folder: &str) -> Result<(), MailError> {
        let mover = self.mover.as_mut().ok_or(MailError::ReadOnly)?;
        let mut snapshot = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        if !snapshot.folders.iter().any(|f| f == to_folder) {
            return Err(MailError::NoSuchFolder(to_folder.into()));
        }
        let mail = snapshot
            .mails
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| MailError::NotFound(id.into()))?;
        mover(id, to_folder).map_err(MailError::Io)?;
        mail.folder = to_folder.into();
        Ok(())
    }

    /// The folders are those of the server: nothing is added.
    fn add_folders(&mut self, _folders: &[String]) -> Result<(), MailError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_is_shown_but_never_written_to() {
        let shared = SharedSnapshot::default();
        let mut backend = SnapshotBackend::new("Server", shared.clone());
        assert!(backend.folders().unwrap().is_empty());
        {
            let mut snapshot = shared.lock().unwrap();
            snapshot.folders = vec!["Inbox".into(), "Ablage".into()];
            snapshot.mails.push(Mail {
                id: "1".into(),
                folder: "Inbox".into(),
                ..Mail::default()
            });
        }
        backend.add_folders(&["Eigener".into()]).unwrap();
        assert_eq!(backend.folders().unwrap(), ["Inbox", "Ablage"]);
        assert!(matches!(backend.move_mail("1", "Ablage"), Err(MailError::ReadOnly)));
        assert_eq!(backend.list("Inbox").unwrap().len(), 1);
        assert!(backend.is_production());

        let moved = Arc::new(Mutex::new(Vec::new()));
        let seen = moved.clone();
        let mut backend = backend.with_mover(Box::new(move |id, folder| {
            seen.lock().unwrap().push(format!("{id} {folder}"));
            Ok(())
        }));
        backend.move_mail("1", "Ablage").unwrap();
        assert_eq!(*moved.lock().unwrap(), ["1 Ablage"]);
        assert_eq!(backend.list("Ablage").unwrap().len(), 1);
    }
}
