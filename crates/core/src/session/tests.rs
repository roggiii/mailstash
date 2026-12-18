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
    if production {
        Session::new(Box::new(Prod(mock)))
    } else {
        Session::new(Box::new(mock))
    }
}

#[test]
fn choosing_a_folder_only_plans_and_running_the_jobs_is_final() {
    let m = invoice_mail("1", "Rechnungsnummer: A1\nZahlbar bis 1.1.");
    let mut s = session(false, vec![m.clone()]);
    let e = s.act(&m, Action::MoveTo("Rechnungen bezahlt".into())).unwrap();
    assert!(!e.applied);
    assert_eq!(s.list("Inbox").unwrap().len(), 1, "nothing moved yet");
    assert_eq!(s.runnable_jobs(), (1, 0));
    let run = s.run_jobs().unwrap();
    assert_eq!((run.moved, run.problems.len()), (1, 0), "{run:?}");
    assert_eq!(s.list("Rechnungen bezahlt").unwrap().len(), 1);
    assert!(s.jobs().is_empty() && s.planned_folder("1").is_none());
    // Neither the run nor the choice before it can be taken back.
    assert!(s.undo_label().is_none());
    assert!(matches!(s.undo(), Err(SessionError::NothingToUndo)));
    assert!(matches!(s.redo(), Err(SessionError::NothingToRedo)));
    assert_eq!(s.list("Rechnungen bezahlt").unwrap().len(), 1);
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
    assert!(s.toggle_tag(&m, "Buchhaltung").unwrap().contains("Aktion: "));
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
    s.event("Aktionen gespeichert", None);
    let mut again = session(false, vec![m.clone()]).with_log_file(&file);
    assert_eq!(again.log, s.log);
    again.toggle_tag(&m, "nicht gezahlt").unwrap();
    let notes: Vec<&str> = again.log.iter().map(|e| e.note.as_str()).collect();
    assert!(notes.contains(&"Aktionen gespeichert"), "{notes:?}");
    assert!(notes.contains(&"Aktion: nicht gezahlt"), "{notes:?}");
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
    assert_eq!((s.inventory.listed().count(), drafts(), s.jobs().len()), (0, 0, 2));

    // A new change ends what could be done again.
    s.undo().unwrap();
    s.toggle_tag(&m, "Buchhaltung").unwrap();
    assert!(s.redo_label().is_none());

    // A draft written directly goes and comes back with its step.
    let to = "buha@firma.example".to_string();
    s.act(&m, Action::Forward { to }).unwrap();
    assert_eq!(drafts(), 1);
    s.undo().unwrap();
    assert_eq!(drafts(), 0);
    s.redo().unwrap();
    assert_eq!(drafts(), 1);

    // Running the jobs draws the line: nothing before it can be taken back.
    s.run_jobs().unwrap();
    assert!(s.undo_label().is_none() && s.redo_label().is_none());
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

#[test]
fn the_text_log_holds_earlier_and_new_entries_one_per_line() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("log.txt");
    let mut s = session(false, Vec::new());
    s.event("vorher", None);
    let mut s = s.with_text_log(&text, |e| e.note.clone());
    s.event("zwei\nZeilen", None);
    assert_eq!(std::fs::read_to_string(&text).unwrap(), "vorher\nzwei Zeilen\n");
}

#[test]
fn a_position_added_by_hand_is_listed_logged_saved_and_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("inventar.json");
    let m = invoice_mail(
        "1",
        "Rechnung Nr. 5\n1 Kabel    10,00    10,00 EUR\nNettobetrag: 10,00 EUR",
    );
    let mut s = session(false, vec![m.clone()]).with_inventory_file(&file);
    s.act(&m, Action::AddToInventory).unwrap();
    let add = |description: &str, quantity, cents| Action::AddItem {
        article: String::new(),
        description: description.into(),
        quantity,
        net_unit_cents: cents,
    };
    let e = s.act(&m, add("Versand", 2, 500)).unwrap();
    assert!(e.applied && e.note.contains("Versand"), "{}", e.note);
    assert_eq!(s.inventory.items.len(), 2);
    assert_eq!(s.inventory.total_net_cents(), 1_000 + 1_000);
    assert!(s.inventory.to_csv().contains("Versand"));
    // It is kept in the file.
    let again = session(false, vec![m.clone()]).with_inventory_file(&file);
    assert_eq!(again.inventory.items.len(), 2);
    // Nonsense adds nothing.
    for bad in [add("  ", 1, 100), add("X", 0, 100), add("X", 1, -1)] {
        assert!(!s.act(&m, bad).unwrap().applied);
    }
    assert_eq!(s.inventory.items.len(), 2);
    // Undo takes the position away again.
    s.undo().unwrap();
    assert_eq!(s.inventory.items.len(), 1);
}

