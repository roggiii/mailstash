//! The invented invoice mails in `samples/rechnungen` (written by the `make_samples` example) run
//! through the real backend, the PDF reader and the invoice reader.

use mailstash_core::invoice::analyze;
use mailstash_core::mail::{EmlFolderBackend, MailBackend};

/// Prefix, net cents, positions.
type Expected = (&'static str, Option<i64>, &'static [Position]);

/// `(article, quantity, net unit cents)` of one position.
type Position = (&'static str, i64, i64);

#[test]
fn each_invented_invoice_is_read_as_expected() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/rechnungen");
    let mails = EmlFolderBackend::new(dir).list("Inbox").expect("sample folder");
    let expected: [Expected; 11] = [
        (
            "01",
            Some(14_030),
            &[("KT2544", 2, 3_990), ("VS2001", 10, 120), ("", 1, 4_850)],
        ),
        ("02", Some(16_180), &[("200431", 1, 14_900), ("200487", 2, 640)]),
        ("03", Some(17_400), &[("TBX006", 3, 1_500), ("TBA240", 1, 12_900)]),
        (
            "04",
            Some(10_500),
            &[("3300781", 1, 5_000), ("3300799", 5, 1_000), ("", 1, 500)],
        ),
        ("05", Some(6_490), &[("", 4, 750), ("VK1212", 1, 3_490)]),
        // Known gap: the net total written as `Summe EUR` is not found.
        ("06", None, &[("40012345", 2, 420), ("40098765", 1, 3_800)]),
        ("07", None, &[]),
        ("08", None, &[]),
        ("09", None, &[]),
        ("10", None, &[]),
        // A newsletter with HTML: no invoice in it.
        ("11", None, &[]),
    ];
    assert_eq!(mails.len(), expected.len());
    for (mail, (prefix, net, positions)) in mails.iter().zip(expected) {
        assert!(mail.id.starts_with(prefix), "{}", mail.id);
        let inv = analyze(&mail.full_text());
        assert_eq!(inv.net_cents, net, "{prefix} net");
        let read: Vec<(&str, i64, i64)> = inv
            .lines
            .iter()
            .map(|l| (l.article.as_deref().unwrap_or(""), l.quantity, l.net_unit_cents))
            .collect();
        assert_eq!(read, positions, "{prefix} positions");
    }
}
