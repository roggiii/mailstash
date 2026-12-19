//! The mailbox abstraction. The rest of the program only sees [`MailBackend`], so the same logic
//! runs against an in-memory mock, a folder of `.eml` files or (later) Microsoft Graph.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mail_parser::MimeHeaders;

use serde::{Deserialize, Serialize};

/// An attachment with the text we could read from it (PDF/OCR text is filled in by an extractor).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub text: Option<String>,
    /// Why there is no text, e.g. a scanned PDF. Shown to the person; empty when all is fine.
    #[serde(default)]
    pub note: Option<String>,
    /// The original bytes of PDF attachments, kept so the PDF can be shown next to the mail.
    #[serde(skip)]
    pub data: Option<Arc<Vec<u8>>>,
}

/// One message, reduced to what sorting and invoice detection need.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mail {
    pub id: String,
    pub folder: String,
    pub from: String,
    pub subject: String,
    pub date: String,
    pub body: String,
    /// The HTML of the mail when it has an HTML part; empty for a mail of plain text.
    #[serde(default)]
    pub html: String,
    pub attachments: Vec<Attachment>,
}

impl Mail {
    /// Body plus all attachment text: what the invoice reader reads.
    pub fn full_text(&self) -> String {
        let mut text = self.body.clone();
        for attachment in &self.attachments {
            if let Some(extra) = &attachment.text {
                text.push('\n');
                text.push_str(extra);
            }
        }
        text
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("mail {0} not found")]
    NotFound(String),
    #[error("folder {0} not found")]
    NoSuchFolder(String),
    #[error("Das Postfach wird nur gelesen")]
    ReadOnly,
    #[error("{0}")]
    Io(String),
}

/// A mailbox. Implementations never delete: the only write operation is [`MailBackend::move_mail`].
pub trait MailBackend {
    /// Short name shown in the UI, e.g. `Mock` or `Ordner C:\\test`.
    fn label(&self) -> String;
    /// `true` when this is the real, production mailbox. The UI shows it prominently.
    fn is_production(&self) -> bool {
        false
    }
    fn folders(&self) -> Result<Vec<String>, MailError>;
    fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError>;
    fn move_mail(&mut self, id: &str, to_folder: &str) -> Result<(), MailError>;
    /// `false` when the source is only read, so moves last only as long as it is open.
    fn keeps_moves(&self) -> bool {
        true
    }
    /// `true` when forwards are sent by the source. Otherwise they are written as unsent drafts.
    fn sends(&self) -> bool {
        false
    }
    /// Sends the mail on to `to`, with this subject and `text` above it.
    fn forward(&mut self, _id: &str, _to: &str, _subject: &str, _text: &str) -> Result<(), MailError> {
        Err(MailError::ReadOnly)
    }
    /// Makes sure these folders exist. A path with `/` is a folder inside another one.
    fn add_folders(&mut self, folders: &[String]) -> Result<(), MailError>;
    /// Fetches what has arrived since the source was opened. A source that reads anew on every
    /// `list` has nothing to do here.
    fn refresh(&mut self) -> Result<(), MailError> {
        Ok(())
    }
}

/// In-memory mailbox for tests and demos. No network, no files.
#[derive(Clone, Debug, Default)]
pub struct MockBackend {
    folders: Vec<String>,
    mails: Vec<Mail>,
}

impl MockBackend {
    pub fn new(folders: &[&str], mails: Vec<Mail>) -> Self {
        Self {
            folders: folders.iter().map(|f| (*f).to_string()).collect(),
            mails,
        }
    }

    pub fn all(&self) -> &[Mail] {
        &self.mails
    }
}

