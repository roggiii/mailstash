//! Read-only access to an Outlook `.pst` archive.
//!
//! The file is only ever read. Moves made in the program are kept in memory (an overlay) so the
//! whole sorting workflow can be tried on a copy of real mail without touching Outlook or the
//! archive. Only the modern Unicode PST format is supported.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::rc::Rc;

use outlook_pst::UnicodePstFile;
use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::messaging::attachment::{Attachment as _, AttachmentData, UnicodeAttachment};
use outlook_pst::messaging::folder::Folder as PstFolder;
use outlook_pst::messaging::message::{Message as _, UnicodeMessage};
use outlook_pst::messaging::store::{Store, UnicodeStore};
use outlook_pst::ndb::node_id::NodeId;

use crate::mail::{Attachment, Mail, MailBackend, MailError, attachments_from_bytes};

/// Folders offered as move targets even though they do not exist in the archive.
const VIRTUAL_FOLDERS: &[&str] = &[
    "Rechnungen offen",
    "Rechnungen bezahlt",
    "Rechnungen prüfen",
    "Mahnungen",
    "Sonstiges",
];

const PR_SUBJECT: u16 = 0x0037;
const PR_SENDER_NAME: u16 = 0x0C1A;
const PR_SENDER_EMAIL: u16 = 0x0C1F;
const PR_SENDER_SMTP: u16 = 0x5D01;
const PR_DELIVERY_TIME: u16 = 0x0E06;
const PR_BODY: u16 = 0x1000;
const PR_HTML: u16 = 0x1013;
const PR_INTERNET_CODEPAGE: u16 = 0x3FDE;
const PR_ATTACH_SHORT_NAME: u16 = 0x3704;
const PR_ATTACH_LONG_NAME: u16 = 0x3707;

struct FolderEntry {
    path: String,
    folder: Rc<dyn PstFolder>,
}

pub struct PstBackend {
    path: std::path::PathBuf,
    file_name: String,
    store: Rc<UnicodeStore>,
    folders: Vec<FolderEntry>,
    /// Mails read so far, per original folder path.
    cache: RefCell<HashMap<String, Vec<Mail>>>,
    /// Virtual moves: mail id → folder it was moved to.
    moved: HashMap<String, String>,
    /// Folders added by the program; like the moves they exist in memory only.
    added: Vec<String>,
}

impl PstBackend {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let file = UnicodePstFile::open(path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("PST nicht lesbar (nur das moderne Unicode-Format wird unterstützt): {e}"),
            )
        })?;
        let store = UnicodeStore::read(Rc::new(file))?;
        let root = store.properties().ipm_sub_tree_entry_id()?;
        let root_folder = store.open_folder(&root)?;
        let mut folders = Vec::new();
        collect_folders(store.as_ref(), &root_folder, "", &mut folders);
        Ok(Self {
            path: path.to_path_buf(),
            file_name: path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            store,
            folders,
            cache: RefCell::new(HashMap::new()),
            moved: HashMap::new(),
            added: Vec::new(),
        })
    }

    fn load_folder(&self, path: &str) -> Result<Vec<Mail>, MailError> {
        if let Some(cached) = self.cache.borrow().get(path) {
            return Ok(cached.clone());
        }
        let entry = self
            .folders
            .iter()
            .find(|f| f.path == path)
            .ok_or_else(|| MailError::NoSuchFolder(path.into()))?;
        let mails = read_folder(&self.store, entry);
        self.cache.borrow_mut().insert(path.to_string(), mails.clone());
        Ok(mails)
    }
}

fn collect_folders(store: &UnicodeStore, folder: &Rc<dyn PstFolder>, prefix: &str, out: &mut Vec<FolderEntry>) {
    let Some(table) = folder.hierarchy_table() else {
        return;
    };
    let mut children = Vec::new();
    for row in table.rows_matrix() {
        let node = NodeId::from(u32::from(row.id()));
        let Ok(entry_id) = store.properties().make_entry_id(node) else {
            continue;
        };
        let Ok(child) = store.open_folder(&entry_id) else {
            continue;
        };
        let name = child
            .properties()
            .display_name()
            .unwrap_or_else(|_| "(ohne Namen)".to_string());
        children.push((name, child));
    }
    children.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, child) in children {
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        collect_folders(store, &child, &path, out);
        out.push(FolderEntry { path, folder: child });
    }
}

