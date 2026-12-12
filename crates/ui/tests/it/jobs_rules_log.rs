use super::*;

#[test]
fn a_move_is_only_planned_until_the_jobs_are_run() {
    let mut h = harness();
    plan_move(&mut h);
    assert_eq!(h.state().mails.len(), 4);
    assert_eq!(h.state().session.log.len(), 1);
    assert!(!h.state().session.log[0].applied);
    h.get_by_label("Jobs ausführen").click();
    h.run();
    assert_eq!(h.state().mails.len(), 3);
    assert!(h.state().session.jobs().is_empty());
    // A run is final.
    assert!(h.state().session.undo_label().is_none());
    h.key_press(egui::Key::U);
    h.run();
    assert_eq!(h.state().mails.len(), 3);
}

#[test]
fn running_jobs_warns_about_tagged_mails_without_a_folder() {
    let mut h = harness();
    plan_move(&mut h);
    h.state_mut().toggle_tag(1, "Inventarisieren");
    h.run();
    h.get_by_label("Jobs ausführen").click();
    // Single frames: running until all is still would let the mark pass.
    h.step();
    h.step();
    h.get_by_label_contains("1 Mail(s) mit Tags haben keinen Zielordner");
    // The mail in question blinks as soon as the warning is up.
    assert_eq!(h.state().flash.as_ref().map(|(ids, _)| ids.len()), Some(1));
    h.get_by_label("Abbrechen").click();
    h.run();
    assert_eq!(h.state().mails.len(), 4);
    // The mark goes with the warning.
    assert!(h.state().flash.is_none());
    h.get_by_label("Jobs ausführen").click();
    h.run();
    h.get_by_label("Trotzdem ausführen").click();
    h.run();
    assert_eq!(h.state().mails.len(), 3);
}

#[test]
fn a_mail_named_by_the_warning_opens_with_a_click() {
    let mut h = harness();
    plan_move(&mut h);
    h.state_mut().toggle_tag(1, "Inventarisieren");
    h.run();
    let subject = h.state().mails[1].subject.clone();
    h.state_mut().selected = 0;
    h.state_mut().tab = Tab::Jobs;
    h.run();
    h.get_by_label("Jobs ausführen").click();
    h.run();
    h.get_by_label(&format!("Öffnen: {subject}")).hover();
    h.run();
    assert!(h.state().hovered_unfiled.is_some());
    h.get_by_label(&format!("Öffnen: {subject}")).click();
    h.run();
    let app = h.state();
    assert!(app.tab == Tab::Mailbox);
    assert_eq!(app.mails[app.selected].subject, subject);
    assert!(h.query_by_label("Trotzdem ausführen").is_none());
    // The opened mail blinks on its own for a moment.
    assert_eq!(app.flash.as_ref().map(|(ids, _)| ids.len()), Some(1));
    for _ in 0..20 {
        h.step();
    }
    assert!(h.state().flash.is_none());
    // Opening is not running.
    assert!(!h.state().session.jobs().is_empty());
}

#[test]
fn hovering_a_mail_in_the_warning_scrolls_to_it() {
    let mut h = harness();
    h.set_size(egui::vec2(1100.0, 460.0));
    plan_move(&mut h);
    h.state_mut().toggle_tag(3, "Inventarisieren");
    h.state_mut().selected = 0;
    h.run();
    let subject = h.state().mails[3].subject.clone();
    assert!(!h.state().rows_in_view.contains(&3), "{:?}", h.state().rows_in_view);
    h.get_by_label("Jobs ausführen").click();
    h.run();
    h.get_by_label(&format!("Öffnen: {subject}")).hover();
    // Single frames: scrolling there takes a few.
    h.run_steps(12);
    assert!(h.state().flash.is_none());
    assert!(h.state().rows_in_view.contains(&3), "{:?}", h.state().rows_in_view);
    // Only looking: the selection stays.
    assert_eq!(h.state().selected, 0);
}

#[test]
fn the_log_shows_each_step_in_columns() {
    let mut h = harness();
    h.run();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.state_mut().tab = Tab::Log;
    h.run();
    for title in ["Zeit", "Level", "Ereignis", "Details"] {
        h.get_by_label(title);
    }
    // The kind has its own column; mail and particulars stand together.
    assert!(h.query_all_by_label("Aktion: Inventarisieren").count() >= 1);
    assert!(h.query_all_by_label_contains("E-Mail \u{201e}").count() >= 1);
    assert!(h.query_all_by_label("INFO").count() >= 1);
    // What the action did has its own row, so it can be told apart.
    assert!(h.query_all_by_label("Ins Inventar").count() >= 1);
    // A forward without an address is a warning.
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.run();
    assert!(h.query_all_by_label("WARNUNG").count() >= 1);
    assert!(h.query_all_by_label("Kein Entwurf").count() >= 1);
    assert!(h.query_all_by_label_contains("Position(en) übernommen").count() >= 1);
}

#[test]
fn the_job_list_shows_moves_and_forwards_and_entries_can_be_removed() {
    let mut app = pdf_mail_app();
    app.use_folders(&["Flyer"]);
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("Verschieben nach Flyer").click();
    h.run();
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.run();
    h.get_by_label("Jobliste (2)").click();
    h.run();
    h.get_by_label_contains("Verschieben nach Flyer  –  1 Mail");
    h.get_by_label_contains("keine Adresse hinterlegt  –  1 Mail");
    let remove: Vec<_> = h.get_all_by_label_contains("Entfernen: ").collect();
    assert_eq!(remove.len(), 2);
    remove[1].click();
    h.run();
    h.get_by_label_contains("Entfernen: ").click();
    h.run();
    h.get_by_label_contains("Nichts vorgemerkt");
}

#[test]
fn with_the_test_address_a_forward_job_can_be_run_and_leaves_the_list() {
    let mut app = pdf_mail_app();
    app.use_test_address();
    let mut h = harness_for(app);
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.run();
    assert_eq!(h.state().session.runnable_jobs(), (0, 1));
}
