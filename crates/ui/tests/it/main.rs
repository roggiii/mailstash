//! Integration tests: the real UI code, drawn headless by `egui_kittest`.

// The submodules are parts of this module, split off for size: they share its imports.
#![allow(clippy::wildcard_imports)]

mod actions;
mod connection;
mod inventory;
mod jobs_rules_log;
mod mailbox;
mod mcp;
mod menus;
mod pdf;
mod update;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use mailstash_core::session::Action;
use mailstash_ui::{MailstashApp, Tab};

/// A window as large as the real one, so every button is inside the visible area.
fn harness_for(app: MailstashApp) -> Harness<'static, MailstashApp> {
    Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .build_ui_state(|ui, app: &mut MailstashApp| app.show(ui), app)
}

/// Plans the move of the selected mail, as dragging it onto a folder does.
fn plan_move(h: &mut Harness<'_, MailstashApp>) {
    let app = h.state_mut();
    let mail = app.mails[app.selected].clone();
    app.session
        .act(&mail, Action::MoveTo("Rechnungen offen".into()))
        .expect("the move is planned");
    h.run();
}

fn harness() -> Harness<'static, MailstashApp> {
    harness_for(MailstashApp::default())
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
    app.reload();
    app
}
