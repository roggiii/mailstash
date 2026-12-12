//! The example mails in `samples/mails` run through the real backend and the invoice reader.

use mailstash_core::invoice::analyze;
use mailstash_core::mail::{EmlFolderBackend, Mail, MailBackend};

fn load() -> Vec<Mail> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mails");
    EmlFolderBackend::new(dir).list("Inbox").expect("sample folder")
}

fn by_prefix<'a>(mails: &'a [Mail], prefix: &str) -> &'a Mail {
    mails.iter().find(|m| m.id.starts_with(prefix)).expect(prefix)
}

#[test]
fn all_samples_load() {
    assert_eq!(load().len(), 9);
}

#[test]
fn each_sample_gets_the_expected_net_and_positions() {
    let mails = load();
    // prefix, net cents, line count
    let expected = [
        ("01", Some(42_700), 2),
        ("02", Some(4_118), 1),
        ("03", None, 0),
        ("04", Some(100_000), 0),
        ("05", Some(8_403), 0),
        ("06", None, 0),
        ("07", Some(172_700), 2),
        ("08", Some(1_260), 1),
        ("09", Some(10_250), 2),
    ];
    for (prefix, net, lines) in expected {
        let inv = analyze(&by_prefix(&mails, prefix).full_text());
        assert_eq!(inv.net_cents, net, "{prefix} net");
        assert_eq!(inv.lines.len(), lines, "{prefix} lines");
    }
}