impl MailBackend for MockBackend {
    fn add_folders(&mut self, folders: &[String]) -> Result<(), MailError> {
        for folder in folders {
            if !self.folders.contains(folder) {
                self.folders.push(folder.clone());
            }
        }
        Ok(())
    }
    fn label(&self) -> String {
        "Mock (Speicher)".into()
    }
    fn folders(&self) -> Result<Vec<String>, MailError> {
        Ok(self.folders.clone())
    }
    fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError> {
        if !self.folders.iter().any(|f| f == folder) {
            return Err(MailError::NoSuchFolder(folder.into()));
        }
        Ok(self.mails.iter().filter(|m| m.folder == folder).cloned().collect())
    }
    fn move_mail(&mut self, id: &str, to_folder: &str) -> Result<(), MailError> {
        if !self.folders.iter().any(|f| f == to_folder) {
            return Err(MailError::NoSuchFolder(to_folder.into()));
        }
        let mail = self
            .mails
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| MailError::NotFound(id.into()))?;
        mail.folder = to_folder.into();
        Ok(())
    }
}

/// Creates the demo mailbox as a folder of `.eml` files at `dir`, filled with the invented invoices
/// of `samples/rechnungen`. A folder that is already there is left as it is: what a person added,
/// moved or removed stays that way.
pub fn create_demo_folder(dir: &Path) -> std::io::Result<()> {
    macro_rules! sample {
        ($file:literal) => {
            (
                $file,
                include_bytes!(concat!("../../../samples/rechnungen/", $file)).as_slice(),
            )
        };
    }
    let samples = [
        sample!("01_tabelle_mehrseitig_mit_agb.eml"),
        sample!("02_artikelnummer_mehrzeilig.eml"),
        sample!("03_preise_vor_artikel_bezahlt.eml"),
        sample!("04_bruttopreise_paypal.eml"),
        sample!("05_einfache_tabelle_offen.eml"),
        sample!("06_mwst_spalte.eml"),
        sample!("07_mahnung.eml"),
        sample!("08_nur_link_ohne_pdf.eml"),
        sample!("09_gutschrift.eml"),
        sample!("10_gescannte_rechnung.eml"),
        sample!("11_newsletter_html.eml"),
    ];
    if dir.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join("Mahnungen"))?;
    for (name, bytes) in samples {
        std::fs::write(dir.join(name), bytes)?;
    }
    Ok(())
}

/// A few short text mails without attachments, for tests that need a small, fixed mailbox.
pub fn demo_backend() -> MockBackend {
    let m = |id: &str, from: &str, subject: &str, body: &str| Mail {
        id: id.into(),
        folder: "Inbox".into(),
        from: from.into(),
        subject: subject.into(),
        date: "2026-12-01".into(),
        body: body.into(),
        html: String::new(),
        attachments: Vec::new(),
    };
    MockBackend::new(
        &[
            "Inbox",
            "Rechnungen offen",
            "Rechnungen bezahlt",
            "Rechnungen prüfen",
            "Mahnungen",
            "Sonstiges",
        ],
        vec![
            m(
                "1",
                "Hardware GmbH <rechnung@hardware.example>",
                "Rechnung RE-2026-0815",
                "Rechnungsnummer: RE-2026-0815\n2 x Dockingstation USB-C    89,00    178,00 EUR\n1 Monitor 27 Zoll    249,00    249,00 EUR\nNettobetrag: 427,00 EUR\nMwSt 19%: 81,13 EUR\nRechnungsbetrag: 508,13 EUR\nZahlbar bis 31.12.2026 ohne Abzug.",
            ),
            m(
                "2",
                "Shop AG <service@shop.example>",
                "Ihre Rechnung 99",
                "Rechnung Nr. 99\n1 Laptop-Tasche    41,18    41,18 EUR\nNettobetrag: 41,18 EUR\nDer Betrag wurde per Lastschrift bereits bezahlt.",
            ),
            m(
                "3",
                "Hardware GmbH <rechnung@hardware.example>",
                "Zahlungserinnerung RE-2026-0700",
                "Zahlungserinnerung: Rechnung RE-2026-0700 ist überfällig. Bitte überweisen Sie 119,00 EUR.",
            ),
            m(
                "4",
                "News <news@example.org>",
                "Newsletter Dezember",
                "Hallo, anbei unser Newsletter.",
            ),
        ],
    )
}

/// A directory tree of `.eml` files: each sub-directory is a folder, the root is `Inbox`.
/// Moving renames the file, so use a **copy** of real mails here, never the originals.
#[derive(Clone, Debug)]
pub struct EmlFolderBackend {
    root: PathBuf,
}

