//! The inventory list as a PDF to print or hand on: A4 landscape, the listed positions only.

use std::fmt::Write as _;

use crate::inventory::Inventory;
use crate::invoice::format_cents;

const PAGE: (f32, f32) = (842.0, 595.0);
const SIZE: f32 = 9.0;
const LINE: f32 = 12.0;
const LEFT: f32 = 36.0;
const RIGHT: f32 = PAGE.0 - LEFT;
/// Where the table ends; the page number stands below.
const BOTTOM: f32 = 48.0;

/// Heading, left edge and width of each column. The last one, the price, is set against the right.
const COLUMNS: [(&str, f32, f32); 6] = [
    ("Händler", LEFT, 140.0),
    ("Händlernummer", 184.0, 90.0),
    ("Anzahl", 282.0, 38.0),
    ("Beschreibung", 328.0, 300.0),
    ("Rechnungsnr.", 636.0, 100.0),
    ("Netto Einzel", 740.0, RIGHT - 740.0),
];

/// How wide a character of Helvetica is, in font sizes. Digits and what stands in an amount are
/// exact, so that prices line up; the rest is estimated generously, so that no column overflows.
fn width_of(c: char) -> f32 {
    match c {
        '0'..='9' | '€' => 0.556,
        '.' | ',' | ' ' | ':' | ';' | '!' | '/' => 0.278,
        'i' | 'j' | 'l' | '\'' | '|' => 0.23,
        '-' | '(' | ')' | 'f' | 't' | 'r' | 'I' => 0.34,
        'm' | 'M' | 'W' => 0.89,
        'w' | '%' | '@' => 0.93,
        c if c.is_uppercase() => 0.73,
        _ => 0.57,
    }
}

fn width(text: &str) -> f32 {
    text.chars().map(width_of).sum::<f32>() * SIZE
}

/// Breaks the text into lines no wider than `max`; a word that is wider by itself is cut.
fn wrap(text: &str, max: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("never empty");
        if !line.is_empty() {
            if width(line) + width(" ") + width(word) <= max {
                line.push(' ');
                line.push_str(word);
                continue;
            }
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().expect("never empty");
            if !line.is_empty() && width(line) + width_of(c) * SIZE > max {
                lines.push(String::new());
            }
            lines.last_mut().expect("never empty").push(c);
        }
    }
    lines
}

/// Appends one piece of text in the PDF's WinAnsi encoding, escaped for a literal string.
fn put(page: &mut Vec<u8>, bold: bool, x: f32, y: f32, text: &str) {
    let font = if bold { "F2" } else { "F1" };
    page.extend(format!("BT /{font} {SIZE} Tf 1 0 0 1 {x:.1} {y:.1} Tm (").into_bytes());
    for c in text.chars() {
        let byte = match c {
            '€' => 0x80,
            '„' => 0x84,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '–' => 0x96,
            c if c.is_control() => b' ',
            c => u8::try_from(u32::from(c)).unwrap_or(b'?'),
        };
        if matches!(byte, b'(' | b')' | b'\\') {
            page.push(b'\\');
        }
        page.push(byte);
    }
    page.extend_from_slice(b") Tj ET\n");
}

fn rule(page: &mut Vec<u8>, y: f32) {
    page.extend(format!("0.6 G 0.5 w {LEFT} {y:.1} m {RIGHT} {y:.1} l S\n").into_bytes());
}

