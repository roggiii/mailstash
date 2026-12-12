//! Carrying out what the person decided for one mail.

use super::*;

impl Session {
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

    pub(crate) fn perform(&mut self, mail: &Mail, action: Action) -> Result<LogEntry, SessionError> {
        let invoice = self.assess(mail);
        let mut applied = false;
        let mut note = String::new();
        let mut level = Level::Info;

        match &action {
            // Only planned here; [`Session::run_jobs`] moves.
            Action::MoveTo(folder) => {
                note = if *folder == mail.folder {
                    "bleibt, wo sie ist".into()
                } else {
                    format!("soll nach {folder} verschoben werden")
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
                note = Self::tag_change(&before, tags);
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

        let entry = LogEntry {
            unix_time: now(),
            backend: self.backend.label(),
            mail_id: mail.id.clone(),
            from: mail.from.clone(),
            subject: mail.subject.clone(),
            folder_before: mail.folder.clone(),
            action,
            net_cents: invoice.net_cents,
            applied,
            note,
            level,
        };
        self.record(entry.clone());
        Ok(entry)
    }

    /// What changes from the tags `before` to `after`, in words.
    fn tag_change(before: &[String], after: &[String]) -> String {
        let only_in = |these: &[String], those: &[String]| {
            let names: Vec<&str> = these
                .iter()
                .filter(|t| !those.contains(t))
                .map(String::as_str)
                .collect();
            names.join(", ")
        };
        let mut parts = Vec::new();
        let added = only_in(after, before);
        if !added.is_empty() {
            parts.push(format!("Aktion: {added}"));
        }
        let removed = only_in(before, after);
        if !removed.is_empty() {
            parts.push(format!("Aktion entfernt: {removed}"));
        }
        parts.join(" · ")
    }
}
