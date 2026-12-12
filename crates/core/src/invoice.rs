//! Invoice reading: invoice number, net/gross totals and line items.
//!
//! Amounts are `i64` cents so nothing is lost to floating point. The rules read German invoices
//! (`1.234,56`, `Netto`, `bereits bezahlt`). Everything uncertain stays `None`/`Unknown` instead of
//! being guessed; the person decides, and the decision is logged for later learning.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineItem {
    /// The dealer's article number ("Händlernummer"), if the invoice shows one.
    #[serde(default)]
    pub article: Option<String>,
    pub quantity: i64,
    pub description: String,
    pub net_unit_cents: i64,
    pub net_total_cents: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invoice {
    pub number: Option<String>,
    pub net_cents: Option<i64>,
    pub gross_cents: Option<i64>,
    pub lines: Vec<LineItem>,
    /// Short notes on why something was read the way it was, shown next to the result.
    pub reasons: Vec<String>,
}

/// Parses `1.234,56`, `1234,56`, `1,234.56` and `12.5` into cents. `None` if it is not an amount.
pub fn parse_amount_cents(text: &str) -> Option<i64> {
    let t: String = text
        .trim()
        .trim_end_matches(['€', ' '])
        .trim_end_matches("EUR")
        .trim()
        .to_string();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    let last_sep = t.rfind(['.', ',']);
    let (int_part, frac_part) = match last_sep {
        // The last separator is a decimal separator when 1-2 digits follow it.
        Some(i) if t.len() - i - 1 <= 2 && t.len() - i - 1 > 0 => (&t[..i], &t[i + 1..]),
        _ => (t.as_str(), ""),
    };
    let digits: String = int_part.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let whole: i64 = digits.parse().ok()?;
    let frac: i64 = match frac_part.len() {
        0 => 0,
        1 => frac_part.parse::<i64>().ok()? * 10,
        _ => frac_part.parse().ok()?,
    };
    whole.checked_mul(100)?.checked_add(frac)
}

/// An amount: `1.234,56`, `1234,56`, `89`. Spaces and dots group thousands, never line breaks.
const AMOUNT: &str = r"\d{1,3}(?:[. ]\d{3})*(?:,\d{1,2})?|\d+(?:,\d{1,2})?";

static NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)rechnungs?[ \t]*(?:nummer|nr\.?|-nr\.?)[ \t]*[:.]?[ \t]*([A-Za-z0-9][A-Za-z0-9/_-]*)")
        .expect("valid regex")
});
/// `Rechnung RE90012345` and `Rechnung 2026-5521`: the number follows the word without a label.
static NUMBER_AFTER_WORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\brechnung[ \t]+([A-Za-z]{1,4}[-/ ]?\d{4,}[A-Za-z0-9/_-]*|\d{4}[-/]\d{2,}[A-Za-z0-9/_-]*)")
        .expect("valid regex")
});
/// A bare `RE` number anywhere (`RE90012345`): the usual shape of an invoice number.
static NUMBER_RE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(RE[-/]?\d{5,}[A-Za-z0-9/_-]*)").expect("valid regex"));

