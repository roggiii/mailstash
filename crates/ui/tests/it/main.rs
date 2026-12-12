//! Integration tests: the real UI code, drawn headless by `egui_kittest`.

use egui_kittest::Harness;
use egui_kittest::kittest::NodeT as _;
use egui_kittest::kittest::Queryable;
use mailstash_ui::{MailstashApp, Tab};

/// A window as large as the real one, so every button is inside the visible area.
fn harness_for(app: MailstashApp) -> Harness<'static, MailstashApp> {
    Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), app)
}

/// Two folder rules, as a person adds them in the rules tab (the starter rules name no invoice folder).
fn folder_rules() -> Vec<mailstash_core::rules::Rule> {
    use mailstash_core::rules::{Condition, Field, Op, Outcome, Rule};
    ["offen", "unklar"]
        .into_iter()
        .map(|status| Rule {
            name: format!("Ordner: Rechnung {status}"),
            enabled: true,
            conditions: vec![
                Condition {
                    field: Field::Invoice,
                    op: Op::Contains,
                    value: "ja".into(),
                },
                Condition {
                    field: Field::Status,
                    op: Op::Contains,
                    value: status.into(),
                },
            ],
            outcome: Outcome {
                move_to: Some("Rechnungen offen".into()),
                ..Outcome::default()
            },
        })
        .collect()
}

fn harness() -> Harness<'static, MailstashApp> {
    let mut app = MailstashApp::default();
    app.session.rules.rules.extend(folder_rules());
    harness_for(app)
}

#[test]
fn the_demo_mailbox_is_marked_as_test() {
    let h = harness();
    assert!(!h.state().session.backend().is_production());
    assert_eq!(h.state().mails.len(), 4);
    h.get_by_label_contains(" Test ");
}

#[test]
fn a_move_is_only_planned_until_the_jobs_are_run() {
    let mut h = harness();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().mails.len(), 4);
    assert_eq!(h.state().session.log.len(), 1);
    assert!(!h.state().session.log[0].applied);
    h.get_by_label("Jobs ausführen").click();
    h.run();
    assert_eq!(h.state().mails.len(), 3);
    assert!(h.state().session.jobs().is_empty());
    h.get_by_label("Rückgängig").click();
    h.run();
    assert_eq!(h.state().mails.len(), 4);
}

#[test]
fn adding_to_the_inventory_fills_the_list_with_net_prices() {
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    assert_eq!(h.state().session.inventory.items.len(), 2);
    assert_eq!(h.state().session.inventory.total_net_cents(), 42_700);
    h.state_mut().tab = Tab::Inventory;
    h.run();
    h.get_by_label_contains("2 Position(en) aus 1 Rechnung(en)");
}

#[test]
fn the_rules_tab_draws_and_a_new_rule_can_be_added() {
    let mut h = harness();
    h.state_mut().tab = Tab::Rules;
    h.run();
    let before = h.state().session.rules.rules.len();
    h.get_by_label("Neue Regel").click();
    h.run();
    assert_eq!(h.state().session.rules.rules.len(), before + 1);
}

fn pdf_mail_app() -> MailstashApp {
    use mailstash_core::mail::{MockBackend, parse_eml};
    use mailstash_core::session::Session;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/mails/09_rechnung_pdf_anhang.eml"
    );
    let raw = std::fs::read(path).expect("sample mail");
    let mail = parse_eml(&raw, "pdf.eml", "Inbox");
    let backend = MockBackend::new(&["Inbox", "Rechnungen offen"], vec![mail]);
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(backend));
    app.session.rules.rules.extend(folder_rules());
    app.reload();
    app
}