fn read_folder(store: &Rc<UnicodeStore>, entry: &FolderEntry) -> Vec<Mail> {
    let Some(table) = entry.folder.contents_table() else {
        return Vec::new();
    };
    let mut mails = Vec::new();
    for row in table.rows_matrix() {
        let node_id = u32::from(row.id());
        let id = format!("pst:{node_id}");
        // A damaged message must not stop the rest of the folder from loading.
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read_message(store, node_id)));
        match read {
            Ok(Some(mut mail)) => {
                mail.id = id;
                mail.folder.clone_from(&entry.path);
                mails.push(mail);
            }
            _ => mails.push(Mail {
                id,
                folder: entry.path.clone(),
                subject: "(Mail nicht lesbar)".into(),
                ..Mail::default()
            }),
        }
    }
    mails.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.id.cmp(&b.id)));
    mails
}

fn read_message(store: &Rc<UnicodeStore>, node_id: u32) -> Option<Mail> {
    let entry_id = store.properties().make_entry_id(NodeId::from(node_id)).ok()?;
    let message = UnicodeMessage::read(store.clone(), &entry_id, None).ok()?;
    let props = message.properties();

    let subject = props.get(PR_SUBJECT).and_then(prop_string).unwrap_or_default();
    let name = props.get(PR_SENDER_NAME).and_then(prop_string).unwrap_or_default();
    let address = [PR_SENDER_SMTP, PR_SENDER_EMAIL]
        .iter()
        .filter_map(|id| props.get(*id).and_then(prop_string))
        .find(|a| a.contains('@'))
        .unwrap_or_default();
    let from = match (name.is_empty(), address.is_empty()) {
        (false, false) => format!("{name} <{address}>"),
        (true, false) => address,
        _ => name,
    };
    let date = match props.get(PR_DELIVERY_TIME) {
        Some(PropertyValue::Time(ft)) => filetime_to_iso(*ft),
        _ => String::new(),
    };

    let body = if let Some(text) = props.get(PR_BODY).and_then(prop_string) {
        text
    } else if let Some(PropertyValue::Binary(html)) = props.get(PR_HTML) {
        let cp = match props.get(PR_INTERNET_CODEPAGE) {
            Some(PropertyValue::Integer32(cp)) => u32::try_from(*cp).unwrap_or(1252),
            _ => 1252,
        };
        html_to_text(&decode_codepage(html.buffer(), cp))
    } else if let Some(html) = props.get(PR_HTML).and_then(prop_string) {
        html_to_text(&html)
    } else {
        String::new()
    };

    let mut attachments = Vec::new();
    if let Some(table) = message.attachment_table() {
        for row in table.rows_matrix() {
            let sub_node = NodeId::from(u32::from(row.id()));
            let Ok(att) = UnicodeAttachment::read(message.clone(), sub_node, None) else {
                continue;
            };
            let name = att
                .properties()
                .get(PR_ATTACH_LONG_NAME)
                .or_else(|| att.properties().get(PR_ATTACH_SHORT_NAME))
                .and_then(prop_string)
                .unwrap_or_else(|| "Anhang".into());
            match att.data() {
                Some(AttachmentData::Binary(data)) => {
                    attachments.extend(attachments_from_bytes(name, data.buffer()));
                }
                _ => attachments.push(Attachment {
                    name,
                    text: None,
                    note: Some("Anhang-Art wird nicht gelesen".into()),
                    data: None,
                }),
            }
        }
    }

    Some(Mail {
        id: String::new(),
        folder: String::new(),
        from,
        subject,
        date,
        body,
        html: String::new(),
        attachments,
    })
}

