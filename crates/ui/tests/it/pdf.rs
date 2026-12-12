use super::*;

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
