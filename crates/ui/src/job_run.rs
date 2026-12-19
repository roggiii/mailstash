//! "Jobs ausführen" on a server mailbox, in the background: the window stays usable and the
//! status line shows how far it is.
//!
//! First every mail of a job is looked up on the server (somebody may have moved it in another
//! program, see `moved`), then the forwards are sent and the moves made, one by one.

use std::sync::{Arc, PoisonError, mpsc};

use mailstash_connect::Progress;
use mailstash_core::session::{PlannedMove, PlannedSend, Run};

use crate::*;

/// What the server said about the mail of a job.
pub(crate) struct Located {
    pub(crate) mail_id: String,
    /// The folder it is in now; `None` when it is gone.
    pub(crate) found: Option<String>,
    /// The mail itself, when it was not among those shown.
    pub(crate) mime: Option<Vec<u8>>,
}

enum Message {
    Located(Result<Vec<Located>, String>),
    Sent(usize, Result<(), String>),
    Moved(usize, Result<(), String>),
}

enum Phase {
    /// Asking the server where the mails are.
    Checking,
    /// Sending and moving them; `done` have been told.
    Moving {
        sends: Vec<PlannedSend>,
        moves: Vec<PlannedMove>,
        run: Run,
        done: usize,
    },
}

pub(crate) struct JobRun {
    phase: Phase,
    /// How far the phase is: `done` of `total` mails.
    pub(crate) progress: Arc<Progress>,
    receiver: mpsc::Receiver<Message>,
    /// The mail that was selected when it started: it stays selected.
    selected: Option<String>,
}

impl JobRun {
    /// What the status line says.
    pub(crate) fn text(&self) -> &'static str {
        match self.phase {
            Phase::Checking => "Prüfe Mails",
            Phase::Moving { ref sends, .. } if sends.is_empty() => "Verschiebe Mails",
            Phase::Moving { .. } => "Sende und verschiebe Mails",
        }
    }
}

impl MailstashApp {
    /// Whether the jobs are being run in the background right now.
    pub(crate) fn jobs_running(&self) -> bool {
        self.job_run.is_some()
    }

    /// Starts to run the jobs of a server mailbox: first the look-up of the mails.
    pub(crate) fn start_job_run(&mut self) {
        if self.job_run.is_some() {
            return;
        }
        let Some((connection, known)) = self.live_parts() else {
            return;
        };
        let mut ids: Vec<String> = Vec::new();
        for job in self.session.jobs() {
            if !ids.contains(&job.mail_id) {
                ids.push(job.mail_id);
            }
        }
        let progress = Arc::new(Progress::default());
        progress.set_total(ids.len());
        let (sender, receiver) = mpsc::channel();
        let step = progress.clone();
        std::thread::spawn(move || {
            let look_up = || -> Result<Vec<Located>, String> {
                let mut located = Vec::new();
                for id in ids {
                    let mut connection = connection.lock().unwrap_or_else(PoisonError::into_inner);
                    let found = connection.locate(&id)?;
                    let mime = match &found {
                        Some(_) if !known.contains(&id) => Some(connection.mail(&id)?),
                        _ => None,
                    };
                    located.push(Located {
                        mail_id: id,
                        found,
                        mime,
                    });
                    step.step();
                }
                Ok(located)
            };
            let _ = sender.send(Message::Located(look_up()));
        });
        let selected = self.mails.get(self.selected).map(|m| m.id.clone());
        self.job_run = Some(JobRun {
            phase: Phase::Checking,
            progress,
            receiver,
            selected,
        });
        self.message = "Prüfe Mails …".into();
    }

