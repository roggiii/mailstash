use super::*;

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
fn the_pdf_and_the_positions_are_always_shown_but_only_a_tagged_mail_goes_onto_the_inventory_list() {
    let mut h = harness_for(pdf_mail_app());
    h.run();
    // The PDF itself, drawn as an image, is in the middle column for every mail.
    h.get_by_label("PDF-Seite");
    h.get_by_label_contains("Seite 1 von 1");
    // The positions are shown as a preview, and nothing is on the list.
    h.get_by_label("Positionen fürs Inventar");
    h.get_by_label_contains("Noch nicht im Inventar");
    h.get_by_label("2 Position(en)");
    assert!(h.state().session.inventory.items.is_empty());
    assert!(h.state().session.log.is_empty(), "looking at a mail writes nothing");
    // A preview cannot be struck through: a click on a card does nothing.
    assert!(
        h.query_by_label_contains("Position streichen").is_none(),
        "a preview card is not clickable"
    );
    // With the tag the rows are on the list.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    assert!(h.query_by_label_contains("Noch nicht im Inventar").is_none());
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
        "nothing but the fields is listed here"
    );
    // Taking the tag off clears the list again; the preview is back.
    h.state_mut().toggle_tag(0, "Inventarisieren");
    h.run();
    assert!(h.state().session.inventory.items.is_empty());
    h.get_by_label_contains("Noch nicht im Inventar");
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
    // The line that said how the mail was rated is gone from this part.
    assert!(h.query_by_label_contains("keine Rechnung erkannt").is_none());
    assert!(h.query_by_label_contains("wird als Rechnung behandelt").is_none());
    assert!(h.query_by_label_contains("Status unklar").is_none());
}

#[test]
fn the_inventory_list_has_the_five_columns_and_lets_a_price_be_corrected() {
    let mut h = harness_for(MailstashApp::default());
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
    // Dealer, article number, quantity, net price.
    assert_eq!(row.len(), 4, "{row:?}");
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
    h.run();
    h.run();
    // The status line (the bottom 40 points) names the position too; only the tab itself counts.
    let status_line = 1000.0 - 40.0;
    assert!(
        h.query_all_by_label_contains(&name)
            .all(|n| n.rect().top() >= status_line),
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
    first.folder_width = 320.0;
    first.set_layout_file(&file);
    first.save_layout();
    let mut second = MailstashApp::default();
    second.set_layout_file(&file);
    second.load_layout();
    assert!((second.split - 0.3).abs() < 1e-6 && (second.column_split - 0.65).abs() < 1e-6);
    assert!((second.folder_width - 320.0).abs() < 1e-6);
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
fn a_quantity_is_typed_and_cannot_be_dragged_with_the_mouse() {
    let mut h = harness_for(MailstashApp::default());
    h.key_press(egui::Key::I);
    h.run();
    h.state_mut().tab = Tab::Inventory;
    h.run();
    let quantities = |h: &Harness<'_, MailstashApp>| -> Vec<i64> {
        let items = &h.state().session.inventory.items;
        items.iter().map(|i| i.quantity).collect()
    };
    let before = quantities(&h);
    // The second node of that name is the field of the first row.
    let field = h.get_all_by_label("Anzahl").nth(1).expect("a field").rect().center();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(egui::Event::PointerMoved(field));
    h.event(button(field, true));
    h.run();
    let far = field + egui::vec2(200.0, 0.0);
    h.event(egui::Event::PointerMoved(far));
    h.event(button(far, false));
    h.run();
    assert_eq!(quantities(&h), before, "dragging changes nothing");

    h.get_all_by_label("Anzahl").nth(1).expect("a field").focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.event(egui::Event::Text("1x7".into()));
    h.run();
    assert!(
        quantities(&h).contains(&17),
        "only the digits count: {:?}",
        quantities(&h)
    );
}

#[test]
fn running_the_jobs_keeps_the_inventory_as_a_new_pdf_each_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = pdf_mail_app();
    app.use_pdf_folder(dir.path());
    let id = app.mails[0].id.clone();
    let count = || std::fs::read_dir(dir.path()).unwrap().count();
    let call = |app: &mut MailstashApp, name: &str, arguments: serde_json::Value| {
        app.mcp(&serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments } }));
    };
    let add = serde_json::json!({ "id": id, "description": "Schloss", "quantity": 1, "net_unit_cents": 500 });
    call(&mut app, "add_position", add);
    let mut h = harness_for(app);
    // A run needs a job: the mail goes to the other folder and back.
    for (runs, folder) in [(1, "Rechnungen offen"), (2, "Inbox")] {
        call(
            h.state_mut(),
            "set_folder",
            serde_json::json!({ "id": id, "folder": folder }),
        );
        h.state_mut().tab = Tab::Jobs;
        h.run();
        h.get_by_label("Jobs ausführen").click();
        h.run();
        // A PDF and a text file for each version.
        assert_eq!(count(), 2 * runs, "{}", h.state().message);
    }
    h.state_mut().tab = Tab::Inventory;
    h.run();
    // Both versions stand in the side bar, which opens them.
    h.get_by_label("Gespeicherte Versionen");
    h.state_mut().use_file_opener(|path| {
        assert!(path.is_absolute() && path.exists());
        Ok(())
    });
    // Saving by hand makes one more version, again as both files.
    h.get_by_label("Speichern").click();
    h.run();
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        6,
        "{}",
        h.state().message
    );
    // Every file has its button, named by the day and time it was written.
    let labels: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let stem = name.strip_prefix("Inventar_").unwrap().strip_suffix(".pdf")?;
            let (day, time) = (&stem[..10], &stem[11..19]);
            let day = format!("{}.{}.{}", &day[8..], &day[5..7], &day[..4]);
            let number = stem[19..].replace('_', " · ");
            Some(format!("{day} {}{number}", time.replace('-', ":")))
        })
        .collect();
    for label in &labels {
        for kind in ["PDF", ".txt"] {
            h.get_by_label(&format!("{kind} öffnen: {label}")).click();
            h.run();
        }
    }
    assert!(!h.state().message.contains("nicht geöffnet"), "{}", h.state().message);
}

