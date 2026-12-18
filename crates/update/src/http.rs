//! The only network code: HTTPS GETs to GitHub, with every hop checked against an allow-list.

use std::io::Read;

use crate::Error;

/// Told how many bytes have arrived, and how many there are when the server says so.
pub type Progress<'a> = dyn FnMut(u64, Option<u64>) + 'a;

/// Fetches a URL. A trait so tests run without a network.
pub trait Http: Send + Sync {
    /// The body at `url`, at most `max_bytes` long.
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, Error>;

    /// Like [`Http::get`], reporting how far the download is. By default only the end is reported.
    fn get_with_progress(&self, url: &str, max_bytes: u64, progress: &mut Progress<'_>) -> Result<Vec<u8>, Error> {
        let data = self.get(url, max_bytes)?;
        progress(data.len() as u64, Some(data.len() as u64));
        Ok(data)
    }
}

/// Whether the updater may fetch `url` for `repo` (`owner/name`): HTTPS only, no credentials or
/// port in the address, and only
/// - the release list `https://api.github.com/repos/<repo>/releases…`,
/// - downloads under `https://github.com/<repo>/releases/download/…` (no `..` in the path), and
/// - `*.githubusercontent.com`, where GitHub redirects those downloads to.
pub fn allowed(url: &str, repo: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty() || host.contains(['@', ':', '\\']) || url.contains(char::is_whitespace) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    let lower_path = path.to_ascii_lowercase();
    let traversal = lower_path
        .split('/')
        .any(|s| s == ".." || s == "%2e%2e" || s == ".%2e" || s == "%2e.");
    match host.as_str() {
        "api.github.com" => {
            path.strip_prefix("repos/")
                .is_some_and(|p| p.starts_with(&format!("{repo}/releases")))
                && !traversal
        }
        "github.com" => path.starts_with(&format!("{repo}/releases/download/")) && !traversal,
        h => h.ends_with(".githubusercontent.com") && h.len() > ".githubusercontent.com".len(),
    }
}

/// [`Http`] over `ureq` and rustls. Redirects are followed by hand, so each hop is checked.
pub struct UreqHttp {
    agent: ureq::Agent,
    repo: &'static str,
}

impl UreqHttp {
    /// A client that talks only to GitHub, for `repo`.
    pub fn new(repo: &'static str) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .build()
            .into();
        Self { agent, repo }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, Error> {
        self.get_with_progress(url, max_bytes, &mut |_, _| {})
    }

    fn get_with_progress(&self, url: &str, max_bytes: u64, progress: &mut Progress<'_>) -> Result<Vec<u8>, Error> {
        let mut url = url.to_owned();
        for _ in 0..5 {
            if !allowed(&url, self.repo) {
                return Err(Error::Blocked(url));
            }
            let response = self
                .agent
                .get(&url)
                .header("User-Agent", "mailstash-updater")
                .header("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| Error::Network(e.to_string()))?;
            let status = response.status().as_u16();
            if (300..400).contains(&status) {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| Error::Network("redirect without a location".into()))?;
                url = location.to_owned();
                continue;
            }
            if status != 200 {
                return Err(Error::Network(format!("HTTP {status}")));
            }
            let body = response.into_body();
            let total = body.content_length();
            let mut reader = body.into_with_config().limit(max_bytes).reader();
            let mut data = Vec::new();
            let mut chunk = vec![0; 64 * 1024];
            let mut reported = 0;
            loop {
                let read = reader.read(&mut chunk).map_err(|e| Error::Network(e.to_string()))?;
                if read == 0 {
                    return Ok(data);
                }
                data.extend_from_slice(&chunk[..read]);
                // Once per percent is enough: every report makes the window redraw.
                let done = data.len() as u64;
                let step = match total {
                    Some(total) if total > 0 => done.saturating_mul(100) / total,
                    _ => done / (256 * 1024),
                };
                if step != reported {
                    reported = step;
                    progress(done, total);
                }
            }
        }
        Err(Error::Network("too many redirects".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "owner/mailstash";

    #[test]
    fn github_urls_for_our_repo_are_allowed() {
        for url in [
            "https://api.github.com/repos/owner/mailstash/releases?per_page=30",
            "https://github.com/owner/mailstash/releases/download/v1.0.0/mailstash-1.0.0-linux-x64.gz",
            "https://objects.githubusercontent.com/github-production-release-asset/abc",
            "https://release-assets.githubusercontent.com/x",
        ] {
            assert!(allowed(url, REPO), "{url}");
        }
    }

    #[test]
    fn everything_else_is_refused() {
        for url in [
            "http://api.github.com/repos/owner/mailstash/releases",
            "https://api.github.com/repos/other/mailstash/releases",
            "https://github.com/other/mailstash/releases/download/v1/x.gz",
            "https://github.com/owner/mailstash/releases/download/../../../evil/repo/releases/download/v1/x.gz",
            "https://github.com/owner/mailstash/releases/download/%2e%2e/%2E%2E/evil/x.gz",
            "https://evil.example/owner/mailstash/releases/download/v1/x.gz",
            "https://github.com.evil.example/owner/mailstash/releases/download/v1/x.gz",
            "https://evilgithubusercontent.com/x",
            "https://githubusercontent.com/x",
            "https://user@github.com/owner/mailstash/releases/download/v1/x.gz",
            "https://github.com:444/owner/mailstash/releases/download/v1/x.gz",
            "ftp://github.com/owner/mailstash/releases/download/v1/x.gz",
            "",
        ] {
            assert!(!allowed(url, REPO), "{url}");
        }
    }
}
