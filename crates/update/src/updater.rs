//! The update flow for a UI: check, download and verify in the background, then swap and restart.
//!
//! The UI calls [`Updater::poll`] every frame and reads [`Updater::status`]; the network work runs
//! on its own threads and never blocks drawing.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use semver::Version;

use crate::http::{Http, Progress};
use crate::release::{self, Platform, Release};
use crate::{Error, apply, verify};

const MAX_LIST: u64 = 4 * 1024 * 1024;
const MAX_PAYLOAD: u64 = 300 * 1024 * 1024;
const MAX_UNPACKED: u64 = 600 * 1024 * 1024;
const MAX_SIGNATURE: u64 = 4 * 1024;

/// What the updater needs to know about the app.
#[derive(Clone)]
pub struct Config {
    /// GitHub `owner/name`; releases are fetched from here and nowhere else.
    pub repo: &'static str,
    /// Prefix of the payload names (`mailstash`).
    pub app_id: &'static str,
    /// Ed25519 public key that update payloads must be signed with. All zeros means "not set up":
    /// the updater then offers nothing.
    pub public_key: [u8; 32],
    /// The running version.
    pub current: Version,
}

impl Config {
    fn is_configured(&self) -> bool {
        self.public_key != [0; 32] && !self.repo.starts_with("owner/")
    }
}

/// Where the flow stands, for the UI to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    /// A newer version exists and can be installed.
    Available {
        version: String,
        notes: String,
    },
    /// Downloading and verifying the payload.
    Downloading {
        version: String,
        /// Bytes of the payload that have arrived.
        done: u64,
        /// The payload's size, once the server has said it.
        total: Option<u64>,
    },
    /// Downloaded and verified; installing replaces the program.
    Ready {
        version: String,
    },
    /// The update was installed; the app should restart.
    Restarting,
    Failed(String),
    /// Updates are not set up in this build (no key or repository), or not published for this platform.
    Unavailable(String),
}

/// A verified, unpacked update.
struct Verified {
    version: Version,
    program: Vec<u8>,
}

enum Message {
    Checked(Result<Option<Release>, Error>),
    Progress(u64, Option<u64>),
    Downloaded(Result<Verified, Error>),
}

/// Asks GitHub for the newest release that is newer than the running version.
pub fn check(http: &dyn Http, config: &Config) -> Result<Option<Release>, Error> {
    let url = format!("https://api.github.com/repos/{}/releases?per_page=30", config.repo);
    let list = release::parse_releases(&http.get(&url, MAX_LIST)?)?;
    Ok(release::latest_newer(&list, &config.current).cloned())
}

/// Downloads `release`'s payload for `platform`, verifies its signature and unpacks it.
/// Nothing but memory is touched.
fn download(
    http: &dyn Http,
    config: &Config,
    release: &Release,
    platform: Platform,
    progress: &mut Progress<'_>,
) -> Result<Verified, Error> {
    let (payload, signature) = release::pick(release, config.app_id, platform).ok_or_else(|| {
        Error::Invalid(format!(
            "version {} has no signed update for this system",
            release.version
        ))
    })?;
    let signature = http.get(&signature.url, MAX_SIGNATURE)?;
    let data = http.get_with_progress(&payload.url, MAX_PAYLOAD, progress)?;
    verify::verify(&payload.name, &data, &signature, &config.public_key)?;
    Ok(Verified {
        version: release.version.clone(),
        program: apply::gunzip(&data, MAX_UNPACKED)?,
    })
}

