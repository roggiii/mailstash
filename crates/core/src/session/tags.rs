//! The actions and the tags the person sets on mails.

use super::*;
use crate::forward;

impl Session {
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

    pub(crate) fn any_inventory(&self, tags: &[String]) -> bool {
        self.actions
            .iter()
            .any(|a| a.effect == Effect::Inventory && tags.contains(&a.name))
    }

    /// Subject and text of a forward of the mail to `to`: those of the first of its actions which
    /// forwards there.
    pub(crate) fn words_for(&self, mail: &Mail, to: &str) -> (String, String) {
        let tags = self.tags.get(&mail.id);
        self.actions
            .iter()
            .filter(|a| tags.is_some_and(|tags| tags.contains(&a.name)))
            .find(|a| matches!(&a.effect, Effect::Forward { to: address } if address.trim() == to))
            .map_or_else(
                || (forward::subject_of(mail, ""), String::new()),
                |a| (forward::subject_of(mail, &a.subject), a.text.clone()),
            )
    }

    /// The draft of a forward as it is written now.
    pub(crate) fn draft_of(&self, mail: &Mail, to: &str) -> String {
        let tags = self.tags.get(&mail.id);
        let action = self
            .actions
            .iter()
            .filter(|a| tags.is_some_and(|tags| tags.contains(&a.name)))
            .find(|a| matches!(&a.effect, Effect::Forward { to: address } if address.trim() == to));
        let (subject, text) = action.map_or(("", ""), |a| (a.subject.as_str(), a.text.as_str()));
        forward::draft(mail, to, subject, text)
    }

    /// Whether `text` is a draft as the program writes it, with the words of any action or none:
    /// the action that made it may be off the mail by now.
    pub(crate) fn is_own_draft(&self, text: &str, mail: &Mail, to: &str) -> bool {
        let words = self.actions.iter().map(|a| (a.subject.as_str(), a.text.as_str()));
        words
            .chain([("", "")])
            .any(|(subject, own)| text == forward::draft(mail, to, subject, own))
    }

    /// The addresses the actions among `tags` forward to.
    pub(crate) fn addresses(&self, tags: &[String]) -> Vec<String> {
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
    /// a line for the person. A mail can still carry an action that was deleted: it is only taken
    /// off.
    pub fn toggle_tag(&mut self, mail: &Mail, name: &str) -> Result<String, SessionError> {
        let current = self.tags.get(&mail.id).cloned().unwrap_or_default();
        let def = match self.actions.iter().find(|a| a.name == name) {
            Some(def) => def.clone(),
            // What a deleted action did is no longer known: nothing follows from taking it off.
            None if current.iter().any(|t| t == name) => ActionDef {
                name: name.to_string(),
                effect: Effect::Mark,
                ..ActionDef::default()
            },
            None => return Ok(format!("Die Aktion \"{name}\" gibt es nicht")),
        };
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
                    // Only planned: it is sent, or the draft written, when the jobs are run.
                    None
                } else {
                    // What is sent cannot be taken back: it stays noted, so it is never sent twice.
                    let unwanted =
                        !self.backend.sends() && !self.addresses(&next).contains(&to) && self.forwarded(&mail.id, &to);
                    unwanted.then_some(Action::CancelForward { to: to.clone() })
                }
            }
        };
        let Some(action) = follow_up else {
            self.remember(mail, before, label, None);
            return Ok(entry.note);
        };
        let note = self.perform(mail, action);
        self.remember(mail, before, label, None);
        let note = note?.note;
        Ok(match def.effect {
            Effect::Inventory => format!("Inventar: {note}"),
            _ => note,
        })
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

    pub(crate) fn save_tags(&self) -> bool {
        let Some(path) = &self.tags_path else {
            return true;
        };
        serde_json::to_string_pretty(&self.tags)
            .ok()
            .is_some_and(|json| std::fs::write(path, json).is_ok())
    }
}
