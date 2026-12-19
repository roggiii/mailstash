//! How times, names and log entries are written.

use crate::*;

pub(crate) fn level_word(level: Level) -> &'static str {
    match level {
        Level::Info => "INFO",
        Level::Warning => "WARNUNG",
        Level::Error => "FEHLER",
    }
}

/// What kind of thing happened, and the particulars: two columns of the log.
pub(crate) fn kind_and_details(e: &LogEntry) -> (&'static str, String) {
    // Some notes name their kind themselves, in front of the particulars.
    const NAMED: [&str; 10] = [
        "Jobs ausgeführt",
        "Rückgängig",
        "Wiederhergestellt",
        "Auftrag entfernt",
        "Aktion gesetzt",
        "Aktion entfernt",
        "Aktion",
        "Getaggt",
        "Tag entfernt",
        "KI",
    ];
    for kind in NAMED {
        if let Some(rest) = e.note.strip_prefix(kind).and_then(|r| r.strip_prefix(": ")) {
            let kind = match kind {
                "Getaggt" | "Aktion gesetzt" => "Aktion",
                "Tag entfernt" => "Aktion entfernt",
                other => other,
            };
            return (kind, rest.to_string());
        }
    }
    let kind = match &e.action {
        Action::MoveTo(folder) if e.applied => return ("Verschoben", format!("nach {folder}")),
        // Choosing the folder the mail is already in plans nothing.
        Action::MoveTo(_) if e.note.starts_with("bleibt") => "Bleibt",
        Action::MoveTo(folder) => return ("Ordner gewählt", format!("nach {folder}")),
        Action::AddToInventory => "Ins Inventar",
        Action::RemoveFromInventory => "Aus Inventar",
        Action::SetItemSkipped { .. } => "Position",
        Action::AddItem { .. } => "Position neu",
        Action::RemoveItem { .. } => "Position entfernt",
        // A server mailbox sends; any other source leaves a draft.
        Action::Forward { .. } if e.applied && e.note.ends_with("gesendet") && !e.note.contains("nicht") => "Gesendet",
        Action::Forward { .. } if e.applied => "Entwurf erstellt",
        Action::Forward { .. } => "Kein Entwurf",
        Action::CancelForward { .. } => "Entwurf zurück",
        Action::Skip => "Übersprungen",
        Action::SetTags(_) => "Aktion",
        Action::Event => "Hinweis",
    };
    (kind, e.note.clone())
}

/// The event column of the log. A set or removed action is named right there.
pub(crate) fn log_event(e: &LogEntry) -> String {
    match kind_and_details(e) {
        (kind @ ("Aktion" | "Aktion entfernt"), names) => format!("{kind}: {names}"),
        (kind, _) => kind.to_string(),
    }
}

/// The details column of the log, written out, in pieces. The marked ones are names (the mail, a
/// folder): they stand in quotes and are to stand out from the words around them.
pub(crate) fn log_details(e: &LogEntry) -> Vec<(String, bool)> {
    let (kind, details) = kind_and_details(e);
    let subject = e.subject.as_str();
    if subject.is_empty() || details.contains(subject) {
        return vec![(details, false)];
    }
    let quoted = |name: &str| (format!("\u{201e}{name}\u{201c}"), true);
    let plain = |words: &str| (words.to_string(), false);
    // A note of the program can be about something else than a mail, such as an inventory row.
    if kind == "Hinweis" {
        return vec![quoted(subject), (format!(": {details}"), false)];
    }
    let mut pieces = vec![plain("E-Mail "), quoted(subject)];
    match (kind, &e.action) {
        ("Verschoben", Action::MoveTo(folder)) => {
            pieces.extend([plain(" nach "), quoted(folder), plain(" verschoben")]);
        }
        ("Ordner gew\u{e4}hlt", Action::MoveTo(folder)) => {
            pieces.extend([plain(" soll nach "), quoted(folder), plain(" verschoben werden")]);
        }
        // The event column has named the action.
        ("Aktion" | "Aktion entfernt", _) => {}
        ("\u{dc}bersprungen", _) => pieces.push(plain(" \u{fc}bersprungen")),
        ("Bleibt", _) => pieces.push((format!(" {details}"), false)),
        _ => pieces.push((format!(": {details}"), false)),
    }
    pieces
}

/// One log entry as one line: time, level, what happened and the mail it was about.
pub(crate) fn log_line(e: &LogEntry) -> String {
    let word = level_word(e.level);
    let mut line = format!("{}   {word}   {}", time_stamp(e.unix_time), describe(e));
    if !e.subject.is_empty() {
        line.push_str("   —   ");
        line.push_str(&e.subject);
    }
    line
}

/// Date and time of a log entry in the computer's time zone.
pub(crate) fn time_stamp(unix_time: u64) -> String {
    i64::try_from(unix_time)
        .ok()
        .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
        .map_or_else(
            || "?".into(),
            |t| t.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M:%S").to_string(),
        )
}

/// What happened, in words.
pub(crate) fn describe(entry: &LogEntry) -> String {
    match &entry.action {
        Action::MoveTo(folder) if !entry.note.starts_with("rückgängig") && !entry.note.starts_with("bleibt") => {
            if entry.applied {
                format!("Verschoben nach {folder}")
            } else {
                format!("soll nach {folder} verschoben werden")
            }
        }
        _ => entry.note.clone(),
    }
}

/// The display name of `Name <address>`, or the address itself.
pub(crate) fn sender_name(from: &str) -> String {
    let name = from.split('<').next().unwrap_or(from).trim().trim_matches('"').trim();
    if name.is_empty() {
        from.trim_matches(['<', '>']).to_string()
    } else {
        name.to_string()
    }
}

pub(crate) fn initials(from: &str) -> String {
    let name = sender_name(from);
    let mut letters: Vec<char> = name
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .collect();
    if letters.is_empty() {
        letters.push('?');
    }
    letters.iter().flat_map(|c| c.to_uppercase()).collect()
}

/// A stable colour per sender, like the round avatars in Outlook.
pub(crate) fn avatar_color(from: &str) -> egui::Color32 {
    const PALETTE: [egui::Color32; 6] = [
        egui::Color32::from_rgb(15, 108, 189),
        egui::Color32::from_rgb(0, 130, 120),
        egui::Color32::from_rgb(135, 100, 184),
        egui::Color32::from_rgb(194, 57, 179),
        egui::Color32::from_rgb(202, 80, 16),
        egui::Color32::from_rgb(73, 130, 5),
    ];
    let sum = from
        .bytes()
        .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(usize::from(b)));
    PALETTE[sum % PALETTE.len()]
}

/// The first characters of the body on one line, as the list preview.
pub(crate) fn preview(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let cut: String = text.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

/// `2026-12-01 09:30` or `2026-12-01T09:30:00+01:00` as `01.12.2026`.
pub(crate) fn short_date(date: &str) -> String {
    let day = date.get(..10).unwrap_or(date);
    match day.split('-').collect::<Vec<_>>().as_slice() {
        [y, m, d] if y.len() == 4 => format!("{d}.{m}.{y}"),
        _ => date.to_string(),
    }
}

pub(crate) fn long_date(date: &str) -> String {
    let time = date.get(11..16).filter(|t| t.contains(':'));
    match time {
        Some(t) => format!("{} {t}", short_date(date)),
        None => short_date(date),
    }
}
