use super::*;

#[test]
fn the_demo_mailbox_is_not_productive_and_a_debug_build_says_so() {
    let h = harness();
    assert!(!h.state().session.backend().is_production());
    assert_eq!(h.state().mails.len(), 4);
    h.get_by_label_contains("DEBUG");
    assert!(h.query_by_label_contains(" Test ").is_none());
}

#[test]
fn no_mail_has_tags_until_the_person_sets_them() {
    let mut h = harness();
    h.run();
    assert!(h.state().session.tags.is_empty());
    // The demo mails are invoices, yet none shows a tag by itself.
    assert_eq!(
        h.get_all_by_label_contains("(keine Tags)").count(),
        h.state().mails.len()
    );
}

#[test]
fn the_mascot_is_drawn_without_getting_in_the_way() {
    use mailstash_ui::mascot;
    // Drawn on top of a button: the button still gets the click, since the creature has no interaction.
    let clicked = std::cell::Cell::new(false);
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(400.0, 300.0))
        .build_ui(|ui| {
            // Put the button where the creature stands.
            let spot = mascot::area(ui.ctx().content_rect());
            ui.put(spot, egui::Button::new("Unter dem Wesen"))
                .clicked()
                .then(|| clicked.set(true));
            mascot::show(ui.ctx());
        });
    h.run();
    h.get_by_label("Unter dem Wesen").click();
    h.run();
    assert!(clicked.get(), "clicks go through the creature");
}

#[test]
fn the_scroll_bar_of_the_mail_list_has_its_own_strip_and_rows_do_not_reach_under_it() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    let width_with = |count: usize| {
        let mails: Vec<Mail> = (0..count)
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
        h.query_all_by_label_contains("Betreff Nummer")
            .next()
            .expect("a row is drawn")
            .rect()
            .width()
    };
    let few = width_with(2);
    let many = width_with(80);
    assert!(
        many <= few - 6.0,
        "with a scroll bar the rows are narrower: {many} px against {few} px"
    );
}

#[test]
fn the_mail_list_does_not_grow_with_the_window() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    let row_width = |window: f32| {
        let mail = Mail {
            id: "m".into(),
            folder: "Inbox".into(),
            from: "Shop <a@b.example>".into(),
            subject: "Betreff Nummer".into(),
            body: "Text".into(),
            ..Mail::default()
        };
        let mut app = MailstashApp::default();
        app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], vec![mail])));
        app.reload();
        let mut h = Harness::builder()
            .with_size(egui::vec2(window, 1000.0))
            .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), app);
        h.run();
        h.run();
        h.query_all_by_label_contains("Betreff Nummer")
            .next()
            .expect("a row is drawn")
            .rect()
            .width()
    };
    let default = row_width(1400.0);
    let wide = row_width(2400.0);
    let narrow = row_width(900.0);
    assert!((default - 370.0).abs() < 1.0, "the list has its fixed width: {default}");
    assert!(
        (wide - default).abs() < 1.0,
        "it does not grow: {wide} against {default}"
    );
    assert!(
        (narrow - default).abs() < 1.0,
        "in the smallest window it keeps its width, so the tags stay in one line: {narrow} against {default}"
    );
}

#[test]
fn nothing_in_the_mailbox_sticks_out_of_a_half_screen_window() {
    use egui_kittest::kittest::NodeT as _;
    for width in [640.0, 768.0, 853.0] {
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 900.0))
            .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), pdf_mail_app());
        h.state_mut().toggle_tag(0, "Inventarisieren");
        h.run();
        h.run();
        let mut widest: (f64, String) = (0.0, String::new());
        for node in h.query_all_by_label_contains("") {
            let node = node.accesskit_node();
            if let Some(r) = node.bounding_box()
                && r.x1 > widest.0
                && node.parent().is_some()
            {
                widest = (r.x1, format!("{:?} {:?}", node.role(), node.label()));
            }
        }
        assert!(widest.0 <= f64::from(width) + 1.0, "at {width}: {widest:?}");
        assert!(
            h.query_all_by_label_contains("Position streichen").count() > 0,
            "at {width}"
        );
    }
}