const INBOX: &str = "Inbox";

impl EmlFolderBackend {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn dir(&self, folder: &str) -> PathBuf {
        if folder == INBOX {
            self.root.clone()
        } else {
            self.root.join(folder)
        }
    }

    /// Rejects folder paths that could leave the root (`..`, drive letters, backslashes). `/`
    /// separates a folder from the one inside it.
    fn check_name(folder: &str) -> Result<(), MailError> {
        let bad = folder
            .split('/')
            .any(|part| part.is_empty() || part.contains(['\\', ':']) || part == "." || part == "..");
        if bad {
            Err(MailError::NoSuchFolder(folder.into()))
        } else {
            Ok(())
        }
    }

    fn find_file(&self, id: &str) -> Result<(PathBuf, String), MailError> {
        for folder in self.folders()? {
            let path = self.dir(&folder).join(id);
            if path.is_file() {
                return Ok((path, folder));
            }
        }
        Err(MailError::NotFound(id.into()))
    }
}

impl MailBackend for EmlFolderBackend {
    fn add_folders(&mut self, folders: &[String]) -> Result<(), MailError> {
        for folder in folders {
            Self::check_name(folder)?;
            std::fs::create_dir_all(self.dir(folder)).map_err(|e| MailError::Io(e.to_string()))?;
        }
        Ok(())
    }

    fn label(&self) -> String {
        format!("Ordner {}", self.root.display())
    }

    fn folders(&self) -> Result<Vec<String>, MailError> {
        let mut folders = Vec::new();
        collect_dirs(&self.root, "", &mut folders)?;
        folders.sort();
        folders.insert(0, INBOX.to_string());
        Ok(folders)
    }

    fn list(&self, folder: &str) -> Result<Vec<Mail>, MailError> {
        Self::check_name(folder)?;
        let dir = self.dir(folder);
        let entries = std::fs::read_dir(&dir).map_err(|_| MailError::NoSuchFolder(folder.into()))?;
        let mut mails: Vec<Mail> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("eml")))
            .filter_map(|e| parse_eml_file(&e.path(), folder))
            .collect();
        mails.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(mails)
    }

    fn move_mail(&mut self, id: &str, to_folder: &str) -> Result<(), MailError> {
        Self::check_name(to_folder)?;
        if id.contains(['/', '\\']) {
            return Err(MailError::NotFound(id.into()));
        }
        let (from, _) = self.find_file(id)?;
        let dest_dir = self.dir(to_folder);
        if !dest_dir.is_dir() {
            return Err(MailError::NoSuchFolder(to_folder.into()));
        }
        let dest = dest_dir.join(id);
        // `rename` would replace a file of the same name, and no mail is ever deleted.
        if dest != from && dest.exists() {
            return Err(MailError::Io(format!(
                "in {to_folder} liegt schon eine Mail namens {id}"
            )));
        }
        std::fs::rename(&from, dest).map_err(|e| MailError::Io(e.to_string()))
    }
}

/// The directories below `dir` as folder paths, `prefix` being the path of `dir` itself.
fn collect_dirs(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<(), MailError> {
    let entries = std::fs::read_dir(dir).map_err(|e| MailError::Io(e.to_string()))?;
    for entry in entries.flatten() {
        // A link to a directory is not followed: it could lead in a circle.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            collect_dirs(&entry.path(), &format!("{path}/"), out)?;
            out.push(path);
        }
    }
    Ok(())
}

fn parse_eml_file(path: &Path, folder: &str) -> Option<Mail> {
    let raw = std::fs::read(path).ok()?;
    let id = path.file_name()?.to_string_lossy().into_owned();
    Some(parse_eml(&raw, &id, folder))
}

