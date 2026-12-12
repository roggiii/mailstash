//! The example mails in `samples/mails` run through the real backend, the invoice reader and the
//! starter rules.

use mailstash_core::invoice::{PaidStatus, analyze};
use mailstash_core::mail::{EmlFolderBackend, Mail, MailBackend};
use mailstash_core::rules::RuleSet;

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
fn each_sample_gets_the_expected_status_net_and_folder() {
    let mails = load();
    // prefix, paid, net cents, line count, suggested folder (only reminders have one: the starter
    // rules name no invoice folders)
    let expected = [
        ("01", PaidStatus::Open, Some(42_700), 2, None),
        ("02", PaidStatus::Paid, Some(4_118), 1, None),
        ("03", PaidStatus::Open, None, 0, Some("Mahnungen")),
        ("04", PaidStatus::Open, Some(100_000), 0, None),
        ("05", PaidStatus::Unknown, Some(8_403), 0, None),
        ("06", PaidStatus::Unknown, None, 0, None),
        ("07", PaidStatus::Paid, Some(172_700), 2, None),
        ("08", PaidStatus::Paid, Some(1_260), 1, None),
        ("09", PaidStatus::Open, Some(10_250), 2, None),
    ];
    for (prefix, paid, net, lines, folder) in expected {
        let mail = by_prefix(&mails, prefix);
        let mut inv = analyze(&mail.full_text());
        let verdict = RuleSet::starter().evaluate(mail, &mut inv);
        assert_eq!(inv.paid, paid, "{prefix} paid: {:?}", inv.reasons);
        assert_eq!(inv.net_cents, net, "{prefix} net");
        assert_eq!(inv.lines.len(), lines, "{prefix} lines");
        assert_eq!(verdict.folder.as_deref(), folder, "{prefix} folder");
    }
}
