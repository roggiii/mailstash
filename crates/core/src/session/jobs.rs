//! What is planned and how it is carried out.

use super::*;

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

/// A move that [`Session::begin_run`] listed to be made.
#[derive(Clone, Debug)]
pub struct PlannedMove {
    pub mail_id: String,
    pub subject: String,
    pub from: String,
    pub to: String,
}

/// A forward that [`Session::begin_run`] listed to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSend {
    pub mail_id: String,
    pub subject: String,
    pub to: String,
    /// The subject the forward gets.
    pub forward_subject: String,
    pub text: String,
}

/// The start of a run: what the drafts did already, and what is still to send and to move.
#[derive(Debug, Default)]
pub struct RunPlan {
    pub run: Run,
    pub sends: Vec<PlannedSend>,
    pub moves: Vec<PlannedMove>,
}

/// What one run of the jobs did.
#[derive(Debug, Default)]
pub struct Run {
    pub moved: usize,
    pub drafts: usize,
    pub sent: usize,
    pub problems: Vec<String>,
}

impl Session {
    /// Where the person wants this mail to go, as long as it has not been moved there.
    pub fn planned_folder(&self, mail_id: &str) -> Option<String> {
        self.planned_move(mail_id).map(|(_, to)| to)
    }

    /// The log line of the last choice for this mail, if that move is still to be made.
    pub(crate) fn planned_move(&self, mail_id: &str) -> Option<(&LogEntry, String)> {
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
    pub(crate) fn forwarded(&self, mail_id: &str, address: &str) -> bool {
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

    /// Id and subject of the mails that carry tags but for which no folder was ever chosen, so a
    /// run of the jobs leaves them where they are.
    pub fn tagged_without_folder(&self) -> Result<Vec<(String, String)>, SessionError> {
        let backend = self.backend.label();
        let mut unfiled = Vec::new();
        for folder in self.backend.folders()? {
            for mail in self.backend.list(&folder)? {
                if self.tags.get(&mail.id).is_none_or(|tags| tags.is_empty()) {
                    continue;
                }
                // The last choice counts; choosing the folder it was already in takes it back.
                let chosen =
                    self.log.iter().rev().find(|e| {
                        e.mail_id == mail.id && e.backend == backend && matches!(e.action, Action::MoveTo(_))
                    });
                let filed = chosen.is_some_and(|e| matches!(&e.action, Action::MoveTo(to) if *to != e.folder_before));
                if !filed {
                    unfiled.push((mail.id, mail.subject));
                }
            }
        }
        Ok(unfiled)
    }

    /// How many moves and forwards [`Self::run_jobs`] would do now.
    pub fn runnable_jobs(&self) -> (usize, usize) {
        let jobs = self.jobs();
        let moves = jobs.iter().filter(|j| matches!(j.task, Task::Move { .. })).count();
        let forwards = jobs.iter().filter(|j| j.address().is_some()).count();
        (moves, forwards)
    }

    /// Does the waiting jobs: sends the forwards (or writes their drafts) and moves the mails. This is final:
    /// once something is done, nothing before it can be undone. A job that fails is reported and
    /// stays waiting.
    pub fn run_jobs(&mut self) -> Result<Run, SessionError> {
        let mut plan = self.begin_run()?;
        for planned in std::mem::take(&mut plan.sends) {
            let result = self
                .backend
                .forward(&planned.mail_id, &planned.to, &planned.forward_subject, &planned.text)
                .map_err(|e| e.to_string());
            self.finish_send(&planned, result, &mut plan.run);
        }
        for planned in std::mem::take(&mut plan.moves) {
            let result = self
                .backend
                .move_mail(&planned.mail_id, &planned.to)
                .map_err(|e| e.to_string());
            self.finish_move(&planned, result, &mut plan.run);
        }
        self.end_run(&plan.run);
        Ok(plan.run)
    }

    /// The first part of a run: writes the drafts of the forwards, which is quick and local, and
    /// lists the moves, which are not made yet. They can be made elsewhere, for instance in the
    /// background, one by one with [`Self::finish_move`].
    pub fn begin_run(&mut self) -> Result<RunPlan, SessionError> {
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
        // Forwards first, while every mail is still where it was.
        let mut sends = Vec::new();
        for job in &jobs {
            let Some(to) = job.address() else {
                continue;
            };
            let Some(mail) = mails.get(&job.mail_id) else {
                run.problems.push(format!("{}: nicht in dieser Quelle", job.subject));
                continue;
            };
            if self.backend.sends() {
                let (forward_subject, text) = self.words_for(mail, &to);
                sends.push(PlannedSend {
                    mail_id: mail.id.clone(),
                    subject: mail.subject.clone(),
                    to,
                    forward_subject,
                    text,
                });
                continue;
            }
            let entry = self.perform(mail, Action::Forward { to })?;
            if entry.applied {
                run.drafts += 1;
            } else {
                run.problems.push(format!("{}: {}", job.subject, entry.note));
            }
        }
        let mut moves = Vec::new();
        for job in &jobs {
            let Task::Move { to, .. } = &job.task else {
                continue;
            };
            let Some(mail) = mails.get(&job.mail_id) else {
                run.problems.push(format!("{}: nicht in dieser Quelle", job.subject));
                continue;
            };
            if self.planned_move(&job.mail_id).is_none() {
                continue;
            }
            moves.push(PlannedMove {
                mail_id: job.mail_id.clone(),
                subject: job.subject.clone(),
                from: mail.folder.clone(),
                to: to.clone(),
            });
        }
        Ok(RunPlan { run, sends, moves })
    }

    /// Notes how one forward of [`Self::begin_run`] went: a sent one is written to the log at once,
    /// so that it is never sent again; a failed one is reported and its job stays waiting.
    pub fn finish_send(&mut self, planned: &PlannedSend, result: Result<(), String>, run: &mut Run) {
        let mail = Some((planned.mail_id.as_str(), planned.subject.as_str()));
        if let Err(err) = result {
            let problem = format!("{}: an {} nicht gesendet: {err}", planned.subject, planned.to);
            self.report(Level::Error, problem.clone(), mail);
            run.problems.push(problem);
            return;
        }
        self.record(LogEntry {
            unix_time: now(),
            backend: self.backend.label(),
            mail_id: planned.mail_id.clone(),
            from: String::new(),
            subject: planned.subject.clone(),
            folder_before: String::new(),
            action: Action::Forward { to: planned.to.clone() },
            net_cents: None,
            applied: true,
            note: format!("an {} gesendet", planned.to),
            level: Level::Info,
        });
        run.sent += 1;
    }

    /// Notes how one move of [`Self::begin_run`] went: a good one is written to the log, a bad one
    /// is reported and its job stays waiting.
    pub fn finish_move(&mut self, planned: &PlannedMove, result: Result<(), String>, run: &mut Run) {
        if let Err(err) = result {
            let problem = format!("{}: {err}", planned.subject);
            self.report(
                Level::Error,
                problem.clone(),
                Some((&planned.mail_id, &planned.subject)),
            );
            run.problems.push(problem);
            return;
        }
        let Some((last, _)) = self.planned_move(&planned.mail_id) else {
            return;
        };
        let entry = LogEntry {
            unix_time: now(),
            folder_before: planned.from.clone(),
            applied: true,
            note: format!("nach {} verschoben", planned.to),
            level: Level::Info,
            ..last.clone()
        };
        self.record(entry);
        run.moved += 1;
    }

    /// The end of a run: what was done cannot be taken back.
    pub fn end_run(&mut self, run: &Run) {
        if run.moved + run.drafts + run.sent > 0 {
            self.forget_steps();
        }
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
}