impl MailBackend for PstBackend {
    fn add_folders(&mut self, folders: &[String]) -> Result<(), MailError> {
        for folder in folders {
            if !self.knows(folder) {
                self.added.push(folder.clone());
            }
        }
        Ok(())
    }

    /// Reads the archive again. The virtual moves stay.
    fn refresh(&mut self) -> Result<(), MailError> {
        let fresh = Self::open(&self.path).map_err(|e| MailError::Io(e.to_string()))?;
        let read: Vec<String> = self.cache.borrow().keys().cloned().collect();
        let moved = std::mem::take(&mut self.moved);
        let added = std::mem::take(&mut self.added);
        *self = Self { moved, added, ..fresh };
        // Moved mails are shown from what was read, so the folders read before are read again.
        for folder in read {
            if self.folders.iter().any(|f| f.path == folder) {
                self.load_folder(&folder)?;
            }
        }
        Ok(())
    }

    fn keeps_moves(&self) -> bool {
        false
    }

    fn label(&self) -> String {
        format!("PST {} (nur lesen)", self.file_name)
    }

    fn folders(&self) -> Result<Vec<String>, MailError> {
        let mut out: Vec<String> = self.folders.iter().map(|f| f.path.clone()).collect();
        out.sort();
        for v in VIRTUAL_FOLDERS {
            if !out.iter().any(|f| f == v) {
                out.push((*v).to_string());
            }
        }
        out.extend(self.added.iter().cloned());
        Ok(out)
    }

    fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError> {
        let mut mails: Vec<Mail> = if self.folders.iter().any(|f| f.path == folder) {
            self.load_folder(folder)?
                .into_iter()
                .filter(|m| !self.moved.contains_key(&m.id))
                .collect()
        } else if self.knows(folder) {
            Vec::new()
        } else {
            return Err(MailError::NoSuchFolder(folder.into()));
        };
        // Mails virtually moved here, from wherever they came.
        for (id, target) in &self.moved {
            if target == folder {
                let cache = self.cache.borrow();
                if let Some(mail) = cache.values().flatten().find(|m| &m.id == id) {
                    let mut mail = mail.clone();
                    mail.folder = folder.to_string();
                    mails.push(mail);
                }
            }
        }
        Ok(mails)
    }

    fn move_mail(&mut self, id: &str, to_folder: &str) -> Result<(), MailError> {
        if !self.knows(to_folder) {
            return Err(MailError::NoSuchFolder(to_folder.into()));
        }
        let original = self
            .cache
            .borrow()
            .values()
            .flatten()
            .find(|m| m.id == id)
            .map(|m| m.folder.clone());
        let Some(original) = original else {
            return Err(MailError::NotFound(id.into()));
        };
        // Moving back to the original folder removes the overlay entry.
        let origin_of = self.origin_folder(id).unwrap_or(original);
        if origin_of == to_folder {
            self.moved.remove(id);
        } else {
            self.moved.insert(id.to_string(), to_folder.to_string());
        }
        Ok(())
    }
}

impl PstBackend {
    fn knows(&self, folder: &str) -> bool {
        self.folders.iter().any(|f| f.path == folder)
            || VIRTUAL_FOLDERS.contains(&folder)
            || self.added.iter().any(|f| f == folder)
    }

    /// The folder a mail has in the archive itself, regardless of virtual moves.
    fn origin_folder(&self, id: &str) -> Option<String> {
        self.cache
            .borrow()
            .iter()
            .find(|(_, mails)| mails.iter().any(|m| m.id == id))
            .map(|(folder, _)| folder.clone())
    }
}

/// Text of a string property. Outlook may prefix subjects with two control characters
/// (`\u{1}` plus a code) that mark a normalised prefix; they are dropped.
fn prop_string(value: &PropertyValue) -> Option<String> {
    let text = match value {
        PropertyValue::String8(v) => v.to_string(),
        PropertyValue::Unicode(v) => v.to_string(),
        _ => return None,
    };
    let text = if text.starts_with('\u{1}') {
        text.chars().skip(2).collect()
    } else {
        text
    };
    Some(text.replace('\0', ""))
}