/// Text for PDFs and text-like files; other files keep only their name. PDFs keep their bytes.
pub fn attachment_from_bytes(name: String, bytes: &[u8]) -> Attachment {
    use crate::pdf::{self, PdfText};
    if pdf::looks_like_pdf(&name, bytes) {
        // Attachments of a PST come padded with zero bytes after `%%EOF`; the PDF reader then cannot
        // find the cross reference table at the end and gives up.
        let end = bytes.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        let bytes = &bytes[..end];
        let data = Some(Arc::new(bytes.to_vec()));
        let (text, note) = match pdf::extract_text(bytes) {
            PdfText::Text(text) => (Some(text), None),
            PdfText::NoText => (None, Some("PDF ohne Text (gescannt?) – OCR nötig".to_string())),
            PdfText::Failed(why) => (None, Some(format!("PDF nicht lesbar: {why}"))),
        };
        return Attachment { name, text, note, data };
    }
    let lower = name.to_lowercase();
    let text_like = [".txt", ".csv", ".xml", ".html", ".htm"]
        .iter()
        .any(|e| lower.ends_with(e));
    Attachment {
        text: text_like.then(|| String::from_utf8_lossy(bytes).into_owned()),
        name,
        note: None,
        data: None,
    }
}

/// Like [`attachment_from_bytes`], but opens signed S/MIME envelopes (`smime.p7m`): the original
/// mail's text and its attachments (the invoice PDF) come back as attachments of their own.
pub fn attachments_from_bytes(name: String, bytes: &[u8]) -> Vec<Attachment> {
    expand_attachment(name, bytes, 0)
}

fn expand_attachment(name: String, bytes: &[u8], depth: usize) -> Vec<Attachment> {
    use crate::smime::{self, Smime};
    if !name.to_lowercase().ends_with(".p7m") {
        return vec![attachment_from_bytes(name, bytes)];
    }
    let note = |text: &str| Attachment {
        name: name.clone(),
        text: None,
        note: Some(text.to_string()),
        data: None,
    };
    if depth >= 3 {
        return vec![note("S/MIME zu tief verschachtelt")];
    }
    match smime::unwrap(bytes) {
        Smime::Encrypted => vec![note("S/MIME verschlüsselt – ohne Schlüssel nicht lesbar")],
        Smime::Unsupported(why) => vec![note(&format!("S/MIME nicht lesbar: {why}"))],
        Smime::Signed(inner) => {
            let Some(message) = mail_parser::MessageParser::default().parse(&inner) else {
                return vec![note("S/MIME-Inhalt ist keine Mail")];
            };
            let mut out = Vec::new();
            if let Some(body) = message.body_text(0).filter(|b| !b.trim().is_empty()) {
                out.push(Attachment {
                    name: "Mailtext (aus signierter Mail)".into(),
                    text: Some(body.into_owned()),
                    note: None,
                    data: None,
                });
            }
            for part in message.attachments() {
                let inner_name = part.attachment_name().unwrap_or("attachment").to_string();
                // The signature file itself carries nothing to read.
                if inner_name.to_lowercase().ends_with(".p7s") {
                    continue;
                }
                out.extend(expand_attachment(inner_name, part.contents(), depth + 1));
            }
            if out.is_empty() {
                out.push(note("S/MIME-Umschlag ist leer"));
            }
            out
        }
    }
}

