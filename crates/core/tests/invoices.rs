//! The invented invoice mails in `samples/rechnungen` (written by the `make_samples` example) run
//! through the real backend, the PDF reader, the invoice reader and the starter rules.

use mailstash_core::invoice::{PaidStatus, analyze};
use mailstash_core::mail::{EmlFolderBackend, MailBackend};
use mailstash_core::rules::RuleSet;

/// Prefix, counted as invoice, paid, net cents, positions.
type Expected = (&'static str, bool, PaidStatus, Option<i64>, &'static [Position]);

/// `(article, quantity, net unit cents)` of one position.
type Position = (&'static str, i64, i64);

#[test]
fn each_invented_invoice_is_read_as_expected() {
    use PaidStatus::{Open, Paid, Unknown};
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/rechnungen");
    let mails = EmlFolderBackend::new(dir).list("Inbox").expect("sample folder");
    let expected: [Expected; 10] = [
        (
            "01",
            true,
            Open,
            Some(14_030),
            &[("", 2, 3_990), ("", 10, 120), ("", 1, 4_850)],
        ),
        (
            "02",
            true,
            Open,
            Some(16_180),
            &[("200431", 1, 14_900), ("200487", 2, 640)],
        ),
        (
            "03",
            true,
            Unknown,
            Some(17_400),
            &[("TBX006", 3, 1_500), ("TBA240", 1, 12_900)],
        ),
        (
            "04",
            true,
            Paid,
            Some(10_500),
            &[("3300781", 1, 5_000), ("3300799", 5, 1_000), ("", 1, 500)],
        ),
        ("05", true, Open, Some(6_490), &[("", 4, 750), ("", 1, 3_490)]),
        // Known gap: with a VAT column the article number and the rate stay in the description and
        // the net total is not found.
        ("06", true, Paid, None, &[("", 2, 420), ("", 1, 3_800)]),
        ("07", true, Unknown, None, &[]),
        ("08", true, Paid, None, &[]),
        ("09", false, Unknown, None, &[]),
        ("10", true, Unknown, None, &[]),
    ];
    assert_eq!(mails.len(), expected.len());
    for (mail, (prefix, is_invoice, paid, net, positions)) in mails.iter().zip(expected) {
        assert!(mail.id.starts_with(prefix), "{}", mail.id);
        let mut inv = analyze(&mail.full_text());
        let verdict = RuleSet::starter().evaluate(mail, &mut inv);
        assert_eq!(verdict.is_invoice, is_invoice, "{prefix} invoice");
        assert_eq!(inv.paid, paid, "{prefix} paid: {:?}", inv.reasons);
        assert_eq!(inv.net_cents, net, "{prefix} net");
        let read: Vec<(&str, i64, i64)> = inv
            .lines
            .iter()
            .map(|l| (l.article.as_deref().unwrap_or(""), l.quantity, l.net_unit_cents))
            .collect();
        assert_eq!(read, positions, "{prefix} positions");
    }
}
