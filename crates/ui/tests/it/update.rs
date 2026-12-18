use std::sync::Arc;
use std::time::{Duration, Instant};

use mailstash_update::http::Http;
use mailstash_update::{Config, Error, Status, Updater};

use super::*;

/// A GitHub that knows of version 9.9.9 and has no files for it.
struct Releases;

impl Http for Releases {
    fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, Error> {
        if url.starts_with("https://api.github.com/") {
            return Ok(br#"[{"tag_name":"v9.9.9","assets":[]}]"#.to_vec());
        }
        Err(Error::Network("no such file".into()))
    }
}

/// The app after the check at start has found a newer version.
fn with_update() -> Harness<'static, MailstashApp> {
    let config = Config {
        repo: "me/mailstash",
        app_id: "mailstash",
        public_key: [1; 32],
        current: mailstash_update::release::parse_current("0.1.0"),
    };
    let mut updater = Updater::new(config, Arc::new(Releases));
    updater.check();
    let deadline = Instant::now() + Duration::from_secs(5);
    while matches!(updater.poll(), Status::Checking) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut app = MailstashApp::default();
    app.updater = updater;
    let mut h = harness_for(app);
    h.run();
    h
}

#[test]
fn a_found_update_opens_a_window_that_later_closes() {
    let mut h = with_update();
    h.get_by_label("Update verfügbar");
    h.get_by_label("Aktualisieren und neu starten");
    h.get_by_label("Später").click();
    h.run();
    assert!(h.query_by_label("Update verfügbar").is_none());
    // The button in the status line brings it back.
    h.get_by_label("Update auf 9.9.9").click();
    h.run();
    h.get_by_label("Update verfügbar");
}

#[test]
fn a_failed_update_is_told_in_the_window() {
    let mut h = with_update();
    h.get_by_label("Aktualisieren und neu starten").click();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        h.step();
        if h.query_by_label("Erneut versuchen").is_some() || Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.get_by_label("Erneut versuchen");
}

#[test]
fn the_debug_menu_can_simulate_an_update() {
    let mut h = harness();
    h.run();
    h.get_by_label("Einstellungen").click();
    h.run();
    h.get_by_label_contains("Debug").click();
    h.run();
    h.get_by_label("Update simulieren").click();
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.query_by_label("Aktualisieren und neu starten").is_none() && Instant::now() < deadline {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.get_by_label("Update verfügbar");
}