/// The HTML part of the message, as the sender wrote it. A mail of plain text has none.
fn html_of(message: &mail_parser::Message) -> String {
    message
        .html_body
        .iter()
        .filter_map(|id| message.part(*id))
        .find_map(|part| match &part.body {
            mail_parser::PartType::Html(html) => Some(html.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}

/// Parses raw RFC 822 bytes. Attachments are listed by name; their text comes from an extractor.
pub fn parse_eml(raw: &[u8], id: &str, folder: &str) -> Mail {
    let Some(message) = mail_parser::MessageParser::default().parse(raw) else {
        return Mail {
            id: id.into(),
            folder: folder.into(),
            ..Mail::default()
        };
    };
    let from = message
        .from()
        .and_then(|a| a.first())
        .map(|a| match (a.name(), a.address()) {
            (Some(n), Some(addr)) => format!("{n} <{addr}>"),
            (None, Some(addr)) => addr.to_string(),
            (Some(n), None) => n.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let attachments = message
        .attachments()
        .flat_map(|part| {
            let name = part.attachment_name().unwrap_or("attachment").to_string();
            attachments_from_bytes(name, part.contents())
        })
        .collect();
    Mail {
        id: id.into(),
        folder: folder.into(),
        from,
        subject: message.subject().unwrap_or_default().to_string(),
        date: message.date().map(|d| d.to_rfc3339()).unwrap_or_default(),
        body: message.body_text(0).map(|b| b.into_owned()).unwrap_or_default(),
        html: html_of(&message),
        attachments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, folder: &str) -> Mail {
        Mail {
            id: id.into(),
            folder: folder.into(),
            ..Mail::default()
        }
    }

    #[test]
    fn the_demo_folder_is_created_once_and_then_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("demo");
        create_demo_folder(&dir).unwrap();
        let mails = EmlFolderBackend::new(&dir).list(INBOX).unwrap();
        assert_eq!(mails.len(), 11);
        let with_pdf = mails.iter().filter(|m| m.attachments.iter().any(|a| a.data.is_some()));
        // Number 08 carries only a link.
        assert_eq!(with_pdf.count(), 9);

        std::fs::write(dir.join("eigene.eml"), EML).unwrap();
        std::fs::remove_file(dir.join("07_mahnung.eml")).unwrap();
        create_demo_folder(&dir).unwrap();
        let mails = EmlFolderBackend::new(&dir).list(INBOX).unwrap();
        assert_eq!(mails.len(), 11);
        assert!(mails.iter().any(|m| m.id == "eigene.eml"));
        assert!(!mails.iter().any(|m| m.id == "07_mahnung.eml"));
    }

    #[test]
    fn mock_moves_between_known_folders_only() {
        let mut b = MockBackend::new(&["Inbox", "Rechnungen"], vec![mail("1", "Inbox")]);
        b.move_mail("1", "Rechnungen").unwrap();
        assert_eq!(b.list("Rechnungen").unwrap().len(), 1);
        assert!(b.list("Inbox").unwrap().is_empty());
        assert!(matches!(b.move_mail("1", "Nope"), Err(MailError::NoSuchFolder(_))));
        assert!(matches!(b.move_mail("9", "Inbox"), Err(MailError::NotFound(_))));
    }

    const EML: &str = "From: Max Muster <max@lieferant.example>\r\nSubject: Rechnung 4711\r\nDate: Mon, 1 Dec 2025 10:00:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nBitte zahlen Sie 119,00 EUR.\r\n";

    #[test]
    fn eml_is_parsed_into_a_mail() {
        let m = parse_eml(EML.as_bytes(), "a.eml", "Inbox");
        assert_eq!(m.from, "Max Muster <max@lieferant.example>");
        assert_eq!(m.subject, "Rechnung 4711");
        assert!(m.body.contains("119,00"));
    }

    #[test]
    fn the_html_part_of_a_mail_is_kept_and_a_plain_mail_has_none() {
        let both = "From: a@b.example\r\nSubject: Hallo\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/alternative; boundary=\"X\"\r\n\r\n\
            --X\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nNur Text\r\n\
            --X\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Mit <b>HTML</b></p>\r\n--X--\r\n";
        let m = parse_eml(both.as_bytes(), "h.eml", "Inbox");
        assert!(m.html.contains("<b>HTML</b>"), "{}", m.html);
        assert!(m.body.contains("Nur Text"));
        assert!(parse_eml(EML.as_bytes(), "a.eml", "Inbox").html.is_empty());
    }

    #[test]
    fn eml_folder_lists_and_moves_files_and_rejects_path_tricks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.eml"), EML).unwrap();
        std::fs::create_dir(dir.path().join("Rechnungen")).unwrap();
        let mut b = EmlFolderBackend::new(dir.path());
        assert_eq!(b.folders().unwrap(), ["Inbox", "Rechnungen"]);
        assert_eq!(b.list("Inbox").unwrap().len(), 1);
        b.move_mail("a.eml", "Rechnungen").unwrap();
        assert!(dir.path().join("Rechnungen").join("a.eml").is_file());
        assert!(b.list("Inbox").unwrap().is_empty());
        assert!(b.move_mail("a.eml", "..").is_err());
        assert!(b.move_mail("../x.eml", "Rechnungen").is_err());
    }

    #[test]
    fn a_pdf_attachment_in_an_eml_is_read_and_a_scan_is_flagged() {
        use base64::Engine as _;
        let make = |lines: &[&str]| {
            let pdf = crate::pdf::test_pdf(lines);
            let b64 = base64::engine::general_purpose::STANDARD.encode(pdf);
            format!(
                "From: a@b.example\r\nSubject: Rechnung\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"B\"\r\n\r\n--B\r\nContent-Type: text/plain\r\n\r\nsiehe Anhang\r\n--B\r\nContent-Type: application/pdf; name=\"r.pdf\"\r\nContent-Disposition: attachment; filename=\"r.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--B--\r\n"
            )
        };
        let ok = parse_eml(make(&["Nettobetrag: 50,00 EUR"]).as_bytes(), "a.eml", "Inbox");
        assert!(
            ok.attachments[0]
                .text
                .as_deref()
                .unwrap_or("")
                .contains("Nettobetrag: 50,00 EUR")
        );
        assert!(ok.attachments[0].note.is_none());
        let scan = parse_eml(make(&[]).as_bytes(), "b.eml", "Inbox");
        assert!(scan.attachments[0].text.is_none());
        assert!(scan.attachments[0].note.as_deref().unwrap_or("").contains("OCR"));
    }

    #[test]
    fn attachments_get_text_only_when_readable_and_pdfs_keep_their_bytes() {
        let a = attachment_from_bytes("r.txt".into(), b"Nettobetrag: 1,00 EUR");
        assert!(a.text.is_some() && a.data.is_none());
        let b = attachment_from_bytes("foto.jpg".into(), &[0xFF, 0xD8]);
        assert!(b.text.is_none() && b.note.is_none());
        let c = attachment_from_bytes("x.pdf".into(), b"kaputt");
        assert!(c.note.as_deref().unwrap_or("").contains("PDF"));
        assert!(c.data.is_some());
    }

    #[test]
    fn a_signed_envelope_is_opened_into_its_mail_text_and_pdf() {
        let pdf = crate::pdf::test_pdf(&["Rechnung RE1", "Nettobetrag: 12,00 EUR"]);
        let inner = format!(
            "Content-Type: multipart/mixed; boundary=\"B\"\r\n\r\n--B\r\nContent-Type: text/plain\r\n\r\nAnbei die Rechnung.\r\n--B\r\nContent-Type: application/pdf; name=\"r.pdf\"\r\nContent-Disposition: attachment; filename=\"r.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--B--\r\n",
            {
                use base64::Engine as _;
                base64::engine::general_purpose::STANDARD.encode(&pdf)
            }
        );
        for chunked in [false, true] {
            let envelope = crate::smime::tests::p7m(inner.as_bytes(), chunked);
            let parts = attachments_from_bytes("smime.p7m".into(), &envelope);
            assert_eq!(parts.len(), 2, "chunked={chunked}");
            assert!(parts[0].text.as_deref().unwrap().contains("Anbei die Rechnung"));
            assert_eq!(parts[1].name, "r.pdf");
            assert!(parts[1].data.is_some());
            assert!(parts[1].text.as_deref().unwrap().contains("12,00"));
        }
        let junk = attachments_from_bytes("smime.p7m".into(), b"kein umschlag");
        assert_eq!(junk.len(), 1);
        assert!(junk[0].note.as_deref().unwrap().contains("nicht lesbar"));
    }

    #[test]
    fn a_pdf_padded_with_zero_bytes_is_still_read() {
        let mut padded = crate::pdf::test_pdf(&["Rechnungsnummer: 7"]);
        let clean_len = padded.len();
        padded.extend_from_slice(&[0u8; 600]);
        let att = attachment_from_bytes("r.pdf".into(), &padded);
        assert!(att.note.is_none(), "{:?}", att.note);
        assert!(att.text.as_deref().is_some_and(|t| t.contains("Rechnungsnummer: 7")));
        assert_eq!(
            att.data.as_ref().map(|d| d.len()),
            Some(clean_len),
            "the padding is cut off"
        );
    }
}
