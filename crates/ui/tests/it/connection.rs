use super::*;

fn name(h: &mut Harness<'static, MailstashApp>, text: &str) {
    h.get_by_label("Name *:").click();
    h.run();
    h.get_by_label("Name *:").type_text(text);
    h.run();
}

#[test]
fn the_connection_window_shows_the_rights_and_the_help() {
    let mut h = harness();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label("Postfach-Verbindung…").click();
    h.run();
    h.get_by_label("Neues Postfach").click();
    h.run();
    name(&mut h, "Buchhaltung");
    h.get_by_label("Verzeichnis-ID (Mandant):");
    h.get_by_label("Mail.Read.Shared");
    // All boxes are equally high and wide, one below the other.
    let kind = h.get_by_value("Microsoft Geschäftlich").rect();
    for name in [
        "Name *:",
        "Anwendungs-ID (Client):",
        "Verzeichnis-ID (Mandant):",
        "Postfach:",
    ] {
        let field = h.get_by_label(name).rect();
        assert!((field.left() - kind.left()).abs() < 1.0, "{name} {field:?} {kind:?}");
        assert!((field.right() - kind.right()).abs() < 1.0, "{name} {field:?} {kind:?}");
        assert!(
            (field.height() - kind.height()).abs() < 1.0,
            "{name} {field:?} {kind:?}"
        );
    }
    h.get_by_value("Microsoft Geschäftlich").click();
    h.run();
    h.get_by_label("Microsoft Privat").click();
    h.run();
    assert!(h.query_by_label("Verzeichnis-ID (Mandant):").is_none());
    assert!(h.query_by_label("Mail.Read.Shared").is_none());
    assert!(h.query_by_label("Postfach:").is_none(), "no address for private");
    h.get_by_label("Beschreibung:");
    // Removing asks first; Esc takes back the question only.
    h.get_by_label("Entfernen").click();
    h.run();
    h.get_by_label("Ja, entfernen");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Ja, entfernen").is_none());
    h.get_by_label("Entfernen").click();
    h.run();
    h.get_by_label("Ja, entfernen").click();
    h.run();
    assert!(h.query_by_label("Name *:").is_none(), "the mailbox is gone");
    h.get_by_label("Neues Postfach").click();
    h.run();
    name(&mut h, "Privat");
    h.get_by_label("Rechte testen");
    let ok = h.get_by_label("OK").rect();
    h.get_by_label("Hilfe").click();
    h.run();
    assert_eq!(h.get_by_label("OK").rect(), ok, "the window keeps its size");
    h.get_by_label("Entra Admin Center öffnen");
    assert!(h.query_by_label("Name *:").is_none(), "the help replaces the form");
    h.get_by_label("Zurück").click();
    h.run();
    h.get_by_label("Mail.Read.Shared");
    // "Speichern" is for changes only; it keeps the window open, "OK" closes it.
    let save_is_off = |h: &Harness<'_, MailstashApp>| {
        use egui_kittest::kittest::NodeT;
        h.get_by_label("Speichern").accesskit_node().is_disabled()
    };
    assert!(!save_is_off(&h), "the new mailbox is a change");
    h.get_by_label("Speichern").click();
    h.run();
    h.get_by_label("Rechte testen");
    assert!(save_is_off(&h), "nothing to save after saving");
    name(&mut h, "Privat 2");
    assert!(!save_is_off(&h), "a typed change makes it clickable again");
    h.get_by_label("OK").click();
    h.run();
    assert!(h.query_by_label("Rechte testen").is_none());
}

#[test]
fn the_ribbon_opens_the_manager_and_offers_the_mailboxes() {
    let mut h = harness();
    h.run();
    h.get_by_label("Postfach wechseln").click();
    h.run();
    h.get_by_label("Noch kein Postfach angelegt");
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Postfächer").click();
    h.run();
    h.get_by_label("Neues Postfach");
}

#[test]
fn nothing_behind_the_window_reacts() {
    let mut h = harness();
    h.run();
    let subject = h.state().mails[1].subject.clone();
    let row = h.get_all_by_label_contains(&subject).next().unwrap().rect().center();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label("Postfach-Verbindung…").click();
    h.run();
    h.hover_at(row);
    h.run();
    h.drag_at(row);
    h.drop_at(row);
    h.run();
    h.key_press(egui::Key::J);
    h.run();
    assert_eq!(h.state().selected, 0);
    h.get_by_label("Postfach öffnen");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Postfach öffnen").is_none(), "Esc closes");
}
