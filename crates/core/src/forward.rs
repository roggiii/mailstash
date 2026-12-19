//! A forward of a mail as an unsent `.eml` draft. The program sends nothing: the person opens the
//! file in the mail program and sends it there.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::mail::Mail;

/// Where the draft of this mail to this address lives in `outbox`. The same mail and address give
/// the same file, so two actions with one address do not make two forwards.
pub fn draft_path(outbox: &Path, mail: &Mail, to: &str) -> PathBuf {
    // FNV-1a: stable across runs, unlike the standard library's hasher.
    let hash = format!("{}\n{to}", mail.id)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    let subject: String = mail
        .subject
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' })
        .take(40)
        .collect();
    outbox.join(format!("WG_{subject}_{:08x}.eml", hash >> 32))
}

/// Names of attachments that cannot go along, because only the bytes of PDFs are kept.
pub fn left_behind(mail: &Mail) -> Vec<&str> {
    mail.attachments
        .iter()
        .filter(|a| a.data.is_none())
        .map(|a| a.name.as_str())
        .collect()
}

/// In the subject of a forwarding action: stands for the subject of the mail.
pub const SUBJECT_MARK: &str = "{Betreff}";

/// The subject of a forward with an action's `template`; without one "WG: " and that of the mail.
pub fn subject_of(mail: &Mail, template: &str) -> String {
    match template.trim() {
        "" => format!("WG: {}", mail.subject),
        own => own.replace(SUBJECT_MARK, &mail.subject),
    }
}

/// The draft: `X-Unsent: 1` makes Outlook open it ready to send. `subject` and `text` are those of
/// the forwarding action.
pub fn draft(mail: &Mail, to: &str, subject: &str, text: &str) -> String {
    const BOUNDARY: &str = "=_weiterleitung_7f3a1c";
    let subject = subject_of(mail, subject);
    let mut out = String::new();
    let _ = write!(
        out,
        "To: {to}\r\nSubject: {}\r\nX-Unsent: 1\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{BOUNDARY}\"\r\n\r\n",
        encoded_words(&subject)
    );
    let mut body = format!(
        "---------- Weitergeleitete Nachricht ----------\nVon: {}\nDatum: {}\nBetreff: {}\n\n{}",
        mail.from, mail.date, mail.subject, mail.body
    );
    if !text.trim().is_empty() {
        body = format!("{}\n\n{body}", text.trim_end());
    }
    let missing = left_behind(mail);
    if !missing.is_empty() {
        let _ = write!(body, "\n\n[Nicht mitgeschickt: {}]", missing.join(", "));
    }
    let body = body.replace("\r\n", "\n").replace('\n', "\r\n");
    let _ = write!(
        out,
        "--{BOUNDARY}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
        wrapped_base64(body.as_bytes())
    );
    for a in &mail.attachments {
        let Some(data) = &a.data else { continue };
        let _ = write!(
            out,
            "--{BOUNDARY}\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: attachment; filename=\"{}\"\r\n\r\n{}\r\n",
            encoded_words(&a.name),
            wrapped_base64(data)
        );
    }
    let _ = write!(out, "--{BOUNDARY}--\r\n");
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn wrapped_base64(bytes: &[u8]) -> String {
    let encoded = base64(bytes);
    let lines: Vec<&str> = encoded
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).unwrap_or_default())
        .collect();
    lines.join("\r\n")
}

/// A header value as RFC 2047 words, so umlauts survive and no line break can add a header.
fn encoded_words(text: &str) -> String {
    let mut words = Vec::new();
    let mut part = String::new();
    for ch in text.chars().filter(|c| !c.is_control()) {
        if part.len() + ch.len_utf8() > 42 {
            words.push(std::mem::take(&mut part));
        }
        part.push(ch);
    }
    words.push(part);
    let words: Vec<String> = words
        .iter()
        .map(|w| format!("=?utf-8?B?{}?=", base64(w.as_bytes())))
        .collect();
    words.join("\r\n ")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::mail::{Attachment, parse_eml};

    #[test]
    fn the_draft_reads_back_with_text_and_pdf_and_is_marked_unsent() {
        let pdf = |name: &str, data: Option<&[u8]>| Attachment {
            name: name.into(),
            data: data.map(|d| Arc::new(d.to_vec())),
            ..Attachment::default()
        };
        let mail = Mail {
            id: "1".into(),
            subject: "Rechnung für Kabel\r\nBcc: x@y.example".into(),
            from: "Lieferant <a@b.example>".into(),
            body: "Bitte zahlen.".into(),
            attachments: vec![pdf("R.pdf", Some(b"%PDF-1.4 x")), pdf("bild.png", None)],
            ..Mail::default()
        };
        let own = draft(
            &mail,
            "buchhaltung@firma.example",
            "Beleg: {Betreff}",
            "Hallo,\nbitte buchen.",
        );
        let own = parse_eml(own.as_bytes(), "e.eml", "Inbox");
        assert!(own.subject.starts_with("Beleg: Rechnung für Kabel"), "{}", own.subject);
        assert!(own.body.trim_start().starts_with("Hallo,"), "{}", own.body);
        let text = draft(&mail, "buchhaltung@firma.example", "", "");
        assert!(text.contains("X-Unsent: 1"));
        assert!(!text.contains("\nBcc:"), "a subject cannot add a header");
        let back = parse_eml(text.as_bytes(), "d.eml", "Inbox");
        assert!(back.subject.starts_with("WG: Rechnung für Kabel"), "{}", back.subject);
        assert!(back.body.contains("Bitte zahlen.") && back.body.contains("Nicht mitgeschickt: bild.png"));
        assert_eq!(back.attachments.len(), 1);
        assert_eq!(back.attachments[0].name, "R.pdf");
        assert_eq!(left_behind(&mail), ["bild.png"]);
    }

    #[test]
    fn one_file_per_mail_and_address() {
        let mail = Mail {
            id: "1".into(),
            subject: "a/b: c".into(),
            ..Mail::default()
        };
        let dir = Path::new("aus");
        assert_eq!(draft_path(dir, &mail, "x@y"), draft_path(dir, &mail, "x@y"));
        assert_ne!(draft_path(dir, &mail, "x@y"), draft_path(dir, &mail, "z@y"));
        assert_eq!(draft_path(dir, &mail, "x@y").parent(), Some(dir));
    }
}