fn decode_codepage(bytes: &[u8], codepage: u32) -> String {
    let encoding = match codepage {
        65001 => encoding_rs::UTF_8,
        28591 | 1252 => encoding_rs::WINDOWS_1252,
        28592 | 1250 => encoding_rs::WINDOWS_1250,
        _ => encoding_rs::Encoding::for_label(format!("windows-{codepage}").as_bytes())
            .unwrap_or(encoding_rs::WINDOWS_1252),
    };
    encoding.decode(bytes).0.into_owned()
}

/// HTML to plain text. Table cells become blocks separated by several spaces so the invoice
/// reader still sees columns; block ends become line breaks.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut tag = String::new();
    let mut in_tag = false;
    let mut skip_until: Option<&str> = None;
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let name: String = tag
                    .trim_start_matches('/')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
                    .to_lowercase();
                let closing = tag.starts_with('/');
                match skip_until {
                    Some(end) if closing && name == end => skip_until = None,
                    Some(_) => {}
                    None => match (name.as_str(), closing) {
                        ("script" | "style" | "head", false) => {
                            skip_until = Some(match name.as_str() {
                                "script" => "script",
                                "style" => "style",
                                _ => "head",
                            });
                        }
                        ("br" | "p" | "div" | "tr" | "li" | "h1" | "h2" | "h3", _) => out.push('\n'),
                        ("td" | "th", true) => out.push_str("    "),
                        _ => {}
                    },
                }
                tag.clear();
            } else {
                tag.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
        } else if skip_until.is_none() {
            out.push(ch);
        }
    }
    let decoded = decode_entities(&out);
    let mut lines: Vec<String> = Vec::new();
    for line in decoded.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() && lines.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        lines.push(line.trim_start().to_string());
    }
    lines.join("\n").trim().to_string()
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let replacement = match entity {
            "nbsp" => Some(' '),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "auml" => Some('ä'),
            "ouml" => Some('ö'),
            "uuml" => Some('ü'),
            "Auml" => Some('Ä'),
            "Ouml" => Some('Ö'),
            "Uuml" => Some('Ü'),
            "szlig" => Some('ß'),
            "euro" => Some('€'),
            _ => entity.strip_prefix('#').and_then(|n| {
                let code = n
                    .strip_prefix(['x', 'X'])
                    .map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                char::from_u32(code)
            }),
        };
        match replacement {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace('\u{a0}', " ")
}

/// Windows FILETIME (100 ns since 1601-01-01) as `YYYY-MM-DD HH:MM`; empty if out of range.
fn filetime_to_iso(ft: i64) -> String {
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let secs = ft / 10_000_000 - EPOCH_DIFF_SECS;
    if !(0..=253_402_300_799).contains(&secs) {
        return String::new();
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3_600,
        rem % 3_600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_converts_to_a_date() {
        // 2026-12-01 09:30:00 UTC
        let secs = 1_796_117_400_i64;
        let ft = (secs + 11_644_473_600) * 10_000_000;
        assert_eq!(filetime_to_iso(ft), "2026-12-01 09:30");
        assert_eq!(filetime_to_iso(0), "");
    }

    #[test]
    fn html_becomes_text_with_columns_and_entities() {
        let html = "<html><head><style>p{}</style></head><body><p>Rechnung&nbsp;Nr. 5 &amp; Co</p>\
                    <table><tr><td>2 x Dock</td><td>89,00</td><td>178,00</td></tr></table>Gr&uuml;&szlig;e</body></html>";
        let text = html_to_text(html);
        assert!(text.contains("Rechnung Nr. 5 & Co"), "{text:?}");
        assert!(text.contains("2 x Dock    89,00    178,00"), "{text:?}");
        assert!(text.contains("Grüße"), "{text:?}");
        assert!(!text.contains("p{}"), "{text:?}");
    }

    #[test]
    fn codepages_decode() {
        assert_eq!(decode_codepage(&[0xE4], 1252), "ä");
        assert_eq!(decode_codepage("ä".as_bytes(), 65001), "ä");
    }
}
