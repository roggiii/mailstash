//! "Einstellungen → Debug": helpers for trying the program out. Not part of release builds.

use std::time::Duration;

use mailstash_update::http::{Http, Progress};
use mailstash_update::{Error, Platform, release};

use crate::*;

/// The invented version that is offered.
const VERSION: &str = "9.9.9";
/// The size the invented download claims to have.
const SIZE: u64 = 14_000_000;

/// A GitHub that offers [`VERSION`] without any network. Its signature is not valid, so the
/// download is refused at the end and nothing is ever installed.
struct FakeReleases;

impl Http for FakeReleases {
    fn get(&self, url: &str, _max_bytes: u64) -> Result<Vec<u8>, Error> {
        if !url.starts_with("https://api.github.com/") {
            return Ok(Vec::new());
        }
        let platform = Platform::current().ok_or_else(|| Error::Network("unbekanntes System".into()))?;
        let name = release::payload_name("mailstash", &release::parse_current(VERSION), platform);
        let asset = |name: &str| {
            let url = format!("https://github.com/debug/mailstash/releases/download/v{VERSION}/{name}");
            serde_json::json!({ "name": name, "browser_download_url": url })
        };
        let assets = [asset(&name), asset(&format!("{name}.sig"))];
        let list = serde_json::json!([{ "tag_name": format!("v{VERSION}"), "assets": assets }]);
        Ok(list.to_string().into_bytes())
    }

    fn get_with_progress(&self, _url: &str, _max_bytes: u64, progress: &mut Progress<'_>) -> Result<Vec<u8>, Error> {
        for step in 1..=100 {
            std::thread::sleep(Duration::from_millis(80));
            progress(SIZE * step / 100, Some(SIZE));
        }
        std::thread::sleep(Duration::from_millis(1200));
        Ok(Vec::new())
    }
}

impl MailstashApp {
    pub(crate) fn show_debug_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Debug", |ui| {
            ui.set_width(MENU_WIDTH);
            if ui.button("Demo-Postfach laden").clicked() {
                self.load_demo();
                ui.close();
            }
            let hint = "Zeigt das Update-Fenster mit erfundener Version, ohne Netz. Am Ende kommt absichtlich \
                        eine Fehlermeldung, installiert wird nichts. Gilt bis zum Neustart.";
            if ui.button("Update simulieren").on_hover_text(hint).clicked() {
                self.simulate_update(ui.ctx());
                ui.close();
            }
        });
    }

    fn simulate_update(&mut self, ctx: &egui::Context) {
        let config = Config {
            repo: "debug/mailstash",
            app_id: "mailstash",
            public_key: [1; 32],
            current: release::parse_current(mailstash_core::version()),
        };
        let ctx = ctx.clone();
        self.updater = Updater::new(config, Arc::new(FakeReleases)).with_wake(move || ctx.request_repaint());
        self.update_popup = UpdatePopup::default();
        self.updater.check();
    }
}