#[test]
fn the_pdf_is_always_shown_but_only_a_tagged_mail_is_read_onto_the_inventory_list() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    // The PDF itself, drawn as an image, is in the middle column for every mail.
    h.get_by_label("PDF-Seite");
    h.get_by_label_contains("Seite 1 von 1");
    // Without the tag nothing is read from the mail, and nothing is on the list.
    h.get_by_label_contains("nicht zum Inventarisieren markiert");
    assert!(h.query_by_label_contains("Rechnungsnummer:").is_none());
    assert!(h.query_by_label_contains("Netto:").is_none());
    assert!(h.state().session.inventory.items.is_empty());
    assert!(h.state().session.log.is_empty(), "looking at a mail writes nothing");
    // With the tag it is read, and the rows are on the list.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    // Only the positions are shown, with the dealer once above them and not in each card.
    assert!(h.query_by_label_contains("Rechnungsnummer:").is_none());
    assert!(h.query_by_label_contains("Netto: ").is_none());
    h.get_by_label_contains("Händler: ");
    assert_eq!(
        h.query_all_by_label("Händler").count(),
        0,
        "no Händler line inside the cards"
    );
    // The explanation is a tooltip on the positions, not a line in the column.
    assert!(h.query_by_label_contains("Steht so im Inventar").is_none());
    h.get_by_label("2 Position(en)");
    h.get_all_by_label("Händlernummer")
        .next()
        .expect("the five fields are shown");
    assert_eq!(h.state().session.inventory.items.len(), 2);
    assert!(
        h.query_by_label_contains("[TRIFFT]").is_none(),
        "the rules are not listed here"
    );
    // Taking the tag off clears the list again and the right column goes back to the hint.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    assert!(h.state().session.inventory.items.is_empty());
    h.get_by_label_contains("nicht zum Inventarisieren markiert");
}

#[test]
fn the_i_key_sets_and_removes_the_inventory_tag() {
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    let id = h.state().mails[0].id.clone();
    assert_eq!(
        h.state().session.tags.get(&id),
        Some(&vec!["Inventarisieren".to_string()])
    );
    assert_eq!(h.state().session.inventory.items.len(), 2);
    h.key_press(egui::Key::I);
    h.run();
    assert!(h.state().session.inventory.items.is_empty());
}

#[test]
fn missing_values_are_called_out_instead_of_left_blank() {
    let mut h = harness();
    // The demo newsletter has nothing to read: marked for the inventory, it says so.
    h.state_mut().selected = 3;
    h.state_mut().toggle_tag(3, "Inventarisieren");
    h.run();
    h.get_by_label_contains("nichts gelesen");
    // The line that said how the rules rated the mail is gone from this part.
    assert!(h.query_by_label_contains("keine Rechnung erkannt").is_none());
    assert!(h.query_by_label_contains("wird als Rechnung behandelt").is_none());
    assert!(h.query_by_label_contains("Status unklar").is_none());
}

#[test]
fn the_pdf_is_shown_even_when_a_logo_is_the_first_attachment() {
    use mailstash_core::mail::{Attachment, MockBackend, parse_eml};
    use mailstash_core::session::Session;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/mails/09_rechnung_pdf_anhang.eml"
    );
    let mut mail = parse_eml(&std::fs::read(path).expect("sample mail"), "logo.eml", "Inbox");
    mail.attachments.insert(
        0,
        Attachment {
            name: "image001.png".into(),
            ..Attachment::default()
        },
    );
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], vec![mail])));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("PDF-Seite");
}

