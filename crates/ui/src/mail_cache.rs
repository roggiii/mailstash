//! The mails of a server mailbox as last fetched, kept in the mailbox's folder so that they are
//! there again at the next start and only what is new is fetched. One `.eml` file per mail and a
//! list of which lies in which folder, not encrypted: the user account of the system guards them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mailstash_core::mail::parse_eml;
use mailstash_core::snapshot::Snapshot;
use serde_json::{Value, json};

const LIST: &str = "mails.json";
const MAILS: &str = "mails";

/// The file name of a mail: ids of a server are too long for one, so it is a hash of the id.
fn name(id: &str) -> String {
    // FNV-1a: stable across runs, unlike the standard library's hasher.
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}.eml")
}

fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join(MAILS).join(name(id))
}

/// Keeps a mail as it came from the server. One that cannot be written is fetched again later.
pub(crate) fn keep(dir: &Path, id: &str, mime: &[u8]) {
    if std::fs::create_dir_all(dir.join(MAILS)).is_ok() {
        let _ = std::fs::write(file(dir, id), mime);
    }
}

/// Writes the list of the mails shown and deletes the files of those that are gone.
pub(crate) fn save(dir: &Path, content: &Snapshot) {
    let kept: Vec<_> = content.mails.iter().filter(|m| file(dir, &m.id).exists()).collect();
    let mails: Vec<Value> = kept.iter().map(|m| json!([m.id, m.folder])).collect();
    let list = json!({ "folders": content.folders, "mails": mails });
    // Replaced in one step: a program ended while writing leaves the list of before.
    let new = dir.join("mails.json.new");
    if std::fs::write(&new, list.to_string()).is_err() || std::fs::rename(&new, dir.join(LIST)).is_err() {
        return;
    }
    let names: HashSet<String> = kept.iter().map(|m| name(&m.id)).collect();
    let Ok(files) = std::fs::read_dir(dir.join(MAILS)) else {
        return;
    };
    for entry in files.filter_map(Result::ok) {
        if entry.file_name().to_str().is_some_and(|n| !names.contains(n)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What was kept in `dir`; `None` when there is nothing that can be read.
pub(crate) fn load(dir: &Path) -> Option<Snapshot> {
    let list: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(LIST)).ok()?).ok()?;
    let folders = list["folders"]
        .as_array()?
        .iter()
        .filter_map(|f| f.as_str().map(str::to_string))
        .collect();
    let mails = list["mails"]
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let (id, folder) = (entry[0].as_str()?, entry[1].as_str()?);
            let raw = std::fs::read(file(dir, id)).ok()?;
            Some(parse_eml(&raw, id, folder))
        })
        .collect();
    Some(Snapshot { folders, mails })
}