/// The update flow with its worker threads.
pub struct Updater {
    config: Config,
    http: Arc<dyn Http>,
    platform: Option<Platform>,
    status: Status,
    found: Option<Release>,
    verified: Option<Verified>,
    install_when_ready: bool,
    wake: Arc<dyn Fn() + Send + Sync>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl Updater {
    /// An updater for `config`, fetching through `http`.
    pub fn new(config: Config, http: Arc<dyn Http>) -> Self {
        let (tx, rx) = channel();
        let platform = Platform::current();
        let status = if !config.is_configured() {
            Status::Unavailable("updates are not set up in this build".into())
        } else if platform.is_none() {
            Status::Unavailable("no updates are published for this system".into())
        } else {
            Status::Idle
        };
        Self {
            config,
            http,
            platform,
            status,
            found: None,
            verified: None,
            install_when_ready: false,
            wake: Arc::new(|| {}),
            tx,
            rx,
        }
    }

    /// An updater that offers nothing (tests, and builds without update settings).
    pub fn disabled() -> Self {
        let config = Config {
            repo: "owner/none",
            app_id: "app",
            public_key: [0; 32],
            current: Version::new(0, 0, 0),
        };
        Self::new(config, Arc::new(NoHttp))
    }

    /// Called from a worker thread when it has a result, so the UI redraws (`ctx.request_repaint`).
    pub fn with_wake(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Arc::new(wake);
        self
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Looks for a newer version in the background. Does nothing while busy or unavailable.
    pub fn check(&mut self) {
        if matches!(
            self.status,
            Status::Unavailable(_) | Status::Checking | Status::Downloading { .. } | Status::Restarting
        ) {
            return;
        }
        self.status = Status::Checking;
        let (http, config, tx, wake) = (
            self.http.clone(),
            self.config.clone(),
            self.tx.clone(),
            self.wake.clone(),
        );
        std::thread::spawn(move || {
            let _ = tx.send(Message::Checked(check(http.as_ref(), &config)));
            wake();
        });
    }

    /// Downloads and verifies the offered update in the background; with `then_install`, installs
    /// it as soon as it is verified (the call for a one-click update). Can be called again after a
    /// failed download or installation.
    pub fn download(&mut self, then_install: bool) {
        let (Some(release), Some(platform)) = (self.found.clone(), self.platform) else {
            return;
        };
        if !matches!(self.status, Status::Available { .. } | Status::Failed(_)) {
            return;
        }
        self.install_when_ready = then_install;
        self.status = Status::Downloading {
            version: release.version.to_string(),
            done: 0,
            total: None,
        };
        let (http, config, tx, wake) = (
            self.http.clone(),
            self.config.clone(),
            self.tx.clone(),
            self.wake.clone(),
        );
        std::thread::spawn(move || {
            let mut progress = |done, total| {
                let _ = tx.send(Message::Progress(done, total));
                wake();
            };
            let result = download(http.as_ref(), &config, &release, platform, &mut progress);
            let _ = tx.send(Message::Downloaded(result));
            wake();
        });
    }

    /// The running download is still finished, but no longer installed by itself.
    pub fn postpone_install(&mut self) {
        self.install_when_ready = false;
    }

    /// Takes in what the worker threads have finished. Call once per frame.
    pub fn poll(&mut self) -> &Status {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Checked(Ok(Some(release))) => {
                    self.status = Status::Available {
                        version: release.version.to_string(),
                        notes: release.notes.clone(),
                    };
                    self.found = Some(release);
                }
                Message::Checked(Ok(None)) => self.status = Status::UpToDate,
                Message::Checked(Err(e)) => self.status = Status::Failed(e.to_string()),
                Message::Progress(now, size) => {
                    if let Status::Downloading { done, total, .. } = &mut self.status {
                        (*done, *total) = (now, size);
                    }
                }
                Message::Downloaded(Ok(verified)) => {
                    self.status = Status::Ready {
                        version: verified.version.to_string(),
                    };
                    self.verified = Some(verified);
                    if std::mem::take(&mut self.install_when_ready) {
                        self.install_and_restart();
                    }
                }
                Message::Downloaded(Err(e)) => self.status = Status::Failed(e.to_string()),
            }
        }
        &self.status
    }

    /// Replaces the running program with the verified update and starts it. On success the status
    /// is [`Status::Restarting`] and the caller must close the app; on failure the old program is
    /// still in place.
    pub fn install_and_restart(&mut self) {
        let Some(verified) = self.verified.take() else { return };
        let result = std::env::current_exe()
            .map_err(|e| Error::Install(e.to_string()))
            .and_then(|exe| apply::swap_executable(&exe, &verified.program).and_then(|()| apply::relaunch(&exe)));
        self.status = match result {
            Ok(()) => Status::Restarting,
            Err(e) => Status::Failed(e.to_string()),
        };
    }
}

struct NoHttp;

