//! Against a real mailbox that is there for testing. Makes a mail of its own, moves it about and
//! deletes it again; nothing is sent. Needs a kept sign-in (open the mailbox once in the program) and is run
//! by hand with `scripts\test-mailbox.cmd`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use mailstash_connect::microsoft::TestMail;
use mailstash_connect::{Connection, Keep, Settings, SystemVault, TestRun, all};

fn open(name: &str) -> Box<dyn Connection> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testlauf/verbindung.json");
    let settings = Settings::load(&path);
    let account = settings
        .accounts
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("no mailbox of this name among {}", settings.accounts.len()));
    let connector = all().into_iter().find(|c| c.id() == account.connector).unwrap();
    let keep = Keep {
        vault: Arc::new(SystemVault),
        id: account.id.clone(),
    };
    let cancel = AtomicBool::new(false);
    let no_browser = |_: &str| panic!("no kept sign-in: open the mailbox once in the program");
    let run = TestRun {
        open_browser: &no_browser,
        cancel: &cancel,
    };
    connector.open(&account.values, &run, Some(&keep)).unwrap()
}

fn test_mail(name: &str) -> TestMail {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/testlauf/verbindung.json");
    let settings = Settings::load(&path);
    let account = settings
        .accounts
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .unwrap();
    let keep = Keep {
        vault: Arc::new(SystemVault),
        id: account.id.clone(),
    };
    TestMail::create(&account.connector, &account.values, &keep).unwrap()
}

fn in_inbox(mailbox: &mut dyn Connection, id: &str) -> bool {
    mailbox.fetch(&HashSet::new()).unwrap().iter().any(|m| m.id == id)
}

#[test]
#[ignore = "moves a mail in a real mailbox"]
fn real_mailbox_keeps_the_id_of_a_moved_mail() {
    let name = std::env::var("MAILSTASH_TEST_MAILBOX").unwrap_or_else(|_| "Test".into());
    let mut mailbox = open(&name);
    let folders = mailbox.folders().unwrap();
    println!("folders: {}", folders.len());
    // Folders that mean something to the server are left alone.
    let special = [
        "inbox",
        "gelösch",
        "deleted",
        "junk",
        "spam",
        "entw",
        "draft",
        "gesend",
        "sent",
        "postausgang",
        "outbox",
    ];
    let others: Vec<&String> = folders
        .iter()
        .filter(|f| !special.iter().any(|s| f.to_lowercase().starts_with(s)))
        .collect();
    assert!(
        others.len() >= 2,
        "two ordinary folders are needed, found {}",
        others.len()
    );
    let (first, second) = (others[0], others[1]);

    let own = test_mail(&name);
    let id = own.id.clone();
    assert!(in_inbox(mailbox.as_mut(), &id), "the test mail is in the inbox");

    // As if moved in another program.
    mailbox.move_mail(&id, first).unwrap();
    let gone = !in_inbox(mailbox.as_mut(), &id);
    let found = mailbox.locate(&id);
    println!("found afterwards in: {found:?}");
    // The other folder as the working folder.
    mailbox.work_in(first);
    let listed = in_inbox(mailbox.as_mut(), &id);
    mailbox.work_in("Inbox");
    println!("listed when working in {first}: {listed}");
    // What Mailstash does with a job made before that.
    let again = mailbox.move_mail(&id, second);
    // Back first, so that a failed check leaves nothing behind.
    let back = mailbox.move_mail(&id, "Inbox");
    println!("left the inbox: {gone}");
    println!("moved again with the old id from {first} to {second}: {again:?}");
    println!("back in the inbox: {back:?}");
    back.expect("the mail is in one of the two folders named above: move it back by hand");
    assert!(gone && listed && again.is_ok());
    assert_eq!(found, Ok(Some(first.clone())));
    assert!(in_inbox(mailbox.as_mut(), &id), "found again under the same id");
    drop(own);
    let end = mailbox.locate(&id);
    println!("after removing: {end:?}");
    assert_eq!(end, Ok(Some("Gelöschte Elemente".into())));
}