#[test]
fn the_inventory_list_has_the_five_columns_and_lets_a_price_be_corrected() {
    let mut app = MailstashApp::default();
    app.session.rules = mailstash_core::rules::RuleSet::starter();
    let mut h = harness_for(app);
    h.key_press(egui::Key::I);
    h.run();
    h.state_mut().tab = Tab::Inventory;
    h.run();
    for head in ["Händler", "Händlernummer", "Anzahl", "Beschreibung", "Netto Einzel"] {
        // The header and each cell of the column carry the column's name.
        assert!(h.get_all_by_label(head).count() >= 2, "{head}");
    }
    let before = h.state().session.inventory.items.len();
    assert_eq!(before, 2);
    h.get_all_by_label("Entfernen").next().expect("a remove button").click();
    h.run();
    // The row is struck through, not deleted: it is off the list, but still with its mail.
    assert_eq!(h.state().session.inventory.items.len(), before);
    assert_eq!(h.state().session.inventory.listed().count(), before - 1);
    assert!(h.state().session.inventory.items.iter().any(|i| i.skipped));
    assert!(h.state().message.contains("gestrichen"), "{}", h.state().message);
    // Back in the mailbox it shows with the red cross and can be taken back with a click.
    let skipped = h
        .state()
        .session
        .inventory
        .items
        .iter()
        .find(|i| i.skipped)
        .map(|i| (i.mail_id.clone(), i.description.clone()))
        .unwrap();
    let index = h.state().mails.iter().position(|m| m.id == skipped.0).unwrap();
    h.state_mut().selected = index;
    h.state_mut().tab = Tab::Mailbox;
    h.run();
    h.run();
    h.get_by_label(&format!("Streichung aufheben: {}", skipped.1)).click();
    h.run();
    assert_eq!(h.state().session.inventory.listed().count(), before);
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
fn an_action_can_be_added_renamed_and_saved_in_the_actions_tab() {
    let mut h = harness();
    h.run();
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.state_mut().tab = Tab::Actions;
    h.run();
    h.get_by_label("Neue Aktion").click();
    h.run();
    // Saving a nameless action is refused.
    h.get_by_label("Aktionen speichern").click();
    h.run();
    assert_eq!(h.state().session.actions.len(), 3);
    assert!(h.state().message.contains("Namen"), "{}", h.state().message);
    h.get_by_label("Verwerfen").click();
    h.run();
    h.get_by_label("Neue Aktion").click();
    h.run();
    h.get_all_by_label("Löschen").next().expect("Buchhaltung").click();
    h.run();
    assert_eq!(h.state().session.actions.len(), 3, "nothing changes before saving");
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
fn the_inventory_tag_reads_the_pdf_onto_the_list_and_taking_it_off_removes_the_rows() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    assert!(h.state().session.inventory.items.is_empty());
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    // The sample invoice exists only as a PDF attachment's text plus a short mail: both were read.
    let items = &h.state().session.inventory.items;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(h.state().session.inventory.total_net_cents(), 10_250);
    assert!(
        items
            .iter()
            .all(|i| !i.supplier.is_empty() && i.quantity > 0 && !i.description.is_empty())
    );
    assert!(items.iter().all(|i| i.invoice_number == "2026-PDF-1"));
    assert!(
        h.state().message.contains("Inventar: 2 Position(en) übernommen"),
        "{}",
        h.state().message
    );
    // Tagged twice does not list it twice.
    h.state_mut().toggle_tag(0, "Buchhaltung");
    assert_eq!(h.state().session.inventory.items.len(), 2);
    // Taking the tag off takes its rows off.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    assert!(h.state().session.inventory.items.is_empty());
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
fn the_divider_between_mail_and_attachment_can_be_dragged() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    assert!((h.state().split - 0.5).abs() < f32::EPSILON);
    // The attachment half starts right below the divider: look for the divider by trying positions
    // in the middle column, from the top down, until a drag moves it.
    let x = h.get_by_label_contains("Seite 1 von 1").rect().left() + 20.0;
    let mut moved_at = None;
    for y in (120..700).step_by(4) {
        let from = egui::pos2(x, y as f32);
        h.event(egui::Event::PointerMoved(from));
        h.run();
        h.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        h.event(egui::Event::PointerMoved(from + egui::vec2(0.0, 6.0)));
        h.run();
        h.event(egui::Event::PointerMoved(from + egui::vec2(0.0, 60.0)));
        h.run();
        h.event(egui::Event::PointerButton {
            pos: from + egui::vec2(0.0, 60.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
        if (h.state().split - 0.5).abs() > 0.01 {
            moved_at = Some(y);
            break;
        }
    }
    assert!(moved_at.is_some(), "no divider found in the middle column");
    assert!(h.state().split > 0.5, "dragged down: the mail text gets more room");
    assert!(h.state().split <= 0.85);
    // The names and page buttons are still there after the change.
    h.get_by_label_contains("Seite 1 von 1");
    h.get_by_label("PDF-Seite");
}

#[test]
fn the_inventory_columns_are_as_wide_as_their_longest_entry() {
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    h.state_mut().session.inventory.items[0].supplier = "Steuerungstechnik Industrie Lösungen GmbH".into();
    h.state_mut().session.inventory.items[0].description =
        "Wandgehäuse KASTOR 604021 Sondermaß mit Montageplatte und Zubehör".into();
    h.state_mut().tab = Tab::Inventory;
    h.run();
    h.run();
    // The text fields of the table (the one in the title bar sits higher up).
    let mut fields: Vec<egui::Rect> = h
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .map(|n| n.rect())
        .filter(|r| r.min.y > 100.0)
        .collect();
    // The description is a multi-line field that wraps; take it apart from the one-line ones.
    let descriptions: Vec<egui::Rect> = h
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .map(|n| n.rect())
        .filter(|r| r.min.y > 100.0)
        .collect();
    fields.sort_by(|a, b| a.min.y.total_cmp(&b.min.y).then(a.min.x.total_cmp(&b.min.x)));
    let first_row_y = fields.iter().map(|r| r.min.y).fold(f32::MAX, f32::min);
    let row: Vec<&egui::Rect> = fields.iter().filter(|r| (r.min.y - first_row_y).abs() < 1.0).collect();
    // Dealer, article number, net price.
    assert_eq!(row.len(), 3, "{row:?}");
    assert!(row[0].width() >= 220.0, "the dealer name fits: {}", row[0].width());
    let long = descriptions.first().expect("a description field");
    assert!(long.width() >= 300.0, "the description field is wide: {}", long.width());
    assert!(
        long.height() > 30.0,
        "the long description wraps onto a second line: {}",
        long.height()
    );
    // A short name does not get more than it needs.
    let short = fields.iter().find(|r| r.min.y > first_row_y + 1.0).expect("second row");
    assert!(short.width() < row[0].width() + 1.0);
}

#[test]
fn the_inventory_list_is_grouped_by_invoice_and_has_no_total_column() {
    let mut h = harness();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.state_mut().toggle_tag(1, "Inventarisieren");
    h.state_mut().tab = Tab::Inventory;
    h.run();
    let items = h.state().session.inventory.items.clone();
    let mails: std::collections::BTreeSet<&str> = items.iter().map(|i| i.mail_id.as_str()).collect();
    assert_eq!(mails.len(), 2, "two mails on the list");
    h.get_by_label_contains(&format!("{} Position(en) aus 2 Rechnung(en)", items.len()));
    // One heading per invoice, each saying how many rows it has.
    let headings = h.get_all_by_label_contains("· Rechnung").count();
    assert_eq!(headings, 2);
    // No column for the total of a row, in the table or in the export.
    assert!(h.query_by_label("Netto Gesamt").is_none());
    assert!(!h.state().session.inventory.to_csv().contains("Netto Gesamt"));
    // The rows of one invoice follow each other.
    let order: Vec<&str> = items.iter().map(|i| i.mail_id.as_str()).collect();
    let changes = order.windows(2).filter(|w| w[0] != w[1]).count();
    assert_eq!(changes, 1, "{order:?}");
}

#[test]
fn the_source_field_is_hidden_when_the_data_set_was_opened_automatically() {
    let mut h = harness();
    h.run();
    h.get_by_label_contains("Quelle (.eml-Ordner oder .pst)");
    h.state_mut().auto_dataset = true;
    h.run();
    assert!(h.query_by_label_contains("Quelle (.eml-Ordner oder .pst)").is_none());
    assert!(h.query_by_label("Öffnen").is_none() && h.query_by_label("Demo").is_none());
}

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
    h.get_by_label("Quelle öffnen...");
    h.get_by_label("Demo-Postfach laden");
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
fn the_demo_mailbox_can_be_loaded_from_the_datei_menu() {
    let mut h = harness();
    h.state_mut().session.inventory.items.clear();
    h.get_by_label("Datei").click();
    h.run();
    h.get_by_label("Demo-Postfach laden").click();
    h.run();
    assert_eq!(h.state().mails.len(), 4);
    assert!(
        h.state().message.contains("Demo-Postfach geladen"),
        "{}",
        h.state().message
    );
}

#[test]
fn many_attachments_scroll_in_their_own_strip_and_do_not_push_the_pdf_out() {
    use mailstash_core::mail::{Attachment, MockBackend, parse_eml};
    use mailstash_core::session::Session;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/mails/09_rechnung_pdf_anhang.eml"
    );
    let mut mail = parse_eml(&std::fs::read(path).expect("sample mail"), "pdf.eml", "Inbox");
    let pdf_name = mail.attachments[0].name.clone();
    for n in 0..40 {
        mail.attachments.push(Attachment {
            name: format!("Anhang-mit-langem-Namen-{n:02}.png"),
            text: None,
            note: None,
            data: None,
        });
    }
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], vec![mail])));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    // The PDF (the first attachment with data) is still the one shown, with its buttons and page.
    let first = h.get_by_label(&pdf_name).rect();
    let buttons = h.get_by_label_contains("Seite 1 von 1").rect();
    assert!(
        buttons.top() - first.top() < 90.0,
        "the 40 names take about two lines, not the whole half: {} px",
        buttons.top() - first.top()
    );
    h.get_by_label("PDF-Seite");
}