#[test]
fn a_position_cannot_be_added_to_a_mail_that_is_not_on_the_list() {
    let m = invoice_mail(
        "1",
        "Rechnung Nr. 5\n1 Kabel    10,00    10,00 EUR\nNettobetrag: 10,00 EUR",
    );
    let mut s = session(false, vec![m.clone()]);
    let add = Action::AddItem {
        article: String::new(),
        description: "Versand".into(),
        quantity: 1,
        net_unit_cents: 500,
    };
    let e = s.act(&m, add).unwrap();
    assert!(!e.applied && e.note.contains("noch nicht im Inventar"), "{}", e.note);
    assert!(s.inventory.items.is_empty());
}

#[test]
fn a_position_of_the_persons_own_is_removed_for_good_but_one_from_the_invoice_only_struck() {
    let m = invoice_mail(
        "1",
        "Rechnung Nr. 5\n1 Kabel    10,00    10,00 EUR\nNettobetrag: 10,00 EUR",
    );
    let mut s = session(false, vec![m.clone()]);
    s.act(&m, Action::AddToInventory).unwrap();
    let add = Action::AddItem {
        article: String::new(),
        description: "Versand".into(),
        quantity: 1,
        net_unit_cents: 500,
    };
    s.act(&m, add).unwrap();
    assert_eq!(s.inventory.items.len(), 2);
    let remove = |index| Action::RemoveItem {
        index,
        description: String::new(),
    };
    // The invoice's position stays.
    let refused = s.act(&m, remove(0)).unwrap();
    assert!(!refused.applied);
    assert_eq!(s.inventory.items.len(), 2);
    // The one added by hand goes, and comes back with undo.
    let e = s.act(&m, remove(1)).unwrap();
    assert!(e.applied && e.note.contains("Versand"), "{}", e.note);
    assert_eq!(s.inventory.items.len(), 1);
    s.undo().unwrap();
    assert_eq!(s.inventory.items.len(), 2);
    assert!(s.inventory.items[1].manual);
}

#[test]
fn discarding_the_jobs_takes_back_the_moves_and_the_forwards_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let a = invoice_mail("1", "x");
    let b = invoice_mail("2", "y");
    let mut s = session(false, vec![a.clone(), b.clone()])
        .with_tags_file(dir.path().join("tags.json"))
        .with_actions_file(dir.path().join("aktionen.json"));
    s.act(&a, Action::MoveTo("Archiv".into())).unwrap();
    // An action that forwards, without an address: a job that cannot be run, but is waiting.
    s.toggle_tag(&b, "Buchhaltung").unwrap();
    s.toggle_tag(&b, "Inventarisieren").unwrap();
    assert_eq!(s.jobs().len(), 2);
    assert_eq!(s.runnable_jobs(), (1, 0), "the forward has no address");
    assert_eq!(s.discard_jobs(), 2);
    assert!(s.jobs().is_empty());
    assert_eq!(s.planned_folder("1"), None);
    // Only what was a job goes; the other tag stays.
    assert_eq!(s.tags.get("2"), Some(&vec!["Inventarisieren".to_string()]));
    // Nothing is left to ask about, and it stays that way after a reload.
    assert_eq!(s.discard_jobs(), 0);
    let again = session(false, vec![a, b]).with_tags_file(dir.path().join("tags.json"));
    assert!(again.jobs().is_empty());
}