impl Http for NoHttp {
    fn get(&self, url: &str, _max_bytes: u64) -> Result<Vec<u8>, Error> {
        Err(Error::Blocked(url.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Write;
    use std::time::{Duration, Instant};

    use base64::Engine;
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;
    use crate::release::{Arch, Os, payload_name};

    const WIN: Platform = Platform {
        os: Os::Windows,
        arch: Arch::X64,
    };

    struct Fake(HashMap<String, Vec<u8>>);

    impl Http for Fake {
        fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, Error> {
            self.0
                .get(url)
                .cloned()
                .ok_or_else(|| Error::Network(format!("no such file: {url}")))
        }
    }

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[5; 32])
    }

    fn config(current: &str) -> Config {
        Config {
            repo: "me/mailstash",
            app_id: "mailstash",
            public_key: key().verifying_key().to_bytes(),
            current: Version::parse(current).unwrap(),
        }
    }

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    /// A GitHub with release 1.1.0 holding a payload signed by `signer`.
    fn github(signer: &SigningKey, program: &[u8]) -> (Fake, Release) {
        let version = Version::parse("1.1.0").unwrap();
        let name = payload_name("mailstash", &version, WIN);
        let data = gz(program);
        let sig = base64::engine::general_purpose::STANDARD
            .encode(signer.sign(&verify::signed_message(&name, &data)).to_bytes());
        let base = "https://github.com/me/mailstash/releases/download/v1.1.0";
        let list = format!(
            r#"[{{"tag_name":"v1.1.0","assets":[{{"name":"{name}","browser_download_url":"{base}/{name}"}},{{"name":"{name}.sig","browser_download_url":"{base}/{name}.sig"}}]}}]"#
        );
        let files = HashMap::from([
            (
                "https://api.github.com/repos/me/mailstash/releases?per_page=30".to_owned(),
                list.into_bytes(),
            ),
            (format!("{base}/{name}"), data),
            (format!("{base}/{name}.sig"), sig.into_bytes()),
        ]);
        let release = check(&Fake(files.clone()), &config("1.0.0")).unwrap().unwrap();
        (Fake(files), release)
    }

    #[test]
    fn a_newer_signed_release_is_found_downloaded_and_unpacked() {
        let (http, release) = github(&key(), b"new program");
        let verified = download(&http, &config("1.0.0"), &release, WIN, &mut |_, _| {}).unwrap();
        assert_eq!(verified.program, b"new program");
        assert!(verified.version > Version::parse("1.0.0").unwrap());
    }

    #[test]
    fn no_update_is_offered_when_already_current() {
        let (http, _) = github(&key(), b"x");
        assert!(check(&http, &config("1.1.0")).unwrap().is_none());
        assert!(check(&http, &config("2.0.0")).unwrap().is_none());
    }

    #[test]
    fn a_payload_signed_with_a_foreign_key_is_rejected() {
        let attacker = SigningKey::from_bytes(&[9; 32]);
        let (http, release) = github(&attacker, b"malware");
        assert!(matches!(
            download(&http, &config("1.0.0"), &release, WIN, &mut |_, _| {}),
            Err(Error::BadSignature)
        ));
    }

    #[test]
    fn a_tampered_payload_is_rejected() {
        let (mut http, release) = github(&key(), b"good");
        let payload_url = release
            .assets
            .iter()
            .find(|a| !a.name.ends_with(".sig"))
            .unwrap()
            .url
            .clone();
        http.0.insert(payload_url, gz(b"evil"));
        assert!(matches!(
            download(&http, &config("1.0.0"), &release, WIN, &mut |_, _| {}),
            Err(Error::BadSignature)
        ));
    }

    #[test]
    fn a_release_without_a_signature_is_not_installable() {
        let (mut http, mut release) = github(&key(), b"x");
        release.assets.retain(|a| !a.name.ends_with(".sig"));
        http.0.retain(|url, _| !url.ends_with(".sig"));
        assert!(download(&http, &config("1.0.0"), &release, WIN, &mut |_, _| {}).is_err());
    }

    #[test]
    fn an_updater_without_a_key_or_repository_offers_nothing() {
        let mut updater = Updater::disabled();
        updater.check();
        assert!(matches!(updater.poll(), Status::Unavailable(_)));
        let mut unset = config("1.0.0");
        unset.public_key = [0; 32];
        assert!(matches!(
            Updater::new(unset, Arc::new(NoHttp)).status(),
            Status::Unavailable(_)
        ));
    }

    #[test]
    fn the_background_check_reaches_available_without_blocking_the_caller() {
        let (http, _) = github(&key(), b"x");
        let mut updater = Updater::new(config("1.0.0"), Arc::new(http));
        if updater.status() == &Status::Idle {
            updater.check();
            assert_eq!(updater.status(), &Status::Checking);
            let deadline = Instant::now() + Duration::from_secs(5);
            while matches!(updater.poll(), Status::Checking) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                matches!(updater.status(), Status::Available { .. }),
                "{:?}",
                updater.status()
            );
        }
    }
}
