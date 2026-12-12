//! Unpacking a verified payload and swapping it in for the running program.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::Error;

/// Unpacks a gzip payload, refusing more than `max` bytes (a decompression bomb).
pub fn gunzip(data: &[u8], max: u64) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data)
        .take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| Error::Invalid(format!("not a gzip file: {e}")))?;
    if out.len() as u64 > max {
        return Err(Error::Invalid("the unpacked update is too large".into()));
    }
    if out.is_empty() {
        return Err(Error::Invalid("the update is empty".into()));
    }
    Ok(out)
}

/// Where the replaced program is kept until the next start (Windows cannot delete a running
/// program, but it can rename it).
fn old_path(current: &Path) -> PathBuf {
    let mut name = current.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".old");
    current.with_file_name(name)
}

/// Replaces the program at `current` with `new_program`.
///
/// The new file is written beside the old one first, so a full disk or a missing permission
/// fails before anything changes. On Unix the swap is one atomic rename; on Windows the running
/// file is renamed away and the new one renamed into place, and put back if that fails.
pub fn swap_executable(current: &Path, new_program: &[u8]) -> Result<(), Error> {
    let fail = |what: &str, e: std::io::Error| Error::Install(format!("{what}: {e}"));
    let dir = current
        .parent()
        .ok_or_else(|| Error::Install("the program has no folder".into()))?;
    let mut staged_name = current.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    staged_name.push(".new");
    let staged = dir.join(staged_name);

    std::fs::write(&staged, new_program).map_err(|e| fail("cannot write the update next to the program", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)) {
            let _ = std::fs::remove_file(&staged);
            return Err(fail("cannot make the update executable", e));
        }
    }

    #[cfg(windows)]
    {
        let old = old_path(current);
        let _ = std::fs::remove_file(&old);
        if let Err(e) = std::fs::rename(current, &old) {
            let _ = std::fs::remove_file(&staged);
            return Err(fail("cannot move the running program aside", e));
        }
        if let Err(e) = std::fs::rename(&staged, current) {
            let _ = std::fs::rename(&old, current);
            let _ = std::fs::remove_file(&staged);
            return Err(fail("cannot put the update in place", e));
        }
    }
    #[cfg(not(windows))]
    if let Err(e) = std::fs::rename(&staged, current) {
        let _ = std::fs::remove_file(&staged);
        return Err(fail("cannot put the update in place", e));
    }
    Ok(())
}

/// Removes what a previous update left behind. Call it early at start; failure is harmless.
pub fn clean_up_after_update(current: &Path) {
    let _ = std::fs::remove_file(old_path(current));
}

/// Starts the program at `current` again with this run's arguments.
pub fn relaunch(current: &Path) -> Result<(), Error> {
    std::process::Command::new(current)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map(drop)
        .map_err(|e| Error::Install(format!("cannot restart: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    #[test]
    fn a_payload_unpacks_to_what_was_packed() {
        assert_eq!(gunzip(&gz(b"program bytes"), 1024).unwrap(), b"program bytes");
    }

    #[test]
    fn a_payload_that_unpacks_too_large_is_refused() {
        assert!(gunzip(&gz(&vec![0u8; 10_000]), 100).is_err());
    }

    #[test]
    fn empty_and_non_gzip_payloads_are_refused() {
        assert!(gunzip(&gz(b""), 100).is_err());
        assert!(gunzip(b"plain text", 100).is_err());
    }

    #[test]
    fn swapping_replaces_the_program_and_leaves_no_staging_file() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("mailstash-test-bin");
        std::fs::write(&program, b"old").unwrap();
        swap_executable(&program, b"new").unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"new");
        assert!(!dir.path().join("mailstash-test-bin.new").exists());
        clean_up_after_update(&program);
        assert!(!old_path(&program).exists());
    }

    #[test]
    fn a_failed_swap_leaves_the_old_program_untouched() {
        let dir = tempfile::tempdir().unwrap();
        // The folder of the "program" is missing, so nothing can be staged.
        let program = dir.path().join("missing-folder").join("mailstash");
        assert!(swap_executable(&program, b"new").is_err());
        assert!(!program.exists());
    }
}