// Totals are read from one line only: PDF text often puts the next line's value (e.g. the VAT)
// right after a label, so looking across lines would pick the wrong number.
static NET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:summe[ \t]+netto|nettobetrag|netto(?:summe)?|zwischensumme)[ \t]*(?:\([^)\n]*\))?[ \t]*[:=]?[ \t]*(?:eur|€)?[ \t]*({AMOUNT})"
    ))
    .expect("valid regex")
});
/// The value before the label, as in `35,00 €Betrag Netto`.
static NET_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)({AMOUNT})[ \t]*(?:€|eur)[ \t]*(?:betrag[ \t]+)?netto(?:betrag|summe)?\b"
    ))
    .expect("valid regex")
});
static GROSS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)(?:rechnungsbetrag|gesamtbetrag|bruttobetrag|brutto(?:summe)?|endbetrag|summe[ \t]+brutto)[ \t]*(?:\([^)\n]*\))?[ \t]*[:=]?[ \t]*(?:eur|€)?[ \t]*({AMOUNT})"
    ))
    .expect("valid regex")
});
static GROSS_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)({AMOUNT})[ \t]*(?:€|eur)[ \t]*(?:rechnungsbetrag|gesamtbetrag|bruttobetrag|brutto(?:summe)?|endbetrag|summe[ \t]+brutto)"
    ))
    .expect("valid regex")
});
static VAT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:mwst|ust|umsatzsteuer)\.?\s*[:(]?\s*(7|19)\s*(?:,0+)?\s*%").expect("valid regex")
});
static LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    // [position] quantity [unit] description, unit net, total net:
    // `2 x Dockingstation  89,00  178,00 EUR` and `1 1 Stk. TBX006 15,00 € 15,00 €`
    Regex::new(&format!(
        r"(?mi)^[ \t]*(?:\d{{1,3}}[ \t]+)?(\d{{1,4}})[ \t]*(?:x|stk\.?|st\.?|pcs\.?|stück)?[ \t]+(\S.*?\S)[ \t]+(?:eur[ \t]*)?({AMOUNT})[ \t]*(?:eur|€)?[ \t]+(?:eur[ \t]*)?({AMOUNT})[ \t]*(?:eur|€)?[ \t]*$"
    ))
    .expect("valid regex")
});
/// The same position with the prices in front (order confirmations): unit net, total net, position,
/// quantity, unit, description: `15,00 €15,00 €1 1 Stk. TBX006`.
static REVERSED_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?mi)^[ \t]*({AMOUNT})[ \t]*(?:€|eur)[ \t]*({AMOUNT})[ \t]*(?:€|eur)[ \t]*\d{{1,3}}[ \t]+(\d{{1,4}})[ \t]*(?:x|stk\.?|st\.?|pcs\.?|stück)?[ \t]+(\S.*?)[ \t]*$"
    ))
    .expect("valid regex")
});
/// Lines after a position that are not a description: totals, the next position, page footers.
static DETAIL_STOP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\d|\d+,\d{2}|netto|brutto|mwst|\bust\b|summe|gesamt|übertrag|zahlbar|total|seite \d|iban|rechnung",
    )
    .expect("valid regex")
});

/// `7700012 12.11.2026 1 Stk 150,00€ 150,00€ 101`: delivery note, date, quantity, unit prices.
static PRICE_B_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^[ \t]*\d{{5,}}[ \t]+\d{{2}}\.\d{{2}}\.\d{{4}}[ \t]+(\d{{1,4}})[ \t]*(?:stk\.?|st\.?|stück)[ \t]+({AMOUNT})[ \t]*(?:€|eur)[ \t]+({AMOUNT})[ \t]*(?:€|eur)(?:[ \t]+\d+)?[ \t]*$"
    ))
    .expect("valid regex")
});
/// `1 200431 Wandgehäuse KASTOR 604021 -`: position, article number, description.
static HEAD_B_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[ \t]*\d{1,3}[ \t]+(\d{4,})[ \t]+(\S.*?)[ \t]*-?[ \t]*$").expect("valid regex"));
/// Lines of a position's text that are not part of its description (weight, origin, customs number).
static B_NOISE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:gewicht|ursprungsland|zolltarifnummer|ihr zeichen|ihr beleg|lieferschein)\b")
        .expect("valid regex")
});
/// Where the text of a position ends: totals, a page footer or the bank details.
static B_END_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)netto|brutto|mwst|\bust\b|summe|übertrag|zahlbar|seite \d|iban").expect("valid regex")
});
/// `5 Stück 9,90 € 19 % 49,50 €`: quantity, gross unit price, VAT rate, gross total.
static PRICE_C_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^[ \t]*(\d{{1,4}})[ \t]*(?:stück|stk\.?)[ \t]+({AMOUNT})[ \t]*(?:€|eur)[ \t]+(\d{{1,2}})[ \t]*%[ \t]+({AMOUNT})[ \t]*(?:€|eur)[ \t]*$"
    ))
    .expect("valid regex")
});
/// `2 Versandkosten 1 4,70 € 19 % 4,70 €`: the same on one line, with position and description.
static ONE_LINE_C_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^[ \t]*\d{{1,3}}[ \t]+(\S.*?)[ \t]+(\d{{1,4}})[ \t]+({AMOUNT})[ \t]*(?:€|eur)[ \t]+(\d{{1,2}})[ \t]*%[ \t]+({AMOUNT})[ \t]*(?:€|eur)[ \t]*$"
    ))
    .expect("valid regex")
});
static HEAD_C_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[ \t]*\d{1,3}[ \t]+(\S.*)$").expect("valid regex"));
static ARTICLE_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)art(?:ikel)?\.?-?[ \t]*(?:nr|nummer)\.?[ \t]*:?[ \t]*(\S+)").expect("valid regex")
});

