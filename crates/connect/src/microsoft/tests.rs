//! The whole sign-in against an invented server; the "browser" calls the local listener.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use super::loopback::decode;
use super::*;

const TENANT: &str = "11111111-1111-1111-1111-111111111111";
const CLIENT: &str = "22222222-2222-2222-2222-222222222222";

#[derive(Clone)]
struct FakeWeb {
    requests: Arc<Mutex<Vec<String>>>,
    inbox: (u16, &'static str),
    scope: &'static str,
}

impl FakeWeb {
    fn new() -> Self {
        Self {
            requests: Arc::default(),
            inbox: (200, r#"{"totalItemCount":12,"unreadItemCount":3}"#),
            scope: "profile openid https://graph.microsoft.com/User.Read Mail.Read.Shared Mail.Send Mail.Send.Shared",
        }
    }
}

impl Web for FakeWeb {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Answer {
        if form.iter().any(|(k, v)| *k == "grant_type" && *v == "refresh_token") {
            return Ok((200, r#"{"access_token":"t2","scope":""}"#.into()));
        }
        assert!(form.iter().any(|(k, v)| *k == "code" && *v == "a code"));
        assert!(!form.iter().any(|(k, _)| *k == "client_secret"));
        self.requests.lock().unwrap().push(format!("POST {url}"));
        let body = format!(
            r#"{{"access_token":"t","id_token":"i","refresh_token":"r","scope":"{}"}}"#,
            self.scope
        );
        Ok((200, body))
    }

    fn get(&self, url: &str, token: &str) -> Answer {
        assert_eq!(token, "t");
        self.requests.lock().unwrap().push(format!("GET {url}"));
        if url.contains("/me?") {
            return Ok((200, r#"{"userPrincipalName":"person@example.invalid"}"#.into()));
        }
        Ok((self.inbox.0, self.inbox.1.into()))
    }

    fn post_json(&self, url: &str, _token: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        self.requests.lock().unwrap().push(format!("MOVE {url} {body}"));
        if url.ends_with("/createForward") {
            let draft =
                r#"{"id":"d","body":{"contentType":"html","content":"<html><body class=x><p>alt</p></body></html>"}}"#;
            return Ok((201, draft.as_bytes().to_vec()));
        }
        let status = if url.ends_with("/send") { 202 } else { 201 };
        Ok((status, Vec::new()))
    }

    fn patch_json(&self, url: &str, _token: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        self.requests.lock().unwrap().push(format!("PATCH {url} {body}"));
        Ok((200, Vec::new()))
    }

    fn get_bytes(&self, url: &str, token: &str) -> Result<(u16, Vec<u8>), String> {
        self.requests.lock().unwrap().push(format!("GET {url}"));
        // The first token has run out by the time mails are fetched.
        if token == "t" {
            return Ok((401, Vec::new()));
        }
        let folders = |list: &str| Ok((200, list.as_bytes().to_vec()));
        if url.ends_with("/mailFolders/inbox?$select=id") {
            return folders(r#"{"id":"in"}"#);
        }
        if url.contains("/childFolders?") {
            return folders(r#"{"value":[{"id":"c","displayName":"A/B","childFolderCount":0}]}"#);
        }
        if url.contains("/mailFolders?") {
            return folders(concat!(
                r#"{"value":[{"id":"x","displayName":"Archiv","childFolderCount":0},"#,
                r#"{"id":"in","displayName":"Posteingang","childFolderCount":1}]}"#
            ));
        }
        let body = if url.ends_with("/$value") {
            b"Subject: x\r\n\r\ntext".to_vec()
        } else {
            br#"{"value":[{"id":"new"},{"id":"old"}]}"#.to_vec()
        };
        Ok((200, body))
    }
}

fn values() -> Values {
    [
        ("tenant", TENANT),
        ("client", CLIENT),
        ("mailbox", "rechnung@example.invalid"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .into()
}

/// Calls the redirect address as a browser would, with `answer` in front of the state.
fn browser(url: &str, answer: &str) {
    let param = |name: &str| {
        let (_, rest) = url.split_once(&format!("{name}=")).unwrap();
        decode(rest.split('&').next().unwrap())
    };
    let port: u16 = param("redirect_uri").rsplit(':').next().unwrap().parse().unwrap();
    let request = format!(
        "GET /?{answer}&state={} HTTP/1.1\r\nHost: localhost\r\n\r\n",
        param("state")
    );
    std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut page = String::new();
        let _ = stream.read_to_string(&mut page);
    });
}

fn run(web: FakeWeb, values: &Values, answer: &'static str) -> Result<Report, String> {
    run_as(Microsoft::with_web(Arc::new(web)), values, answer)
}

fn run_as(microsoft: Microsoft, values: &Values, answer: &'static str) -> Result<Report, String> {
    let cancel = AtomicBool::new(false);
    let open = |url: &str| browser(url, answer);
    microsoft.test(
        values,
        &TestRun {
            open_browser: &open,
            cancel: &cancel,
        },
    )
}

fn check<'a>(report: &'a Report, right: &str) -> &'a Check {
    report.checks.iter().find(|c| c.right == right).unwrap()
}

#[test]
fn every_right_is_reported_and_only_reading_happens() {
    let web = FakeWeb::new();
    let report = run(web.clone(), &values(), "code=a%20code").unwrap();
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.lines, ["Angemeldet als person@example.invalid"]);
    assert_eq!(report.checks.len(), RIGHTS.len());
    assert_eq!(check(&report, "Mail.Read.Shared").verdict, Verdict::Ok);
    assert_eq!(check(&report, "Mail.ReadWrite.Shared").verdict, Verdict::Later);
    let requests = web.requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.starts_with("POST")).count(), 1);
    assert!(requests[2].starts_with(&format!(
        "GET {GRAPH}/users/rechnung%40example.invalid/mailFolders/inbox"
    )));
}

#[test]
fn a_missing_right_is_named_without_trying_it() {
    let mut web = FakeWeb::new();
    web.scope = "profile User.Read";
    let report = run(web.clone(), &values(), "code=a%20code").unwrap();
    assert_eq!(check(&report, "Mail.Read.Shared").note, "Fehlt");
    assert_eq!(check(&report, "Mail.Send").note, "Fehlt");
    assert_eq!(check(&report, "Mail.Send.Shared").note, "Fehlt");
    assert!(!web.requests.lock().unwrap().iter().any(|r| r.contains("mailFolders")));
}

#[test]
fn a_mailbox_without_access_is_explained() {
    let mut web = FakeWeb::new();
    web.inbox = (403, r#"{"error":{"code":"ErrorAccessDenied"}}"#);
    let report = run(web, &values(), "code=a%20code").unwrap();
    let read = check(&report, "Mail.Read.Shared");
    assert_eq!(read.verdict, Verdict::Failed);
    assert!(
        read.note.contains("Vollzugriff") && read.note.contains("ErrorAccessDenied"),
        "{read:?}"
    );
}

#[test]
fn a_refused_sign_in_sends_nothing() {
    let web = FakeWeb::new();
    let answer = "error=access_denied&error_description=AADSTS65001%3A+no+consent";
    let error = run(web.clone(), &values(), answer).unwrap_err();
    assert!(error.contains("Zustimmung"), "{error}");
    assert!(web.requests.lock().unwrap().is_empty());
}

#[test]
fn wrong_values_are_refused_before_the_browser_opens() {
    for (key, value) in [("tenant", "firma"), ("client", ""), ("mailbox", "rechnung")] {
        let mut values = values();
        values.insert(key.into(), value.into());
        let cancel = AtomicBool::new(false);
        let open = |_: &str| panic!("no browser for {key}");
        let run = TestRun {
            open_browser: &open,
            cancel: &cancel,
        };
        assert!(
            Microsoft::with_web(Arc::new(FakeWeb::new()))
                .test(&values, &run)
                .is_err()
        );
    }
}

#[test]
fn a_forward_is_made_by_the_server_gets_the_words_on_top_and_is_sent() {
    let web = FakeWeb::new();
    let cancel = AtomicBool::new(false);
    let open = |url: &str| browser(url, "code=a%20code");
    let run = TestRun {
        open_browser: &open,
        cancel: &cancel,
    };
    let mut inbox = Microsoft::with_web(Arc::new(web.clone()))
        .open(&values(), &run, None)
        .unwrap();
    inbox
        .forward("new", "buha@example.invalid", "Beleg", "Hallo <du>\nbitte buchen")
        .unwrap();
    let requests = web.requests.lock().unwrap();
    let sent: Vec<&String> = requests
        .iter()
        .filter(|r| !r.starts_with("GET") && !r.contains("/token"))
        .collect();
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[0].contains("/messages/new/createForward"), "{}", sent[0]);
    assert!(sent[0].contains("buha@example.invalid") && sent[0].contains("Beleg"));
    assert!(
        sent[1].starts_with("PATCH") && sent[1].contains("/messages/d "),
        "{}",
        sent[1]
    );
    assert!(
        sent[1].contains("<body class=x><div>Hallo &lt;du&gt;<br>bitte buchen</div><br><p>alt</p>"),
        "{}",
        sent[1]
    );
    assert!(sent[2].contains("/messages/d/send"), "{}", sent[2]);
}

#[test]
fn giving_up_ends_the_wait() {
    let cancel = AtomicBool::new(true);
    let open = |_: &str| {};
    let run = TestRun {
        open_browser: &open,
        cancel: &cancel,
    };
    let result = Microsoft::with_web(Arc::new(FakeWeb::new())).test(&values(), &run);
    assert_eq!(result.unwrap_err(), "Abgebrochen");
}

#[test]
fn opening_fetches_only_the_mails_not_yet_there() {
    let web = FakeWeb::new();
    let cancel = AtomicBool::new(false);
    let open = |url: &str| browser(url, "code=a%20code");
    let run = TestRun {
        open_browser: &open,
        cancel: &cancel,
    };
    let mut inbox = Microsoft::with_web(Arc::new(web.clone()))
        .open(&values(), &run, None)
        .unwrap();
    assert_eq!(inbox.folders().unwrap(), ["Inbox", "Inbox/A-B", "Archiv"]);
    let mails = inbox.fetch(&["old".to_string()].into()).unwrap();
    inbox.move_mail("new", "Inbox/A-B").unwrap();
    assert!(inbox.move_mail("new", "Nirgends").is_err());
    let moves: Vec<String> = web
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.starts_with("MOVE"))
        .cloned()
        .collect();
    assert_eq!(
        moves,
        [format!(
            r#"MOVE {GRAPH}/users/rechnung%40example.invalid/messages/new/move {{"destinationId":"c"}}"#
        )]
    );
    assert_eq!(mails.len(), 2);
    assert!(mails[0].mime.is_some() && mails[1].mime.is_none());
    let requests = web.requests.lock().unwrap();
    assert_eq!(requests.iter().filter(|r| r.ends_with("/$value")).count(), 1);
}

#[test]
fn a_private_account_reads_its_own_mailbox() {
    let mut web = FakeWeb::new();
    web.scope = "User.Read Mail.Read Mail.Send";
    let private = Microsoft::with_web(Arc::new(web.clone())).for_private();
    let report = run_as(private, &values(), "code=a%20code").unwrap();
    assert_eq!(report.checks.len(), PRIVATE_RIGHTS.len());
    assert!(report.passed(), "{report:?}");
    let requests = web.requests.lock().unwrap();
    assert!(requests[0].contains("/consumers/oauth2/"));
    assert!(
        requests
            .iter()
            .any(|r| r.starts_with(&format!("GET {GRAPH}/me/mailFolders/inbox")))
    );
    assert!(!requests.iter().any(|r| r.contains("/users/")));
    assert!(!requests.iter().any(|r| r.contains(TENANT)));
}

#[test]
fn a_kept_sign_in_opens_without_the_browser() {
    let vault: Arc<dyn crate::Vault> = Arc::new(crate::MemoryVault::default());
    let keep = Keep {
        vault: vault.clone(),
        id: "1".into(),
    };
    let cancel = AtomicBool::new(false);
    let web = FakeWeb::new();
    let microsoft = Microsoft::with_web(Arc::new(web.clone()));
    let open = |url: &str| browser(url, "code=a%20code");
    let first = TestRun {
        open_browser: &open,
        cancel: &cancel,
    };
    microsoft.open(&values(), &first, Some(&keep)).unwrap();
    assert!(vault.load("1").unwrap().ends_with("\nr"));

    let none = |_: &str| panic!("no browser");
    let second = TestRun {
        open_browser: &none,
        cancel: &cancel,
    };
    microsoft.open(&values(), &second, Some(&keep)).unwrap();
}
