//! GitHub release lists: parsing, choosing the newest offer and finding the right payload.

use semver::Version;
use serde::Deserialize;

use crate::Error;

/// One file attached to a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

/// A published, final release with a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub notes: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
}

/// Reads GitHub's release list. Drafts, pre-releases and tags that are not versions are dropped.
pub fn parse_releases(json: &[u8]) -> Result<Vec<Release>, Error> {
    let raw: Vec<RawRelease> = serde_json::from_slice(json).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(raw
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = Version::parse(r.tag_name.trim_start_matches('v')).ok()?;
            // A version with a pre-release part is a pre-release even if GitHub's flag is unset.
            if !version.pre.is_empty() {
                return None;
            }
            let assets = r
                .assets
                .into_iter()
                .map(|a| Asset {
                    name: a.name,
                    url: a.browser_download_url,
                })
                .collect();
            Some(Release {
                version,
                notes: r.body.unwrap_or_default(),
                assets,
            })
        })
        .collect())
}

/// The running version from its `Cargo.toml` string. An unreadable one counts as `0.0.0`, which
/// only ever makes an update more likely to be offered, never less.
pub fn parse_current(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|_| Version::new(0, 0, 0))
}

/// The highest release that is strictly newer than `current`. Never a downgrade.
pub fn latest_newer<'a>(releases: &'a [Release], current: &Version) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// Operating systems the updater ships payloads for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    Linux,
}

/// CPU architectures the updater ships payloads for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
}

/// An operating system and architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    pub os: Os,
    pub arch: Arch,
}

impl Platform {
    /// The platform this build runs on, or `None` where no payload is published.
    pub fn current() -> Option<Self> {
        let os = if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            return None;
        };
        let arch = if cfg!(target_arch = "x86_64") {
            Arch::X64
        } else if cfg!(target_arch = "aarch64") {
            Arch::Arm64
        } else {
            return None;
        };
        Some(Self { os, arch })
    }

    fn tokens(self) -> (&'static str, &'static str) {
        let os = match self.os {
            Os::Windows => "windows",
            Os::MacOs => "macos",
            Os::Linux => "linux",
        };
        let arch = match self.arch {
            Arch::X64 => "x64",
            Arch::Arm64 => "arm64",
        };
        (os, arch)
    }
}

/// The file name of the update payload (a gzip of the program) for `platform`:
/// `<app>-<version>-<os>-<arch>.gz`. Its signature is `<name>.sig`.
pub fn payload_name(app_id: &str, version: &Version, platform: Platform) -> String {
    let (os, arch) = platform.tokens();
    format!("{app_id}-{version}-{os}-{arch}.gz")
}

/// The payload and its signature in `release`, matched by exact name.
pub fn pick<'a>(release: &'a Release, app_id: &str, platform: Platform) -> Option<(&'a Asset, &'a Asset)> {
    let name = payload_name(app_id, &release.version, platform);
    let sig = format!("{name}.sig");
    let find = |wanted: &str| release.assets.iter().find(|a| a.name == wanted);
    Some((find(&name)?, find(&sig)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: Platform = Platform {
        os: Os::Windows,
        arch: Arch::X64,
    };

    fn json(tags: &[(&str, bool, bool)]) -> Vec<u8> {
        let items: Vec<String> = tags
            .iter()
            .map(|(tag, draft, pre)| {
                format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{pre},"assets":[]}}"#)
            })
            .collect();
        format!("[{}]", items.join(",")).into_bytes()
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_newest_final_release_is_offered_when_it_is_newer() {
        let list = parse_releases(&json(&[
            ("v0.2.0", false, false),
            ("v0.3.0", false, false),
            ("v0.1.0", false, false),
        ]))
        .unwrap();
        assert_eq!(latest_newer(&list, &v("0.1.0")).unwrap().version, v("0.3.0"));
    }

    #[test]
    fn nothing_is_offered_for_the_same_or_an_older_version() {
        let list = parse_releases(&json(&[("v0.2.0", false, false)])).unwrap();
        assert!(latest_newer(&list, &v("0.2.0")).is_none());
        assert!(latest_newer(&list, &v("0.9.0")).is_none());
    }

    #[test]
    fn drafts_pre_releases_and_odd_tags_are_never_offered() {
        let list = parse_releases(&json(&[
            ("v9.0.0", true, false),
            ("v8.0.0", false, true),
            ("v7.0.0-rc.1", false, false),
            ("nightly", false, false),
        ]))
        .unwrap();
        assert!(list.is_empty());
    }

    #[test]
    fn a_damaged_release_list_is_an_error() {
        assert!(parse_releases(b"<html>rate limited</html>").is_err());
    }

    #[test]
    fn the_payload_is_found_only_with_its_signature_and_exact_name() {
        let release = |names: &[&str]| Release {
            version: v("1.2.3"),
            notes: String::new(),
            assets: names
                .iter()
                .map(|n| Asset {
                    name: (*n).into(),
                    url: format!("https://x/{n}"),
                })
                .collect(),
        };
        let name = payload_name("mailstash", &v("1.2.3"), WIN);
        let both = release(&[&name, &format!("{name}.sig")]);
        assert!(pick(&both, "mailstash", WIN).is_some());
        assert!(
            pick(&release(&[&name]), "mailstash", WIN).is_none(),
            "no signature, no update"
        );
        let other = Platform {
            os: Os::Linux,
            arch: Arch::X64,
        };
        assert!(
            pick(&both, "mailstash", other).is_none(),
            "another platform's payload is not ours"
        );
        assert!(pick(&both, "otherapp", WIN).is_none());
    }
}