    /// Takes over what the background run has done so far.
    pub(crate) fn poll_job_run(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.job_run.take() else {
            return;
        };
        loop {
            match run.receiver.try_recv() {
                Ok(message) => {
                    if !self.take_over(&mut run, message) {
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.fail(Level::Error, "Jobs nicht fertig ausgeführt: die Verbindung brach ab");
                    return;
                }
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
        self.job_run = Some(run);
    }

    /// One message of the background thread; `false` when the run is over.
    fn take_over(&mut self, run: &mut JobRun, message: Message) -> bool {
        match message {
            Message::Located(Err(why)) => {
                self.fail(Level::Error, format!("Jobs nicht ausgeführt: {why}"));
                false
            }
            Message::Located(Ok(located)) => self.located(run, located),
            Message::Sent(index, result) => {
                let Phase::Moving {
                    sends, run: done_run, ..
                } = &mut run.phase
                else {
                    return true;
                };
                let planned = sends[index].clone();
                self.session.finish_send(&planned, result, done_run);
                self.one_done(run)
            }
            Message::Moved(index, result) => {
                let Phase::Moving {
                    moves, run: done_run, ..
                } = &mut run.phase
                else {
                    return true;
                };
                let planned = moves[index].clone();
                if result.is_ok() {
                    self.mark_moved(&planned.mail_id, &planned.to);
                }
                self.session.finish_move(&planned, result, done_run);
                self.one_done(run)
            }
        }
    }

    /// Counts one forward or move; `false` when that was the last.
    fn one_done(&mut self, run: &mut JobRun) -> bool {
        let Phase::Moving {
            sends,
            moves,
            run: done_run,
            done,
        } = &mut run.phase
        else {
            return true;
        };
        *done += 1;
        if *done < sends.len() + moves.len() {
            return true;
        }
        let finished = std::mem::take(done_run);
        self.report_run(finished, run.selected.take());
        false
    }

    /// The mails are looked up: those that are elsewhere are asked about; otherwise it goes on
    /// with the forwards and the moves.
    fn located(&mut self, run: &mut JobRun, located: Vec<Located>) -> bool {
        match self.check_located(located) {
            Ok(true) => {}
            // Mails elsewhere: the question is on the screen, and goes on from there.
            Ok(false) => return false,
            Err(why) => {
                self.fail(Level::Error, format!("Jobs nicht ausgeführt: {why}"));
                return false;
            }
        }
        let plan = match self.session.begin_run() {
            Ok(plan) => plan,
            Err(err) => {
                self.fail(Level::Error, err.to_string());
                return false;
            }
        };
        if plan.moves.is_empty() && plan.sends.is_empty() {
            self.report_run(plan.run, run.selected.take());
            return false;
        }
        let Some((connection, _)) = self.live_parts() else {
            return false;
        };
        let progress = Arc::new(Progress::default());
        progress.set_total(plan.sends.len() + plan.moves.len());
        let (sender, receiver) = mpsc::channel();
        let (sends, list, step) = (plan.sends.clone(), plan.moves.clone(), progress.clone());
        std::thread::spawn(move || {
            for (index, planned) in sends.iter().enumerate() {
                let result = connection.lock().unwrap_or_else(PoisonError::into_inner).forward(
                    &planned.mail_id,
                    &planned.to,
                    &planned.forward_subject,
                    &planned.text,
                );
                step.step();
                if sender.send(Message::Sent(index, result)).is_err() {
                    return;
                }
            }
            for (index, planned) in list.iter().enumerate() {
                let result = connection
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .move_mail(&planned.mail_id, &planned.to);
                step.step();
                if sender.send(Message::Moved(index, result)).is_err() {
                    return;
                }
            }
        });
        run.progress = progress;
        run.receiver = receiver;
        run.phase = Phase::Moving {
            sends: plan.sends,
            moves: plan.moves,
            run: plan.run,
            done: 0,
        };
        self.message = format!("{} …", run.text());
        true
    }

    /// The end of a run: what was done is noted, the list shown anew.
    pub(crate) fn report_run(&mut self, run: Run, selected: Option<String>) {
        self.session.end_run(&run);
        let forwards = if self.session.backend().sends() {
            format!("{} gesendet", run.sent)
        } else {
            format!("{} Entwurf/Entwürfe in \"{OUTBOX}\" (nicht gesendet)", run.drafts)
        };
        let mut note = format!("Jobs ausgeführt: {} verschoben, {forwards}", run.moved);
        if run.moved > 0 && !self.session.backend().keeps_moves() {
            note.push_str(" – die PST-Datei bleibt unverändert");
        }
        self.session.event(note.clone(), None);
        // The list as it stands with this run is kept as a version of its own.
        if self.save_inventory_pdf().is_some() {
            note.push_str(" · Inventar als PDF gespeichert");
        }
        if run.problems.is_empty() {
            self.message = note;
        } else {
            let problems = run.problems.join("; ");
            self.fail(Level::Error, format!("{note} – nicht erledigt: {problems}"));
        }
        self.save_mail_cache();
        self.analysis_cache = None;
        self.reload();
        if let Some(index) = self.mails.iter().position(|m| Some(&m.id) == selected.as_ref()) {
            self.selected = index;
        }
    }

    /// For tests: waits until the background run is over.
    #[cfg(test)]
    pub(crate) fn wait_for_jobs(&mut self) {
        let ctx = egui::Context::default();
        for _ in 0..1000 {
            self.poll_job_run(&ctx);
            if self.job_run.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the jobs did not finish");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use mailstash_core::session::Task;

    use super::*;
    use crate::fake_server::FakeServer;
    use crate::live::fetch;

    #[test]
    fn the_jobs_run_in_the_background_and_what_fails_stays_waiting() {
        let mut app = MailstashApp::default();
        let server = Box::new(FakeServer::new());
        let fetched = fetch(Arc::new(Mutex::new(server)), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        // Eight mails go to the archive; every tenth mail of the test server cannot be moved.
        let chosen: Vec<_> = app.mails.iter().take(8).cloned().collect();
        for mail in &chosen {
            app.session.act(mail, Action::MoveTo("Archiv".into())).unwrap();
        }
        let failing = chosen.iter().filter(|m| m.id.ends_with('7')).count();
        assert!(failing > 0, "the test needs a mail that fails");
        app.session.confirm_production();
        let started = std::time::Instant::now();
        app.run_jobs();
        // The call returns at once: eight moves take about 0.8 s on this server.
        assert!(
            started.elapsed() < std::time::Duration::from_millis(300),
            "{:?}",
            started.elapsed()
        );
        assert!(app.jobs_running());
        app.wait_for_jobs();
        assert!(!app.jobs_running());
        let left = app.session.jobs();
        assert_eq!(left.len(), failing, "only what failed is still waiting");
        assert!(left.iter().all(|j| matches!(j.task, Task::Move { .. })));
        assert!(app.message.contains("nicht erledigt"), "{}", app.message);
        let archived = app.session.list("Archiv").unwrap().len();
        assert_eq!(archived, chosen.len() - failing);
    }

    #[test]
    fn a_forward_is_sent_once_and_taking_the_action_off_does_not_send_it_again() {
        let mut app = MailstashApp::default();
        let server = Box::new(FakeServer::new());
        let fetched = fetch(Arc::new(Mutex::new(server)), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        let mut actions = app.session.actions.clone();
        actions[0].effect = Effect::Forward {
            to: "buha@example.invalid".into(),
        };
        app.session.set_actions(actions, &[]).unwrap();
        let mail = app.mails[0].clone();
        let name = app.session.actions[0].name.clone();
        app.session.toggle_tag(&mail, &name).unwrap();
        app.session.confirm_production();
        app.run_jobs();
        app.wait_for_jobs();
        assert!(app.message.contains("1 gesendet"), "{}", app.message);
        assert!(app.session.jobs().is_empty());
        app.session.toggle_tag(&mail, &name).unwrap();
        app.session.toggle_tag(&mail, &name).unwrap();
        assert!(app.session.jobs().is_empty(), "not a second time");
    }

    #[test]
    fn nothing_else_touches_the_mailbox_while_the_jobs_run() {
        let mut app = MailstashApp::default();
        let server = Box::new(FakeServer::new());
        let fetched = fetch(Arc::new(Mutex::new(server)), "Inbox", HashMap::new());
        app.open_live(fetched.connection, fetched.content.unwrap());
        let mail = app.mails[0].clone();
        app.session.act(&mail, Action::MoveTo("Archiv".into())).unwrap();
        app.session.confirm_production();
        app.run_jobs();
        assert!(app.jobs_running());
        let ctx = egui::Context::default();
        app.work_in("Archiv".into(), &ctx);
        assert_eq!(app.folder, "Inbox", "no change of folder in the meantime");
        app.wait_for_jobs();
    }
}