#[test]
fn receiving_picks_up_mail_that_arrived_after_opening() {
    let dir = std::env::temp_dir().join(format!("mailstash-receive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mail = |n: u32| format!("Subject: Nummer {n}\r\nFrom: a@b.example\r\n\r\nText");
    std::fs::write(dir.join("1.eml"), mail(1)).unwrap();
    let mut app = MailstashApp::default();
    app.session = mailstash_core::session::Session::new(Box::new(mailstash_core::mail::EmlFolderBackend::new(&dir)));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    std::fs::write(dir.join("2.eml"), mail(2)).unwrap();
    h.get_by_label("Synchronisieren").click();
    // The bar moves for a moment, so the window does not settle at once.
    h.run_steps(5);
    assert_eq!(h.state().message, "Synchronisiert: 1 neue Mail in Inbox");
    assert!(h.query_all_by_label_contains("Nummer 2").count() > 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_click_in_the_folder_column_sends_the_mail_there_and_keeps_it_selected() {
    let mut app = MailstashApp::default();
    app.use_folders(&["Einkauf/Büro", "Flyer"]);
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("Verschieben nach Einkauf/Büro").click();
    h.run();
    let entry = h.state().session.log.last().unwrap();
    assert_eq!(
        entry.action,
        mailstash_core::session::Action::MoveTo("Einkauf/Büro".into())
    );
    assert_eq!(h.state().selected, 0, "the mail stays selected");
    // Back to the inbox: nothing is left to do.
    h.get_by_label("Verschieben nach Posteingang").click();
    h.run();
    assert!(h.state().session.jobs().is_empty());
}

#[test]
fn the_chosen_folder_is_taken_back_by_its_cross_or_a_second_click() {
    let mut app = MailstashApp::default();
    app.use_folders(&["Flyer"]);
    app.reload();
    let subject = app.mails[0].subject.clone();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("Verschieben nach Flyer").click();
    h.run();
    assert_eq!(h.state().session.jobs().len(), 1);
    h.get_by_label("Verschieben nach Flyer").click();
    h.run();
    assert!(h.state().session.jobs().is_empty(), "the second click takes it back");
    h.get_by_label("Verschieben nach Flyer").click();
    h.run();
    h.get_by_label(&format!("Ordnerwahl entfernen: {subject}")).click();
    h.run();
    assert!(h.state().session.jobs().is_empty(), "the cross takes it back");
}

#[test]
fn the_folder_list_comes_from_a_file_that_is_read_again_on_synchronising() {
    let path = std::env::temp_dir().join(format!("mailstash-ordner-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = MailstashApp::default();
    app.load_folders(&path, true);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Einkauf/Material"));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("Verschieben nach Flyer");
    std::fs::write(&path, "# Kommentar\nProjekte/Nord/\n").unwrap();
    h.get_by_label("Synchronisieren").click();
    // The bar moves for a moment, so the window does not settle at once.
    h.run_steps(5);
    h.get_by_label("Verschieben nach Projekte/Nord");
    h.get_by_label("Verschieben nach Projekte");
    assert!(h.query_by_label("Verschieben nach Flyer").is_none());
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn the_arrow_keys_scroll_the_mail_list_along_with_the_selection() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    let mails = (0..40)
        .map(|i| Mail {
            id: format!("m{i}"),
            folder: "Inbox".into(),
            subject: format!("Betreff {i}"),
            ..Mail::default()
        })
        .collect();
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], mails)));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.run();
    for _ in 0..25 {
        h.key_press(egui::Key::ArrowDown);
        h.run();
    }
    let app = h.state();
    assert_eq!(app.selected, 25);
    assert!(app.rows_in_view.contains(&25), "{:?}", app.rows_in_view);
    for _ in 0..25 {
        h.key_press(egui::Key::ArrowUp);
        h.run();
    }
    let app = h.state();
    assert_eq!(app.selected, 0);
    assert!(app.rows_in_view.contains(&0), "{:?}", app.rows_in_view);
}

#[test]
fn scrolling_with_the_wheel_is_not_pulled_back_to_the_selected_row() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    let mails = (0..40)
        .map(|i| Mail {
            id: format!("m{i}"),
            folder: "Inbox".into(),
            subject: format!("Betreff {i}"),
            ..Mail::default()
        })
        .collect();
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], mails)));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.run();
    assert_eq!(h.state().selected, 0);
    // The pointer is over the list; the wheel turns down.
    let over = h.get_by_label_contains("Betreff 1").rect().center();
    h.event(egui::Event::PointerMoved(over));
    for _ in 0..6 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, -4.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(3);
    }
    h.run_steps(5);
    let app = h.state();
    assert_eq!(app.selected, 0, "the wheel does not change the selection");
    assert!(
        app.rows_in_view.start > 3,
        "the list stays where it was scrolled to: {:?}",
        app.rows_in_view
    );
}

#[test]
fn the_html_of_a_mail_is_shown_as_text_with_a_switch_to_the_plain_text() {
    use mailstash_core::mail::{Mail, MockBackend};
    use mailstash_core::session::Session;
    let mail = Mail {
        id: "h".into(),
        folder: "Inbox".into(),
        from: "Shop <a@b.example>".into(),
        subject: "Angebote".into(),
        body: "Nur der Text".into(),
        html: "<html><body><h1>Große Überschrift</h1><p>Mit <b>fettem</b> Text und \
               <a href=\"https://x.example\">einem Link</a>.</p><ul><li>Erstens</li></ul>\
               <script>alert(1)</script></body></html>"
            .into(),
        ..Mail::default()
    };
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], vec![mail])));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.run();
    h.get_by_label_contains("Große Überschrift");
    h.get_by_label_contains("Mit fettem Text und einem Link.");
    h.get_by_label_contains("• Erstens");
    assert!(h.query_by_label_contains("<h1>").is_none(), "no tags on the screen");
    assert!(h.query_by_label_contains("alert").is_none(), "no script");
    assert!(h.query_by_label_contains("Nur der Text").is_none());
    h.get_by_label("Nur Text anzeigen").click();
    h.run();
    h.get_by_label_contains("Nur der Text");
    assert!(h.query_by_label_contains("Große Überschrift").is_none());
    h.get_by_label("Als HTML anzeigen").click();
    h.run();
    h.get_by_label_contains("Große Überschrift");
}
