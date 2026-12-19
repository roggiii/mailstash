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
        "the demo mailbox is in the arrow next to Postfächer"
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
    let width = h.get_by_label("Update simulieren").rect().width();
    assert!((width - 380.0).abs() < 1.0, "Update simulieren: {width}");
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
fn the_demo_mailbox_can_be_loaded_from_the_mailbox_dropdown() {
    let mut h = harness();
    let temp = tempfile::tempdir().expect("temp folder");
    h.state_mut().demo_dir = temp.path().join("demo");
    h.state_mut().session.inventory.items.clear();
    h.get_by_label("Postfach wechseln").click();
    h.run();
    h.get_by_label("Demo-Postfach laden").click();
    // The bar moves for a moment, so the window never settles at once: step instead of run.
    h.run_steps(5);
    assert_eq!(h.state().mails.len(), 11);
    assert!(
        h.state().message.contains("Demo-Postfach geladen"),
        "{}",
        h.state().message
    );
}

#[test]
fn the_status_line_shows_no_messages_or_log_lines_and_the_version_stays_at_the_edge() {
    let mut h = harness();
    h.run();
    let version_before = h.get_by_label_contains("v0.").rect().top();
    h.state_mut().message = format!("Rechnung - Position gestrichen: {}", "sehr langer Text ".repeat(60));
    h.state_mut().session.event("Etwas ist passiert", None);
    h.run();
    h.run();
    assert!(h.query_all_by_label_contains("Position gestrichen").next().is_none());
    assert!(h.query_all_by_label_contains("Etwas ist passiert").next().is_none());
    assert!(h.query_by_label("Log:").is_none());
    let version_after = h.get_by_label_contains("v0.").rect().top();
    assert!(
        (version_after - version_before).abs() < 1.0,
        "the version line does not move: {version_before} -> {version_after}"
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

#[test]
fn the_progress_bar_is_drawn_before_the_demo_mailbox_is_read() {
    let mut h = harness();
    let temp = tempfile::tempdir().expect("temp folder");
    h.state_mut().demo_dir = temp.path().join("demo");
    h.get_by_label("Postfach wechseln").click();
    h.run();
    h.get_by_label("Demo-Postfach laden").click();
    h.step();
    h.get_by_label("Lade Testmails …");
    h.run_steps(5);
    assert_eq!(h.state().mails.len(), 11);
    // A short load keeps the bar for a moment, as the person's feedback; then it is gone.
    h.get_by_label("Lade Testmails …");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    h.run_steps(3);
    assert!(
        h.query_by_label("Lade Testmails …").is_none(),
        "the bar is gone afterwards"
    );
}

#[test]
fn synchronising_shows_the_bar_for_a_moment_even_when_nothing_is_new() {
    let mut h = harness();
    h.run();
    h.get_by_label("Synchronisieren").click();
    h.run_steps(3);
    h.get_by_label("Synchronisiere …");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    h.run_steps(3);
    assert!(
        h.query_by_label("Synchronisiere …").is_none(),
        "the bar is gone afterwards"
    );
}

#[test]
fn the_bar_fills_up_while_it_is_shown() {
    use egui_kittest::kittest::NodeT;
    let mut h = harness();
    h.run();
    let value = |h: &Harness<'_, MailstashApp>| {
        h.get_by_role(egui::accesskit::Role::ProgressIndicator)
            .accesskit_node()
            .numeric_value()
            .expect("the bar has a value")
    };
    h.get_by_label("Synchronisieren").click();
    h.run_steps(2);
    let first = value(&h);
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.run_steps(2);
    let later = value(&h);
    // The value is in percent.
    assert!(later > first + 30.0, "the bar moves: {first} -> {later}");
    assert!(later <= 100.0);
}

#[test]
fn the_github_link_stands_in_the_title_bar_left_of_the_window_buttons() {
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 200.0)).build_ui_state(
        |ui, app: &mut MailstashApp| app.show_title_bar(ui),
        MailstashApp::default(),
    );
    h.run();
    let link = h.get_by_label("GitHub").rect();
    let minimize = h.get_by_label("Fenster minimieren").rect();
    let maximize = h.get_by_label("Fenster maximieren").rect();
    let close = h.get_by_label("Fenster schließen").rect();
    assert!(
        link.right() <= minimize.left() + 0.5,
        "link {link:?} left of minimize {minimize:?}"
    );
    assert!(minimize.right() <= maximize.left() + 0.5 && maximize.right() <= close.left() + 0.5);
    assert!(close.right() > 1400.0 - 40.0, "close is at the right edge: {close:?}");
    for part in [link, minimize, maximize] {
        assert!((part.center().y - close.center().y).abs() < 1.0, "one line: {part:?}");
    }
    assert!(link.width() > 40.0, "a sign and the word: {} px", link.width());
    // The menu bar of the program does not carry the link any more.
    let mut h = harness();
    h.run();
    assert!(h.query_by_label("GitHub").is_none());
}

/// A window that was closed while minimised comes back this small.
#[test]
fn a_tiny_window_is_drawn_without_a_crash() {
    for tab in [Tab::Mailbox, Tab::Inventory, Tab::Jobs, Tab::Actions, Tab::Log] {
        let mut app = MailstashApp::default();
        app.tab = tab;
        let mut h = Harness::builder()
            .with_size(egui::vec2(158.0, 26.0))
            .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), app);
        h.run_steps(3);
    }
}

#[test]
fn the_ai_settings_are_in_a_window_of_their_own() {
    let mut h = harness();
    h.get_by_label("Einstellungen").click();
    h.run();
    assert!(h.query_by_label("MCP-Server (KI-Zugriff)").is_none());
    h.get_by_label("Agenten-Einstellungen…").click();
    h.run();
    h.get_by_label("MCP-Server (KI-Zugriff)");
    h.get_by_label("Mit Claude-App verbinden");
    h.get_by_label("Verbindung entfernen");
    h.get_by_label("Befehl kopieren");
    h.get_by_label("Schließen").click();
    h.run();
    assert!(h.query_by_label("Mit Claude-App verbinden").is_none());
}