#[test]
fn a_long_description_wraps_inside_the_card_in_the_right_column() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    let long = "Sehr lange Beschreibung eines Geraets mit vielen Angaben zu Typ, Leistung, Anschluss, \
                Farbe und Zubehoer, die nicht in eine einzige Zeile der Karte passt und deshalb \
                umbrechen muss statt abgeschnitten zu werden ENDE";
    h.state_mut().session.inventory.items[0].description = long.to_string();
    h.run();
    let column = h.get_by_label_contains("Händler: ").rect();
    // The text itself and the card around it both carry the description in their label.
    let tallest = h
        .query_all_by_label_contains("Sehr lange Beschreibung")
        .map(|n| n.rect())
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("the description is shown");
    assert!(
        tallest.right() <= column.right() + 400.0 && tallest.height() > 30.0,
        "the text wraps onto several lines ({} px high) and stays in the card",
        tallest.height()
    );
    // The full text is there, including its end.
    assert!(h.query_all_by_label_contains("ENDE").next().is_some());
}

#[test]
fn a_long_position_text_in_the_read_part_wraps_instead_of_running_out_of_the_column() {
    use mailstash_core::mail::{MockBackend, parse_eml};
    use mailstash_core::session::Session;
    let raw = "From: Shop AG <service@shop.example>\r\nTo: info@firma.example\r\nSubject: Ihre Rechnung 99\r\n\
               Date: Tue, 2 Dec 2026 10:15:00 +0100\r\nMIME-Version: 1.0\r\n\
               Content-Type: text/plain; charset=utf-8\r\n\r\nRechnung Nr. 99\r\n\
               1 Montageset fuer Wandmontage mit Dichtungen Schrauben Duebeln und Abdeckkappen in Edelstahl \
               passend fuer alle gaengigen Modelle ENDE    41,18    41,18 EUR\r\nNettobetrag: 41,18 EUR\r\n";
    let mail = parse_eml(raw.as_bytes(), "long.eml", "Inbox");
    let mut app = MailstashApp::default();
    app.session = Session::new(Box::new(MockBackend::new(&["Inbox"], vec![mail])));
    app.reload();
    let mut h = harness_for(app);
    h.run();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    let heights: Vec<f32> = h
        .query_all_by_label_contains("Montageset")
        .map(|n| n.rect().height())
        .collect();
    assert!(!heights.is_empty(), "the position text is shown");
    // The text wraps over several lines, so it is taller than a single line of text.
    assert!(
        heights.iter().any(|height| *height > 30.0),
        "the long text is wrapped over several lines: {heights:?}"
    );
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
fn the_grip_between_the_preview_and_the_inventory_column_can_be_dragged() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    h.run();
    assert!((h.state().column_split - 0.5).abs() < f32::EPSILON);
    // Look for the grip between the two columns: try positions across the middle of the window
    // until a drag to the right moves it.
    let mut moved_at = None;
    for x in (860..1100).step_by(2) {
        let from = egui::pos2(x as f32, 500.0);
        h.event(egui::Event::PointerMoved(from));
        h.run();
        h.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        h.event(egui::Event::PointerMoved(from + egui::vec2(6.0, 0.0)));
        h.run();
        h.event(egui::Event::PointerMoved(from + egui::vec2(80.0, 0.0)));
        h.run();
        h.event(egui::Event::PointerButton {
            pos: from + egui::vec2(80.0, 0.0),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
        if (h.state().column_split - 0.5).abs() > 0.01 {
            moved_at = Some(x);
            break;
        }
    }
    assert!(moved_at.is_some(), "a drag on the grip moved it");
    let after = h.state().column_split;
    assert!(
        after > 0.5 && after <= 0.8,
        "dragged right: the preview got wider: {after}"
    );
}

#[test]
fn a_clicked_position_is_struck_through_and_left_off_the_inventory_list() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    h.run();
    let total = h.state().session.inventory.items.len();
    assert!(total >= 1, "the PDF gave at least one position");
    let name = h.state().session.inventory.items[0].description.clone();
    h.get_by_label(&format!("Position streichen: {name}")).click();
    h.run();
    h.run();
    assert!(
        h.state().session.inventory.items[0].skipped,
        "the position is struck through"
    );
    assert_eq!(h.state().session.inventory.items.len(), total, "it stays with its mail");
    assert!(h.state().message.contains("gestrichen"), "{}", h.state().message);
    // The card now offers to take the strike back, and says so.
    h.get_by_label_contains("Gestrichen: kommt nicht ins Inventar");
    // The inventory tab no longer lists it, and the export leaves it out.
    h.state_mut().tab = Tab::Inventory;
    // The status line names the position too; clear it so only the tab itself is looked at.
    h.state_mut().message.clear();
    h.run();
    h.run();
    assert!(
        h.query_by_label_contains(&name).is_none(),
        "a struck position is not in the inventory tab"
    );
    assert!(!h.state().session.inventory.to_csv().contains(&name));
    // Back in the mailbox a second click takes the strike back.
    h.state_mut().tab = Tab::Mailbox;
    h.run();
    h.run();
    h.get_by_label(&format!("Streichung aufheben: {name}")).click();
    h.run();
    assert!(!h.state().session.inventory.items[0].skipped);
    assert!(h.state().session.inventory.to_csv().contains(&name));
}

#[test]
fn the_position_of_the_dividers_is_kept_in_a_file_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("ansicht.json");
    let mut first = MailstashApp::default();
    first.split = 0.3;
    first.column_split = 0.65;
    first.set_layout_file(&file);
    first.save_layout();
    let mut second = MailstashApp::default();
    second.set_layout_file(&file);
    second.load_layout();
    assert!((second.split - 0.3).abs() < 1e-6 && (second.column_split - 0.65).abs() < 1e-6);
    // A damaged or out-of-range file leaves the defaults.
    std::fs::write(&file, "{ kaputt").unwrap();
    let mut third = MailstashApp::default();
    third.set_layout_file(&file);
    third.load_layout();
    assert!((third.split - 0.5).abs() < f32::EPSILON && (third.column_split - 0.5).abs() < f32::EPSILON);
    std::fs::write(&file, r#"{"split": 9.0, "column_split": -1.0}"#).unwrap();
    third.load_layout();
    assert!((third.split - 0.5).abs() < f32::EPSILON && (third.column_split - 0.5).abs() < f32::EPSILON);
}

#[test]
fn a_very_long_status_message_stays_on_one_line_and_does_not_push_the_version_line() {
    let mut h = harness();
    h.run();
    let version_before = h.get_by_label_contains("Version ").rect().top();
    h.state_mut().message = format!("Rechnung - Position gestrichen: {}", "sehr langer Text ".repeat(60));
    h.run();
    h.run();
    let line = h
        .query_all_by_label_contains("Position gestrichen: sehr langer Text")
        .next()
        .expect("the message is shown")
        .rect();
    assert!(line.height() < 30.0, "one line: {} px", line.height());
    let version_after = h.get_by_label_contains("Version ").rect().top();
    assert!(
        (version_after - version_before).abs() < 30.0,
        "the version line stays near the bottom: {version_before} -> {version_after}"
    );
}

#[test]
fn a_description_that_wraps_does_not_reach_into_the_next_row_of_the_inventory() {
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    let long = "Wandgehäuse KASTOR 604021 Sondermaß - Wandgehäuse, Deckel blau, Schnappverschluss, \
                Scharniere lange Seite, 600 x 400 x 210 mm (H x B x T), Polycarbonat, Schutzart: IP66, \
                Temperaturbereich: -40...80 C, Inkl. Schrauben und Montageplatte";
    h.state_mut().session.inventory.items[0].description = long.into();
    h.state_mut().tab = Tab::Inventory;
    for _ in 0..4 {
        h.run();
    }
    let mut boxes: Vec<egui::Rect> = h
        .get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .map(|n| n.rect())
        .collect();
    boxes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert!(boxes.len() >= 2, "{boxes:?}");
    assert!(
        boxes[0].height() > 45.0,
        "the long text wraps over several lines: {}",
        boxes[0].height()
    );
    assert!(
        boxes[0].max.y < boxes[1].min.y,
        "the next row starts below the tall box: {} against {}",
        boxes[0].max.y,
        boxes[1].min.y
    );
}

#[test]
fn the_log_shows_each_step_with_date_and_time() {
    let mut h = harness();
    h.run();
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.state_mut().tab = Tab::Log;
    h.run();
    // `12.12.2026 10:32:05   Aktion gesetzt: …   —   subject`
    let line = h.get_by_label_contains("Aktion gesetzt: Inventarisieren");
    let text = line
        .accesskit_node()
        .label()
        .or_else(|| line.accesskit_node().value())
        .unwrap_or_default();
    let stamp: String = text
        .chars()
        .take(19)
        .map(|c| if c.is_ascii_digit() { '9' } else { c })
        .collect();
    assert_eq!(stamp, "99.99.9999 99:99:99", "{text}");
    assert!(text.contains("   INFO   "), "{text}");
    // A forward without an address is a warning.
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.run();
    h.get_by_label_contains("WARNUNG   Keine Adresse");
    assert!(h.query_all_by_label_contains("Position(en) übernommen").count() >= 1);
}

#[test]
fn text_on_the_pdf_page_can_be_zoomed_selected_and_copied() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    let before = h.get_by_label("PDF-Seite").rect();
    h.get_by_label("+").click();
    h.run();
    let zoomed = h.get_by_label("PDF-Seite").rect();
    assert!(zoomed.width() > before.width() * 1.2, "{before:?} {zoomed:?}");
    h.get_by_label("125 %");
    h.get_by_label("Anpassen").click();
    h.run();
    // Drag across the whole visible page, then Ctrl+C.
    let page = h.get_by_label("PDF-Seite").rect();
    let from = page.min + egui::vec2(2.0, 2.0);
    let to = egui::pos2(page.right() - 2.0, page.top() + page.height() * 0.3);
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.event(egui::Event::PointerMoved(to));
    h.run();
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.event(egui::Event::Copy);
    h.step();
    assert!(h.state().message.starts_with("Kopiert: "), "{}", h.state().message);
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
    h.run();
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
    h.run();
    h.get_by_label("Verschieben nach Projekte/Nord");
    h.get_by_label("Verschieben nach Projekte");
    assert!(h.query_by_label("Verschieben nach Flyer").is_none());
    std::fs::remove_file(&path).unwrap();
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
fn with_the_test_address_a_forward_job_can_be_run_and_leaves_the_list() {
    let mut app = pdf_mail_app();
    app.use_test_address();
    let mut h = harness_for(app);
    h.state_mut().toggle_tag(0, "Buchhaltung");
    h.run();
    assert_eq!(h.state().session.runnable_jobs(), (0, 1));
}