/// An article code looks like `TBX006` or `TRH2/3`: letters (upper case) and digits, no spaces.
fn is_article_code(word: &str) -> bool {
    word.len() >= 4
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(char::is_alphabetic)
        && !word.chars().any(char::is_lowercase)
        && word.chars().all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
}

/// Splits a leading article code off a description (`TBX006 Montageset` → code, rest).
fn split_article(description: &str) -> (Option<String>, String) {
    let mut words = description.split_whitespace();
    match words.next() {
        Some(first) if is_article_code(first) => (Some(first.to_string()), words.collect::<Vec<_>>().join(" ")),
        _ => (None, description.trim().to_string()),
    }
}

/// A VAT column between description and prices: `… 12-polig 19,00%`.
static VAT_COLUMN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ \t]+\d{1,2}(?:,\d+)?[ \t]*%$").expect("valid regex"));

/// Splits a position's text into article number and description. In a table with a VAT column the
/// rate is not part of the description, and a long number in front is the article number.
fn split_columns(text: &str) -> (Option<String>, String) {
    if let Some(rate) = VAT_COLUMN_RE.find(text) {
        let text = &text[..rate.start()];
        if let Some((number, rest)) = text.split_once(char::is_whitespace)
            && number.len() >= 6
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            return (Some(number.to_string()), rest.trim().to_string());
        }
        return split_article(text);
    }
    split_article(text)
}

/// Gross to net for a VAT rate in percent, rounded to the cent.
fn net_from_gross(gross: i64, rate: i64) -> i64 {
    (gross * 100 + (100 + rate) / 2) / (100 + rate)
}

/// Positions that span several lines (two layouts seen in real invoices): a head line with the
/// description and a price line a few lines further down.
fn block_lines(text: &str) -> Vec<LineItem> {
    let lines: Vec<&str> = text.lines().collect();
    let mut items = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(price) = PRICE_B_RE.captures(line) {
            let head = (1..=2)
                .filter_map(|back| i.checked_sub(back))
                .map(|j| lines[j])
                .find(|l| !l.trim().is_empty())
                .and_then(|l| HEAD_B_RE.captures(l));
            let (Some(head), Some(unit), Some(total), Ok(quantity)) = (
                head,
                parse_amount_cents(&price[2].replace(' ', "")),
                parse_amount_cents(&price[3].replace(' ', "")),
                price[1].parse::<i64>(),
            ) else {
                continue;
            };
            let title = head[2].trim().trim_end_matches('-').trim().to_string();
            let detail = block_b_detail(&lines, i);
            items.push(LineItem {
                article: Some(head[1].to_string()),
                quantity,
                description: if detail.is_empty() {
                    title
                } else {
                    format!("{title} – {detail}")
                },
                net_unit_cents: unit,
                net_total_cents: total,
            });
        } else if let Some(c) = PRICE_C_RE.captures(line) {
            // Walk up to the head line, over at most three description / article lines.
            let mut head_at = None;
            for back in 1..=4 {
                let Some(j) = i.checked_sub(back) else { break };
                if lines[j].trim().is_empty() {
                    break;
                }
                if HEAD_C_RE.is_match(lines[j]) {
                    head_at = Some(j);
                }
            }
            let Some(j) = head_at else { continue };
            let mut article = None;
            let mut parts: Vec<String> = Vec::new();
            for (k, l) in lines[j..i].iter().enumerate() {
                let l = if k == 0 {
                    HEAD_C_RE
                        .captures(l)
                        .map_or(*l, |h| h.get(1).map_or("", |m| m.as_str()))
                } else {
                    l
                };
                if let Some(a) = ARTICLE_LABEL_RE.captures(l) {
                    article = Some(a[1].to_string());
                } else {
                    parts.push(l.trim().to_string());
                }
            }
            if let (Ok(quantity), Some(gross_unit), Some(gross_total), Ok(rate)) = (
                c[1].parse::<i64>(),
                parse_amount_cents(&c[2].replace(' ', "")),
                parse_amount_cents(&c[4].replace(' ', "")),
                c[3].parse::<i64>(),
            ) {
                items.push(LineItem {
                    article,
                    quantity,
                    description: parts.join(" "),
                    net_unit_cents: net_from_gross(gross_unit, rate),
                    net_total_cents: net_from_gross(gross_total, rate),
                });
            }
        } else if let Some(c) = ONE_LINE_C_RE.captures(line)
            && let (Ok(quantity), Some(gross_unit), Some(gross_total), Ok(rate)) = (
                c[2].parse::<i64>(),
                parse_amount_cents(&c[3].replace(' ', "")),
                parse_amount_cents(&c[5].replace(' ', "")),
                c[4].parse::<i64>(),
            )
        {
            items.push(LineItem {
                article: None,
                quantity,
                description: c[1].trim().to_string(),
                net_unit_cents: net_from_gross(gross_unit, rate),
                net_total_cents: net_from_gross(gross_total, rate),
            });
        }
    }
    items
}