/// The text fields of the open form, from the top down: description, article, quantity, price.
fn form_fields<'a>(h: &'a Harness<'_, MailstashApp>) -> Vec<egui_kittest::Node<'a>> {
    let mut fields: Vec<_> = h.get_all_by_role(egui::accesskit::Role::TextInput).collect();
    fields.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    let skip = fields.len().saturating_sub(4);
    fields.split_off(skip)
}

#[test]
fn a_position_can_be_added_by_hand_beside_the_mail() {
    use egui_kittest::kittest::NodeT;
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    assert_eq!(h.state().session.inventory.items.len(), 2);
    h.get_by_label("+ Position hinzufügen").click();
    h.run();
    // Nothing is complete yet: the button waits.
    assert!(h.get_by_label("Hinzufügen").accesskit_node().is_disabled());
    form_fields(&h)[0].click();
    h.run();
    form_fields(&h)[0].type_text("Versandkosten");
    h.run();
    form_fields(&h)[3].click();
    h.run();
    form_fields(&h)[3].type_text("12,50");
    h.run();
    h.get_by_label("Hinzufügen").click();
    h.run();
    let items = &h.state().session.inventory.items;
    assert_eq!(items.len(), 3);
    let added = items
        .iter()
        .find(|i| i.description == "Versandkosten")
        .expect("the new position");
    assert_eq!(
        (added.quantity, added.net_unit_cents, added.net_total_cents),
        (1, 1_250, 1_250)
    );
    h.get_by_label("3 Position(en)");
    // The form closes again, and the step can be undone.
    h.get_by_label("+ Position hinzufügen");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(h.state().session.inventory.items.len(), 2);
}

#[test]
fn the_positions_are_greyed_out_and_cannot_be_added_to_until_the_mail_is_on_the_list() {
    use egui_kittest::kittest::NodeT;
    let mut h = harness();
    h.run();
    assert!(h.state().session.inventory.items.is_empty());
    // The button is there, but cannot be used.
    let add = h.get_by_label("+ Position hinzufügen");
    assert!(add.accesskit_node().is_disabled());
    add.click();
    h.run();
    assert!(h.query_by_label("Hinzufügen").is_none(), "the form does not open");
    // With the tag the area is live.
    h.key_press(egui::Key::I);
    h.run();
    assert!(!h.get_by_label("+ Position hinzufügen").accesskit_node().is_disabled());
    // Without it again, it is greyed out again.
    h.key_press(egui::Key::I);
    h.run();
    assert!(h.get_by_label("+ Position hinzufügen").accesskit_node().is_disabled());
}

#[test]
fn removing_a_position_of_ones_own_from_the_list_takes_it_out_of_the_mail_view_too() {
    let mut h = harness();
    h.key_press(egui::Key::I);
    h.run();
    h.get_by_label("+ Position hinzufügen").click();
    h.run();
    form_fields(&h)[0].click();
    h.run();
    form_fields(&h)[0].type_text("Versandkosten");
    h.run();
    form_fields(&h)[3].click();
    h.run();
    form_fields(&h)[3].type_text("12,50");
    h.run();
    h.get_by_label("Hinzufügen").click();
    h.run();
    h.get_by_label("3 Position(en)");
    // In the list the last row is the one added by hand.
    h.state_mut().tab = Tab::Inventory;
    h.run();
    h.get_all_by_label("Entfernen").last().expect("a remove button").click();
    h.run();
    h.state_mut().tab = Tab::Mailbox;
    h.run();
    assert_eq!(h.state().session.inventory.items.len(), 2);
    assert!(h.state().session.inventory.items.iter().all(|i| !i.skipped));
    h.get_by_label("2 Position(en)");
    assert!(h.query_by_label_contains("Versandkosten").is_none());
}