/// The content of each page: title, column headings and the rows that fit.
fn pages(inventory: &Inventory, stamp: &str) -> Vec<Vec<u8>> {
    let start = |page: &mut Vec<u8>| {
        put(
            page,
            true,
            LEFT,
            PAGE.1 - 40.0,
            &format!("Inventarliste – Stand {stamp}"),
        );
        for (heading, x, w) in COLUMNS {
            let x = if heading == "Netto Einzel" {
                x + w - width(heading)
            } else {
                x
            };
            put(page, true, x, PAGE.1 - 64.0, heading);
        }
        rule(page, PAGE.1 - 69.0);
        PAGE.1 - 82.0
    };
    let mut done = Vec::new();
    let mut page = Vec::new();
    let mut y = start(&mut page);
    for item in inventory.listed() {
        let price = format!("{} €", format_cents(item.net_unit_cents));
        let quantity = item.quantity.to_string();
        let cells = [
            &item.supplier,
            &item.article,
            &quantity,
            &item.description,
            &item.invoice_number,
            &price,
        ];
        let cells: Vec<Vec<String>> = cells.iter().zip(COLUMNS).map(|(c, col)| wrap(c, col.2)).collect();
        let rows = cells.iter().map(Vec::len).max().unwrap_or(1);
        // A row is not split over two pages, unless it is higher than a whole one.
        #[allow(clippy::cast_precision_loss)]
        let height = rows as f32 * LINE;
        if y - height + LINE < BOTTOM && height < PAGE.1 - 82.0 - BOTTOM {
            done.push(std::mem::take(&mut page));
            y = start(&mut page);
        }
        for n in 0..rows {
            if y < BOTTOM {
                done.push(std::mem::take(&mut page));
                y = start(&mut page);
            }
            for (column, (lines, (heading, x, w))) in cells.iter().zip(COLUMNS).enumerate() {
                let Some(line) = lines.get(n) else { continue };
                let right = column == 2 || heading == "Netto Einzel";
                let x = if right { x + w - width(line) } else { x };
                put(&mut page, false, x, y, line);
            }
            y -= LINE;
        }
        rule(&mut page, y + 7.0);
        y -= 4.0;
    }
    done.push(page);
    let count = done.len();
    for (n, page) in done.iter_mut().enumerate() {
        let text = format!("Seite {} von {count}", n + 1);
        put(page, false, RIGHT - width(&text), 28.0, &text);
    }
    done
}

/// The listed positions as a PDF; `stamp` is the date and time shown in the title.
pub fn to_pdf(inventory: &Inventory, stamp: &str) -> Vec<u8> {
    let contents = pages(inventory, stamp);
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes()
    };
    let ids: Vec<usize> = (0..contents.len()).map(|i| 5 + i * 2).collect();
    let kids: String = ids.iter().map(|id| format!("{id} 0 R ")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", contents.len()).into_bytes(),
        font("Helvetica"),
        font("Helvetica-Bold"),
    ];
    for (content, id) in contents.iter().zip(&ids) {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                PAGE.0,
                PAGE.1,
                id + 1
            )
            .into_bytes(),
        );
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.extend_from_slice(content);
        stream.extend_from_slice(b"\nendstream");
        objects.push(stream);
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(tail, "{offset:010} 00000 n ");
    }
    let _ = write!(
        tail,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.extend(tail.into_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::InventoryItem;

    fn item(description: &str, skipped: bool) -> InventoryItem {
        InventoryItem {
            mail_id: "m".into(),
            supplier: "Händler (Süd)".into(),
            article: "A-1".into(),
            invoice_number: "R1".into(),
            date: "2026-12-07".into(),
            description: description.into(),
            quantity: 2,
            net_unit_cents: 123_450,
            net_total_cents: 246_900,
            skipped,
            manual: false,
        }
    }

    #[test]
    fn the_pdf_lists_what_is_not_struck_through() {
        let list = Inventory {
            items: vec![item("Torschloss", false), item("Versand", true)],
        };
        let data = to_pdf(&list, "12.12.2026 15:00");
        assert_eq!(crate::pdf::page_count(&data), 1);
        let text = pdf_extract::extract_text_from_mem(&data).expect("readable");
        for wanted in ["Torschloss", "Händler (Süd)", "1.234,50", "12.12.2026"] {
            assert!(text.contains(wanted), "{wanted}: {text}");
        }
        assert!(!text.contains("Versand"), "{text}");
    }

    #[test]
    fn a_long_list_goes_onto_more_pages_and_long_texts_wrap() {
        let long = "Wandgehäuse aus Stahlblech mit Montageplatte ".repeat(6);
        let list = Inventory {
            items: vec![item(&long, false); 40],
        };
        assert!(crate::pdf::page_count(&to_pdf(&list, "heute")) > 1);
        assert!(wrap(&long, 300.0).iter().all(|line| width(line) <= 300.0));
        assert!(wrap(&"x".repeat(200), 40.0).iter().all(|line| width(line) <= 40.0));
    }
}
