use std::io::{Read, Write};
use std::net::TcpStream;

use mailstash_ui::McpServer;
use serde_json::{Value, json};

use super::*;

fn call(app: &mut MailstashApp, name: &str, arguments: Value) -> (String, bool) {
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
    let answer = app.mcp(&message).expect("a request is answered");
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    (text.to_string(), result["isError"].as_bool().unwrap_or(true))
}

#[test]
fn an_ai_can_find_prepare_and_point_but_not_run_the_jobs() {
    let mut app = MailstashApp::default();
    let listed = app
        .mcp(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .unwrap();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(
        names.contains(&"blink") && !names.iter().any(|n| n.contains("run")),
        "{names:?}"
    );
    assert!(
        app.mcp(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );

    let (mails, failed) = call(&mut app, "list_mails", json!({ "folder": "Inbox" }));
    assert!(!failed && mails.contains("RE-2026-0815"), "{mails}");

    let (_, failed) = call(&mut app, "set_folder", json!({ "id": "1", "folder": "Sonstiges" }));
    assert!(!failed);
    let (_, failed) = call(
        &mut app,
        "set_action",
        json!({ "id": "1", "action": "Inventarisieren" }),
    );
    assert!(!failed);
    assert_eq!(app.session.planned_folder("1").as_deref(), Some("Sonstiges"));
    // Only prepared: the mail has not moved.
    assert!(app.mails.iter().any(|m| m.id == "1"));
    assert!(app.session.log.iter().any(|e| e.note.starts_with("KI: ")));

    let (_, failed) = call(&mut app, "set_folder", json!({ "id": "1", "folder": "Gibt es nicht" }));
    assert!(failed);
    let (_, failed) = call(&mut app, "run_jobs", json!({}));
    assert!(failed);
}

#[test]
fn blinking_marks_the_mails_for_as_long_as_asked() {
    let mut h = harness();
    let (answer, failed) = call(h.state_mut(), "blink", json!({ "ids": ["2"], "seconds": 10 }));
    assert!(!failed, "{answer}");
    h.step();
    h.step();
    assert_eq!(h.state().flash.as_ref().map(|(ids, _)| ids.len()), Some(1));
    // Longer than the program's own blinking of two seconds.
    h.run_steps(20);
    assert!(h.state().flash.is_some());
}

fn post(port: u16, headers: &str) -> String {
    let body = json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }).to_string();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

#[test]
fn the_server_answers_only_who_has_the_key_and_is_not_a_web_page() {
    let key = "k".repeat(40);
    let server = McpServer::start(0, key.clone(), || {}).unwrap();
    let port = server.port();
    let mut app = MailstashApp::default();
    app.use_mcp_server(server);

    assert!(post(port, "").starts_with("HTTP/1.1 401"));
    let authorized = format!("Authorization: Bearer {key}\r\n");
    let page = format!("{authorized}Origin: http://evil.example\r\n");
    assert!(post(port, &page).starts_with("HTTP/1.1 403"));

    let client = std::thread::spawn(move || post(port, &authorized));
    while !client.is_finished() {
        app.serve_mcp();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let answer = client.join().unwrap();
    assert!(
        answer.starts_with("HTTP/1.1 200") && answer.contains("\"id\":7"),
        "{answer}"
    );
}

#[test]
fn an_ai_can_choose_the_attachment_shown_and_open_a_pdf_outside() {
    let mut app = pdf_mail_app();
    app.use_file_opener(|_| Ok(()));
    let mail = app.mails[0].clone();
    let name = mail.attachments.iter().find(|a| a.data.is_some()).unwrap().name.clone();
    let (answer, failed) = call(&mut app, "open_pdf", json!({ "id": mail.id, "attachment": name }));
    assert!(!failed && answer.contains(".pdf"), "{answer}");
    let (answer, failed) = call(&mut app, "show_mail", json!({ "id": mail.id, "attachment": name }));
    assert!(!failed, "{answer}");
    let (_, failed) = call(
        &mut app,
        "open_pdf",
        json!({ "id": mail.id, "attachment": "fehlt.exe" }),
    );
    assert!(failed);
}

#[test]
fn the_button_next_to_the_pdf_opens_it_outside() {
    let mut app = pdf_mail_app();
    app.use_file_opener(|_| Ok(()));
    let mut h = harness_for(app);
    h.run();
    h.get_by_label("Extern öffnen").click();
    h.run();
    let log = &h.state().session.log;
    assert!(log.iter().any(|e| e.note.starts_with("PDF extern geöffnet")));
}

#[test]
fn the_log_over_mcp_has_the_columns_all_fields_and_filters() {
    let mut app = MailstashApp::default();
    call(&mut app, "set_folder", json!({ "id": "1", "folder": "Sonstiges" }));
    let (text, failed) = call(&mut app, "get_log", json!({ "event": "Ordner gewählt" }));
    let entries: Value = serde_json::from_str(&text).unwrap();
    assert!(!failed && entries.as_array().unwrap().len() == 1, "{text}");
    let first = &entries[0];
    assert_eq!(first["level"], "INFO");
    assert!(first["details"].as_str().unwrap().contains("Sonstiges"), "{text}");
    assert_eq!(first["entry"]["mail_id"], "1");
    let (all, _) = call(&mut app, "get_log", json!({}));
    let all: Value = serde_json::from_str(&all).unwrap();
    assert_eq!(all.as_array().unwrap().len(), app.session.log.len());
}

#[test]
fn an_ai_can_look_at_a_pdf_page_and_correct_the_inventory() {
    let mut app = pdf_mail_app();
    let id = app.mails[0].id.clone();
    let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "read_pdf_page", "arguments": { "id": id } } });
    let answer = app.mcp(&message).unwrap();
    let picture = &answer["result"]["content"][0];
    assert_eq!(picture["mimeType"], "image/png", "{answer}");
    // Every PNG starts with these bytes.
    assert!(picture["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));

    let add = json!({ "id": id, "description": "Hoftor richten", "quantity": 2, "net_unit_cents": 500 });
    let (answer, failed) = call(&mut app, "add_position", add);
    assert!(!failed, "{answer}");
    let (answer, failed) = call(
        &mut app,
        "edit_position",
        json!({ "id": id, "index": 0, "quantity": 3 }),
    );
    assert!(!failed, "{answer}");
    let item = &app.session.inventory.items[0];
    assert_eq!((item.quantity, item.net_total_cents), (3, 1500));
    assert!(app.session.log.iter().any(|e| e.note.contains("Anzahl")));
    // Both can be taken back.
    call(&mut app, "undo", json!({}));
    assert_eq!(app.session.inventory.items[0].quantity, 2);
    call(&mut app, "undo", json!({}));
    assert!(app.session.inventory.items.is_empty());
}

#[test]
fn an_ai_can_take_off_a_deleted_action_but_not_set_it() {
    let mut app = MailstashApp::default();
    app.session.tags.insert("1".into(), vec!["weg".into()]);
    let (_, failed) = call(&mut app, "set_action", json!({ "id": "2", "action": "weg" }));
    assert!(failed);
    let (answer, failed) = call(
        &mut app,
        "set_action",
        json!({ "id": "1", "action": "weg", "on": false }),
    );
    assert!(!failed, "{answer}");
    assert!(app.session.tags.get("1").is_none_or(Vec::is_empty));
    call(&mut app, "undo", json!({}));
    assert_eq!(app.session.tags["1"], ["weg"]);
}

#[test]
fn an_ai_can_correct_invoice_number_and_date_of_a_position() {
    let mut app = pdf_mail_app();
    let id = app.mails[0].id.clone();
    let add = json!({ "id": id, "description": "Schloss", "quantity": 1, "net_unit_cents": 500 });
    call(&mut app, "add_position", add);
    let edit = json!({ "id": id, "index": 0, "invoice_number": "SA-1", "date": "2026-12-07" });
    let (answer, failed) = call(&mut app, "edit_position", edit);
    assert!(!failed, "{answer}");
    let item = &app.session.inventory.items[0];
    assert_eq!(
        (item.invoice_number.as_str(), item.date.as_str()),
        ("SA-1", "2026-12-07")
    );
    let (_, failed) = call(
        &mut app,
        "edit_position",
        json!({ "id": id, "index": 0, "date": "7.12." }),
    );
    assert!(failed);
    call(&mut app, "undo", json!({}));
    assert_ne!(app.session.inventory.items[0].invoice_number, "SA-1");
}
