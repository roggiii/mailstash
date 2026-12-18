use super::*;

#[test]
fn a_clicked_action_is_kept_shown_and_logged() {
    let mut h = harness();
    h.run();
    let id = h.state().mails[0].id.clone();
    let tags = |h: &Harness<'_, MailstashApp>| h.state().session.tags.get(&id).cloned().unwrap_or_default();

    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.state_mut().toggle_tag(0, "nicht gezahlt");
    h.run();
    // Kept in the order of the actions, not of the clicks.
    assert_eq!(tags(&h), ["nicht gezahlt", "Inventarisieren"]);
    assert!(h.get_all_by_label_contains("nicht gezahlt, Inventarisieren").count() >= 1);
    // Without an address the forward says what is missing.
    assert!(h.state().message.contains("Keine Adresse"), "{}", h.state().message);

    // A second click takes it off again, and the last one off leaves nothing behind.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.state_mut().toggle_tag(0, "nicht gezahlt");
    assert!(h.state().session.tags.is_empty());

    // Every click is in the decision log, with what it set off: on and off the list, and the
    // forward that could not be prepared.
    assert_eq!(h.state().session.log.len(), 7);
}

#[test]
fn an_action_is_added_changed_and_deleted_through_the_window() {
    let mut h = harness();
    h.run();
    h.state_mut().toggle_tag(0, "Buchhaltung");
    let id = h.state().mails[0].id.clone();
    h.state_mut().tab = Tab::Actions;
    h.run();
    // The cards have no fields of their own.
    assert!(h.query_by_label("Beschreibung").is_none());
    h.get_by_label("Neue Aktion").click();
    h.run();
    h.run();
    // A nameless action is refused, and the window stays open.
    h.get_by_label("Hinzufügen").click();
    h.run();
    assert_eq!(h.state().session.actions.len(), 3);
    h.get_by_label_contains("braucht einen Namen");
    h.get_by_label("Abbrechen").click();
    h.run();
    assert!(h.query_by_label("Hinzufügen").is_none(), "the window is closed");

    h.get_all_by_label("Bearbeiten").next().expect("Buchhaltung").click();
    h.run();
    h.run();
    h.get_by_label("Speichern").click();
    h.run();
    assert!(h.query_by_label("Speichern").is_none());
    assert_eq!(h.state().session.actions.len(), 3);

    h.get_all_by_label("Löschen").next().expect("Buchhaltung").click();
    h.run();
    h.run();
    assert_eq!(h.state().session.actions.len(), 3, "asked first");
    // The buttons stand at the bottom of the popup, not right under the question.
    let question = h.get_by_label_contains("löschen? Die Marke").rect();
    let button = h.get_by_label("Ja, löschen").rect();
    assert!(
        button.top() - question.bottom() > 60.0,
        "{} px between",
        button.top() - question.bottom()
    );
    h.get_by_label("Ja, löschen").click();
    h.run();
    assert_eq!(h.state().session.actions.len(), 2);
    assert!(h.state().session.actions.iter().all(|a| a.name != "Buchhaltung"));
    assert!(h.state().session.tags.contains_key(&id));
}

#[test]
fn hovering_a_row_shows_all_tags_and_a_click_on_a_chip_sets_it() {
    let mut h = harness();
    h.run();
    let row = h.get_all_by_label_contains("keine Tags").next().expect("a row").rect();
    let id = h.state().mails[0].id.clone();
    // The pointer over the row: still no tag set, the row only offers them.
    let over_row = row.min + egui::vec2(60.0, 20.0);
    h.event(egui::Event::PointerMoved(over_row));
    h.run();
    assert!(h.state().session.tags.is_empty());
    // The first chip ("Buchhaltung") sits at the left of the line below the preview.
    let chip = row.min + egui::vec2(40.0, 76.0);
    h.event(egui::Event::PointerMoved(chip));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: chip,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    assert_eq!(h.state().session.tags.get(&id), Some(&vec!["Buchhaltung".to_string()]));
}

#[test]
fn the_fixed_list_width_holds_the_starting_actions_in_one_line() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    // The three starting chips (text plus 14 px padding each) with two gaps of 6 px; the
    // row keeps 12 px on the left and 8 px on the right, and a solid scroll bar takes 10 px more.
    let mails: Vec<Mail> = (0..80)
        .map(|n| Mail {
            id: format!("m{n}"),
            folder: "Inbox".into(),
            from: "Shop <a@b.example>".into(),
            subject: format!("Betreff Nummer {n:03}"),
            body: "Text".into(),
            ..Mail::default()
        })
        .collect();
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], mails)));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.run();
    let painter = h.ctx.debug_painter();
    let chips_width: f32 = ["Buchhaltung", "nicht gezahlt", "Inventarisieren"]
        .iter()
        .map(|t| {
            painter
                .layout_no_wrap((*t).to_string(), egui::FontId::proportional(11.5), egui::Color32::WHITE)
                .size()
                .x
                + 14.0
        })
        .sum();
    let needed = 12.0 + chips_width + 2.0 * 6.0 + 8.0;
    let row = h
        .query_all_by_label_contains("Betreff Nummer")
        .next()
        .expect("a row is drawn")
        .rect()
        .width();
    assert!(
        row >= needed,
        "all tags fit side by side: row {row} px, needed {needed} px"
    );
}

#[test]
fn ribbon_buttons_and_keys_undo_and_redo_a_set_action() {
    let mut h = harness();
    let id = h.state().mails[0].id.clone();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    let rows = h.state().session.inventory.items.len();
    assert!(rows > 0);

    h.get_by_label("Rückgängig").click();
    h.run();
    assert!(h.state().session.tags.is_empty() && h.state().session.inventory.items.is_empty());
    h.get_by_label("Wiederherstellen").click();
    h.run();
    assert_eq!(h.state().session.inventory.items.len(), rows);
    assert!(h.state().session.tags.contains_key(&id));

    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert!(h.state().session.tags.is_empty());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert!(h.state().session.tags.contains_key(&id));
}

#[test]
fn each_action_has_a_description_that_is_shown_and_saved() {
    let mut h = harness();
    h.state_mut().tab = Tab::Actions;
    h.run();
    // The cards do not touch: there is clear room between one and the next.
    let tops: Vec<f32> = h.get_all_by_label("Bearbeiten").map(|n| n.rect().top()).collect();
    assert_eq!(tops.len(), 3);
    assert!(tops.windows(2).all(|w| w[1] - w[0] > 80.0), "{tops:?}");
    h.get_by_label("Rechnung an die Buchhaltung weiterleiten");

    // In the list the description shows when the pointer is on the action.
    h.state_mut().tab = Tab::Mailbox;
    h.run();
    let row = h.get_all_by_label_contains("keine Tags").next().expect("a row").rect();
    for pos in [row.min + egui::vec2(60.0, 20.0), row.min + egui::vec2(40.0, 76.0)] {
        h.event(egui::Event::PointerMoved(pos));
        h.run();
    }
    h.run();
    h.get_by_label("Rechnung an die Buchhaltung weiterleiten");
}

#[test]
fn changing_what_an_action_does_keeps_the_size_of_its_window() {
    let mut h = harness();
    h.state_mut().tab = Tab::Actions;
    h.run();
    h.get_all_by_label("Bearbeiten").next().expect("Buchhaltung").click();
    h.run();
    h.run();
    let before = h.get_by_label("Speichern").rect();
    h.get_by_value("weiterleiten").click();
    h.run();
    h.get_by_label("nur markieren").click();
    h.run();
    h.run();
    h.get_by_value("nur markieren");
    assert_eq!(h.get_by_label("Speichern").rect(), before);
}