/// The description text below the price line of a position in the layout with the article number
/// on the head line: the lines up to the next position, without weight, origin and customs lines
/// and without the shipping note between `***`.
fn block_b_detail(lines: &[&str], price_at: usize) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for line in &lines[price_at + 1..] {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if HEAD_B_RE.is_match(line) || PRICE_B_RE.is_match(line) || B_END_RE.is_match(line) || kept.len() >= 12 {
            break;
        }
        if B_NOISE_RE.is_match(line) {
            continue;
        }
        kept.push(line);
    }
    let text = kept
        .join(" ")
        .replace("<br />", " ")
        .replace("<br/>", " ")
        .replace("<br>", " ");
    // `***Möglicherweise Versand per Spedition ...***` is a shipping note, not the article.
    let text = match text.find("***") {
        Some(start) => text[..start].to_string(),
        None => text,
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn capture_cents(re: &Regex, text: &str) -> Option<i64> {
    re.captures_iter(text)
        .filter_map(|c| parse_amount_cents(&c[1].replace(' ', "")))
        .last()
}

/// The (at most two) description lines that follow a position, until a blank line or a total.
fn detail_lines(text: &str, after: usize) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text[after..].lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.chars().count() > 100 || DETAIL_STOP_RE.is_match(line) || out.len() >= 2 {
            break;
        }
        out.push(line);
    }
    out.join(" ")
}

/// Reads number, amounts and line items from mail body plus attachment text.
pub fn analyze(text: &str) -> Invoice {
    // Mails and PDFs mix `\r\n` and `\n`; every pattern below works on `\n` only.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.as_str();
    let number = [&*NUMBER_RE, &*NUMBER_AFTER_WORD_RE, &*NUMBER_RE_PREFIX_RE]
        .iter()
        .find_map(|re| re.captures(text).map(|c| c[1].trim().to_string()));
    let mut inv = Invoice {
        number,
        ..Invoice::default()
    };

    inv.net_cents = capture_cents(&NET_RE, text).or_else(|| capture_cents(&NET_BEFORE_RE, text));
    inv.gross_cents = capture_cents(&GROSS_RE, text).or_else(|| capture_cents(&GROSS_BEFORE_RE, text));
    if inv.net_cents.is_none()
        && let (Some(gross), Some(vat)) = (inv.gross_cents, VAT_RE.captures(text))
    {
        let rate: i64 = vat[1].parse().unwrap_or(19);
        // net = gross / (1 + rate), rounded to the nearest cent.
        let net = (gross * 100 + (100 + rate) / 2) / (100 + rate);
        inv.net_cents = Some(net);
        inv.reasons.push(format!("Netto aus Brutto berechnet ({rate} % MwSt)"));
    }

    // Prices after the description (invoices) or in front of it (order confirmations).
    let in_order = LINE_RE.captures_iter(text).map(|c| {
        (
            c.get(0).map_or(0, |m| m.end()),
            c[1].to_string(),
            c[3].to_string(),
            c[4].to_string(),
            c[2].to_string(),
        )
    });
    let reversed = REVERSED_LINE_RE.captures_iter(text).map(|c| {
        (
            c.get(0).map_or(0, |m| m.end()),
            c[3].to_string(),
            c[1].to_string(),
            c[2].to_string(),
            c[4].to_string(),
        )
    });
    let mut found: Vec<_> = in_order.chain(reversed).collect();
    found.sort_by_key(|f| f.0);
    for (end, quantity, unit, total, rest) in found {
        let (Ok(quantity), Some(unit), Some(total)) = (
            quantity.parse::<i64>(),
            parse_amount_cents(&unit.replace(' ', "")),
            parse_amount_cents(&total.replace(' ', "")),
        ) else {
            continue;
        };
        let detail = detail_lines(text, end);
        let (article, rest) = split_columns(&rest);
        let description = match (rest.is_empty(), detail.is_empty()) {
            // Only an article code: the lines below it are the description.
            (true, false) => detail,
            (true, true) => article.clone().unwrap_or_default(),
            (false, true) => rest,
            (false, false) => format!("{rest} – {detail}"),
        };
        inv.lines.push(LineItem {
            article,
            quantity,
            description,
            net_unit_cents: unit,
            net_total_cents: total,
        });
    }
    inv.lines.extend(block_lines(text));
    inv
}

