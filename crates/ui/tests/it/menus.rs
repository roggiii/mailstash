use super::*;

#[test]
fn datei_and_einstellungen_are_two_menus_next_to_each_other() {
    let mut h = harness();
    h.run();
    // Closed, the bar shows nothing but the two titles.
    let datei = h.get_by_label("Datei").rect();
    let settings = h.get_by_label("Einstellungen").rect();
    assert!(settings.left() > datei.right() - 1.0 && (settings.center().y - datei.center().y).abs() < 4.0);
    h.get_by_label("Datei").click();
    h.run();
    assert!(h.query_by_label("Quelle öffnen...").is_none());
    assert!(
        h.query_by_label("Demo-Postfach laden").is_none(),
        "it is in the debug menu"
    );
    h.get_by_label("Inventar als CSV speichern");
    h.get_by_label("Beenden");
    assert!(h.query_by_label("Theme").is_none(), "the settings are not inside Datei");
}

#[test]
fn the_einstellungen_menu_opens_on_its_own_with_theme_and_updates() {
    let mut h = harness();
    h.run();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label("Theme");
    h.get_by_label("Dunkel");
    assert!(
        h.query_by_label("Demo-Postfach laden").is_none(),
        "not the Datei entries"
    );
}

#[test]
fn a_submenu_is_as_wide_as_its_menu() {
    let mut h = harness();
    h.run();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label_contains("Debug").click();
    h.run();
    for entry in ["Demo-Postfach laden", "Update simulieren"] {
        let width = h.get_by_label(entry).rect().width();
        assert!((width - 380.0).abs() < 1.0, "{entry}: {width}");
    }
}

#[test]
fn the_datei_menu_has_a_fixed_width() {
    let mut h = harness();
    h.run();
    h.get_by_label("Datei").click();
    h.run();
    // The entries fill the menu, so their width is the menu's.
    for entry in ["Inventar als CSV speichern", "Beenden"] {
        let width = h.get_by_label(entry).rect().width();
        assert!((width - 380.0).abs() < 1.0, "{entry}: {width}");
    }
}

#[test]
fn the_demo_mailbox_can_be_loaded_from_the_debug_menu() {
    let mut h = harness();
    let temp = tempfile::tempdir().expect("temp folder");
    h.state_mut().demo_dir = temp.path().join("demo");
    h.state_mut().session.inventory.items.clear();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label_contains("Debug").click();
    h.run();
    h.get_by_label("Demo-Postfach laden").click();
    h.run();
    assert_eq!(h.state().mails.len(), 10);
    assert!(
        h.state().message.contains("Demo-Postfach geladen"),
        "{}",
        h.state().message
    );
}

#[test]
fn a_very_long_status_message_stays_on_one_line_and_does_not_push_the_version_line() {
    let mut h = harness();
    h.run();
    let version_before = h.get_by_label_contains("v0.").rect().top();
    h.state_mut().message = format!("Rechnung - Position gestrichen: {}", "sehr langer Text ".repeat(60));
    h.run();
    h.run();
    let line = h
        .query_all_by_label_contains("Position gestrichen: sehr langer Text")
        .next()
        .expect("the message is shown")
        .rect();
    assert!(line.height() < 30.0, "one line: {} px", line.height());
    let version_after = h.get_by_label_contains("v0.").rect().top();
    assert!(
        (version_after - version_before).abs() < 30.0,
        "the version line stays near the bottom: {version_before} -> {version_after}"
    );
}

#[test]
fn the_status_line_counts_mails_and_jobs_and_leads_to_the_job_list() {
    let mut h = harness();
    h.run();
    h.get_by_label("1 von 4");
    assert!(h.query_by_label("1 Job offen").is_none());
    plan_move(&mut h);
    h.get_by_label("1 Job offen").click();
    h.run();
    assert!(h.state().tab == Tab::Jobs);
}

#[test]
fn the_status_line_is_visible_on_every_tab_and_in_a_small_window() {
    for size in [egui::vec2(1400.0, 1000.0), egui::vec2(640.0, 500.0)] {
        for tab in [Tab::Mailbox, Tab::Inventory, Tab::Jobs, Tab::Actions, Tab::Log] {
            let mut app = MailstashApp::default();
            // Enough content on every tab to be taller than the window.
            for i in 0..40 {
                app.session.event(format!("Eintrag {i}"), None);
            }
            app.tab = tab;
            let mut h = Harness::builder()
                .with_size(size)
                .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), app);
            h.run();
            h.run();
            let line = h.get_by_label_contains("v0.").rect();
            assert!(
                line.bottom() <= size.y && line.top() > size.y - 40.0,
                "{size:?}, tab {}: {line:?}",
                tab as u8
            );
        }
    }
}