/// Euro text with German formatting, e.g. `12345` → `123,45`.
pub fn format_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    let whole = (abs / 100).to_string();
    let mut grouped = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    format!("{sign}{grouped},{:02}", abs % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_in_german_and_english_notation() {
        assert_eq!(parse_amount_cents("1.234,56"), Some(123_456));
        assert_eq!(parse_amount_cents("89,00"), Some(8_900));
        assert_eq!(parse_amount_cents("89"), Some(8_900));
        assert_eq!(parse_amount_cents("1,234.56"), Some(123_456));
        assert_eq!(parse_amount_cents("1.234"), Some(123_400));
        assert_eq!(parse_amount_cents("12,5 €"), Some(1_250));
        assert_eq!(parse_amount_cents("abc"), None);
        assert_eq!(parse_amount_cents(""), None);
    }

    #[test]
    fn formats_cents_german() {
        assert_eq!(format_cents(123_456), "1.234,56");
        assert_eq!(format_cents(5), "0,05");
        assert_eq!(format_cents(-1_000), "-10,00");
    }

    const OPEN_INVOICE: &str = "Rechnungsnummer: RE-2025-0815\n\
Menge  Bezeichnung  Einzelpreis  Gesamt\n\
2 x Dockingstation USB-C    89,00    178,00 EUR\n\
1 Monitor 27 Zoll    249,00    249,00 EUR\n\
Nettobetrag: 427,00 EUR\n\
MwSt 19%: 81,13 EUR\n\
Rechnungsbetrag: 508,13 EUR\n\
Zahlbar bis 31.12.2025 ohne Abzug.";

    #[test]
    fn open_invoice_with_lines_and_net() {
        let inv = analyze(OPEN_INVOICE);
        assert_eq!(inv.number.as_deref(), Some("RE-2025-0815"));
        assert_eq!(inv.net_cents, Some(42_700));
        assert_eq!(inv.gross_cents, Some(50_813));
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(inv.lines[0].quantity, 2);
        assert_eq!(inv.lines[0].description, "Dockingstation USB-C");
        assert_eq!(inv.lines[0].net_unit_cents, 8_900);
        assert_eq!(inv.lines[0].net_total_cents, 17_800);
    }

    #[test]
    fn net_is_derived_from_gross_when_only_gross_and_vat_are_given() {
        let inv = analyze("Gesamtbetrag: 119,00 EUR inkl. MwSt 19%");
        assert_eq!(inv.net_cents, Some(10_000));
        assert!(inv.reasons.iter().any(|r| r.contains("aus Brutto")));
    }

    #[test]
    fn plain_text_is_unknown_and_empty() {
        let inv = analyze("Hallo, anbei der Newsletter.");
        assert_eq!(inv, Invoice::default());
    }

    #[test]
    fn line_items_with_single_space_columns_are_read() {
        let inv = analyze("3 x USB-Kabel 2 m 4,20 12,60 EUR\n1 Monitor 27 Zoll 249,00 249,00 EUR");
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(inv.lines[0].description, "USB-Kabel 2 m");
        assert_eq!(inv.lines[0].net_total_cents, 1_260);
        assert_eq!(inv.lines[1].description, "Monitor 27 Zoll");
        assert_eq!(inv.lines[1].net_unit_cents, 24_900);
    }

    /// The text of an invented supplier PDF as the reader sees it: values stand before their labels and
    /// the position has a position number, a unit and a description on the next lines.
    const SUPPLIER_PDF: &str = "Rechnung RE90012345\n\
1 1 Stk. TBX006 15,00 € 15,00 €\n\
Montageset für TRH2/3 und TRHA1,\n\
mit 4 Winkeln und Kleinteilen\n\
\n\
2 1 Porto 20,00 € 20,00 €\n\
Versand per Paket\n\
Übertrag 35,00 €\n\
35,00 € Übertrag\n\
Rechnung RE90012345 vom 11.12.2026 Seite 2 von 2\n\
41,65 €Gesamtbetrag\n\
6,65 €\n\
35,00 €Betrag Netto\n\
MwSt19 %\n\
Zahlungbedingungen:  Netto innerhalb von 14 Tagen (bis zum 25.12.2026): 41,65 EUR/ net 14 days";

    #[test]
    fn invoice_number_without_the_word_number() {
        assert_eq!(analyze(SUPPLIER_PDF).number.as_deref(), Some("RE90012345"));
        assert_eq!(
            analyze("Rechnung 2026-5521\nBetrag").number.as_deref(),
            Some("2026-5521")
        );
        assert_eq!(
            analyze("Ihre Unterlagen: RE-123456 anbei").number.as_deref(),
            Some("RE-123456")
        );
        // Plain words after "Rechnung" are not numbers.
        assert_eq!(analyze("Rechnung Dezember\nRechnungsanschrift: Weg 1").number, None);
    }

    #[test]
    fn totals_that_stand_before_their_label_and_no_guessing_across_lines() {
        let inv = analyze(SUPPLIER_PDF);
        assert_eq!(inv.net_cents, Some(3_500));
        assert_eq!(inv.gross_cents, Some(4_165));
        // The VAT amount on the line after the label is not taken as the gross total.
        assert!(inv.reasons.iter().all(|r| !r.contains("aus Brutto")));
    }

    #[test]
    fn positions_with_position_number_unit_and_description_lines() {
        let inv = analyze(SUPPLIER_PDF);
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(inv.lines[0].quantity, 1);
        assert_eq!(inv.lines[0].net_total_cents, 1_500);
        assert_eq!(inv.lines[0].article.as_deref(), Some("TBX006"));
        assert_eq!(
            inv.lines[0].description,
            "Montageset für TRH2/3 und TRHA1, mit 4 Winkeln und Kleinteilen"
        );
        assert_eq!(inv.lines[1].article, None);
        assert_eq!(inv.lines[1].description, "Porto – Versand per Paket");
        assert_eq!(inv.lines[1].net_unit_cents, 2_000);
    }

    #[test]
    fn windows_line_endings_do_not_break_the_line_items() {
        let inv = analyze(&OPEN_INVOICE.replace('\n', "\r\n"));
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(inv.net_cents, Some(42_700));
    }

    #[test]
    fn positions_with_article_number_on_the_head_line_and_prices_below() {
        let text = "1 200431 Wandgehäuse KASTOR 604021 -\n\
7700012 12.11.2026 1 Stk 150,00€ 150,00€ 101\n\
\n\
Gewicht: 8,4000 kg\n\
2 200500 Kabelkanal 25x25\n\
7700013 12.11.2026 2 Stk 34,10€ 68,20€ 101\n";
        let inv = analyze(text);
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(inv.lines[0].article.as_deref(), Some("200431"));
        assert_eq!(inv.lines[0].description, "Wandgehäuse KASTOR 604021");
        assert_eq!((inv.lines[0].quantity, inv.lines[0].net_unit_cents), (1, 15_000));
        assert_eq!((inv.lines[1].quantity, inv.lines[1].net_total_cents), (2, 6_820));
    }

    #[test]
    fn the_whole_text_of_a_position_is_the_description_without_weight_origin_and_shipping_note() {
        let text = "1 200431 Wandgehäuse KASTOR 604021 -\n\
7700012 12.11.2026 1 Stk 150,00€ 150,00€ 101\n\
\n\
Gewicht: 8,4000 kg / 8,4000 kg\n\
\n\
Ursprungsland: FI\n\
Zolltarifnummer: 85.381.000\n\
\n\
Wandgehäuse, Deckel blau, Schnappverschluss, Scharniere links, 500 x 300 x 150 mm\n\
(H x B x T), Kunststoff, Schutzart: IP54, Temperaturbereich: -20...60 °C, inkl. Dübel und\n\
Montageplatte<br /><br />***Möglicherweise Versand per Spedition bei Sendungen über 30 kg\n\
oder wenn ein stehender Transport erforderlich ist.***\n\
\n\
2 200487 Schlosseinsatz KASTOR S 1242 -\n\
7700013 12.11.2026 2 Stk 34,10€ 68,20€ 101\n";
        let inv = analyze(text);
        assert_eq!(inv.lines.len(), 2);
        assert_eq!(
            inv.lines[0].description,
            "Wandgehäuse KASTOR 604021 – Wandgehäuse, Deckel blau, Schnappverschluss, \
Scharniere links, 500 x 300 x 150 mm (H x B x T), Kunststoff, Schutzart: IP54, \
Temperaturbereich: -20...60 °C, inkl. Dübel und Montageplatte"
        );
        // The second position has no text of its own below it.
        assert_eq!(inv.lines[1].description, "Schlosseinsatz KASTOR S 1242");
        assert_eq!(inv.lines[1].quantity, 2);
    }

    #[test]
    fn gross_positions_with_a_vat_rate_are_converted_to_net() {
        let text = "1 BEISPIEL Akkupack 7,4V 2000mAh\n\
Typ B + Ladekabel\n\
Art.-Nr.: 11-AB\n\
5 Stück 9,90 € 19 % 49,50 €\n\
\n\
2 Versandkosten 1 4,70 € 19 % 4,70 €\n\
\n\
Nettobetrag (19 % MwSt.) 45,55 €\n";
        let inv = analyze(text);
        assert_eq!(inv.lines.len(), 2);
        let first = &inv.lines[0];
        assert_eq!(first.article.as_deref(), Some("11-AB"));
        assert_eq!(first.description, "BEISPIEL Akkupack 7,4V 2000mAh Typ B + Ladekabel");
        assert_eq!(
            (first.quantity, first.net_unit_cents, first.net_total_cents),
            (5, 832, 4_160)
        );
        assert_eq!(
            (inv.lines[1].description.as_str(), inv.lines[1].net_total_cents),
            ("Versandkosten", 395)
        );
        assert_eq!(inv.net_cents, Some(4_555));
    }

    #[test]
    fn article_codes_are_told_from_ordinary_words() {
        assert!(is_article_code("TBX006"));
        assert!(is_article_code("TRH2/3"));
        assert!(!is_article_code("USB-C"));
        assert!(!is_article_code("Dockingstation"));
        assert!(!is_article_code("2026"));
        assert_eq!(
            split_article("TBX006 Montageset"),
            (Some("TBX006".into()), "Montageset".into())
        );
        assert_eq!(split_article("Porto"), (None, "Porto".into()));
    }

    #[test]
    fn an_order_confirmation_with_the_prices_in_front_gives_the_same_positions() {
        let text = "ID-Nr.: 10000\n\n15,00 €15,00 €1 1 Stk. TBX006\nMontageset für TRH2/3 und TRHA1,\nmit 4 Winkeln und Kleinteilen\n\n00000000 DE 0,10 YESZolltarif-Nr.: Ursprung: Gew.: Kg Präf.:\n 20,00 €20,00 €2 1 Porto\nVersand per Paket\n 41,65 €Gesamtbetrag\n 6,65 €\n35,00 €Betrag Netto\n";
        let inv = analyze(text);
        assert_eq!(inv.lines.len(), 2, "{:?}", inv.lines);
        assert_eq!(inv.lines[0].article.as_deref(), Some("TBX006"));
        assert_eq!((inv.lines[0].quantity, inv.lines[0].net_unit_cents), (1, 1_500));
        assert!(
            inv.lines[0].description.starts_with("Montageset"),
            "{}",
            inv.lines[0].description
        );
        assert_eq!(inv.lines[1].description, "Porto – Versand per Paket");
        assert_eq!(inv.lines.iter().map(|l| l.net_total_cents).sum::<i64>(), 3_500);
        assert_eq!(inv.net_cents, Some(3_500));
    }
}
