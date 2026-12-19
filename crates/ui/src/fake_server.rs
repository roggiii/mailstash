//! A mailbox with invented mails that answers slowly, for trying out what takes time: the bar,
//! stopping a fetch, the next batch of mails and running many jobs. It is offered by debug builds
//! and with `--simulate_mails`, and goes the same way a real server does.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use mailstash_connect::{Connection, Fetched, Progress};

/// How many mails the server has in all.
const MAILS: usize = 2000;
/// How long it takes to read or to move one mail.
const PAUSE: Duration = Duration::from_millis(100);
const FOLDERS: [&str; 3] = ["Inbox", "Rechnungen", "Archiv"];

/// The name the mailbox has in the list and in the log.
pub(crate) const NAME: &str = "Test-Server";

pub(crate) struct FakeServer {
    folder: String,
    limit: usize,
    progress: Option<Arc<Progress>>,
    /// Mails that were moved: where they are now.
    moved: HashMap<String, String>,
    pause: Duration,
}

impl FakeServer {
    pub(crate) fn new() -> Self {
        Self::with_pause(PAUSE)
    }

    fn with_pause(pause: Duration) -> Self {
        Self {
            folder: "Inbox".into(),
            limit: mailstash_connect::BATCH,
            progress: None,
            moved: HashMap::new(),
            pause,
        }
    }

    /// Where mail `n` is, unless it was moved.
    fn home(n: usize) -> &'static str {
        match n {
            n if n % 20 == 0 => "Archiv",
            n if n % 4 == 0 => "Rechnungen",
            _ => "Inbox",
        }
    }

    fn number(id: &str) -> Option<usize> {
        id.strip_prefix('t')?.parse().ok()
    }

    fn folder_of(&self, id: &str) -> Option<String> {
        let n = Self::number(id).filter(|n| *n < MAILS)?;
        Some(self.moved.get(id).cloned().unwrap_or_else(|| Self::home(n).to_string()))
    }

    /// A newsletter with a text and a part of HTML, as shops send them.
    fn newsletter(n: usize, shop: usize) -> Vec<u8> {
        let (day, hour) = (1 + n % 28, n % 24);
        format!(
            "From: Shop {shop} <news@shop{shop}.example>\r\nTo: info@firma.example\r\n\
             Subject: Neuigkeiten Nr. {n}\r\nDate: {day} Dec 2026 {hour:02}:00:00 +0100\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"grenze\"\r\n\r\n\
             --grenze\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
             Unser Newsletter Nr. {n}: https://shop{shop}.example/angebote\r\n\
             --grenze\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
             <html><body><h1>Neuigkeiten Nr. {n}</h1>\
             <p>Liebe Kundin, lieber Kunde,<br>unsere <b>Angebote</b> der Woche:</p>\
             <ul><li>Dockingstation <i>USB-C</i> für 89,00 EUR</li><li>Monitor 27 Zoll für 249,00 EUR</li></ul>\
             <table><tr><td>Menge</td><td>Preis</td></tr><tr><td>2</td><td>9,00 EUR</td></tr></table>\
             <p><a href=\"https://shop{shop}.example/angebote\">Alle Angebote ansehen</a></p>\
             <blockquote>Gilt nur solange der Vorrat reicht.</blockquote>\
             </body></html>\r\n--grenze--\r\n"
        )
        .into_bytes()
    }

    /// The mail as the server would give it: an invoice, every fifth one a newsletter.
    fn mime(n: usize) -> Vec<u8> {
        let shop = n % 17;
        let (quantity, price) = (1 + n % 5, 10 + n % 90);
        if n % 5 == 4 {
            return Self::newsletter(n, shop);
        }
        let body = format!(
            "Guten Tag,\n\nanbei Ihre Rechnung.\n\nRechnungsnummer: RE-2026-{n:04}\n\
             Menge  Bezeichnung  Einzelpreis  Gesamt\n\
             {quantity} x Artikel {n}    {price},00    {total},00 EUR\n\
             Nettobetrag: {total},00 EUR\n\nZahlbar bis 31.12.2026 ohne Abzug.\n",
            total = quantity * price
        );
        let (day, hour) = (1 + n % 28, n % 24);
        format!(
            "From: Shop {shop} <rechnung@shop{shop}.example>\r\nTo: info@firma.example\r\n\
             Subject: Rechnung RE-2026-{n:04}\r\nDate: {day} Dec 2026 {hour:02}:00:00 +0100\r\n\
             MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}"
        )
        .into_bytes()
    }
}

impl Connection for FakeServer {
    fn label(&self) -> String {
        NAME.into()
    }

    fn folders(&mut self) -> Result<Vec<String>, String> {
        Ok(FOLDERS.iter().map(ToString::to_string).collect())
    }

    fn move_mail(&mut self, id: &str, folder: &str) -> Result<(), String> {
        std::thread::sleep(self.pause);
        let n = Self::number(id).ok_or("Mail unbekannt")?;
        // Every tenth one fails, to see how a job that cannot be done is shown.
        if n % 10 == 7 {
            return Err("Test-Server: Verschieben absichtlich fehlgeschlagen".into());
        }
        self.moved.insert(id.into(), folder.into());
        Ok(())
    }

    fn work_in(&mut self, folder: &str) {
        self.folder = folder.into();
    }

    fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    fn watch(&mut self, progress: Arc<Progress>) {
        self.progress = Some(progress);
    }

    fn fetch(&mut self, known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
        let ids: Vec<String> = (0..MAILS)
            .rev()
            .map(|n| format!("t{n:04}"))
            .filter(|id| self.folder_of(id).as_deref() == Some(self.folder.as_str()))
            .take(self.limit)
            .collect();
        if let Some(progress) = &self.progress {
            progress.set_total(ids.iter().filter(|id| !known.contains(*id)).count());
        }
        let mut fetched = Vec::with_capacity(ids.len());
        for id in ids {
            if self.progress.as_ref().is_some_and(|p| p.is_cancelled()) {
                return Err("Abgebrochen".into());
            }
            let mime = (!known.contains(&id)).then(|| {
                std::thread::sleep(self.pause);
                if let Some(progress) = &self.progress {
                    progress.step();
                }
                Self::mime(Self::number(&id).unwrap_or_default())
            });
            fetched.push(Fetched { id, mime });
        }
        Ok(fetched)
    }

    fn forward(&mut self, _id: &str, _to: &str, _subject: &str, _text: &str) -> Result<(), String> {
        std::thread::sleep(self.pause);
        Ok(())
    }

    fn locate(&mut self, id: &str) -> Result<Option<String>, String> {
        Ok(self.folder_of(id))
    }

    fn mail(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let n = Self::number(id).ok_or("Mail unbekannt")?;
        Ok(Self::mime(n))
    }

    fn remark(&self) -> Option<String> {
        Some("Test-Server: die Mails sind erfunden, Verschieben und Warten sind nur gespielt".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick() -> FakeServer {
        FakeServer::with_pause(Duration::ZERO)
    }

    #[test]
    fn it_gives_the_newest_mails_of_a_folder_up_to_the_limit() {
        let mut server = quick();
        let first = server.fetch(&HashSet::new()).unwrap();
        assert_eq!(first.len(), mailstash_connect::BATCH);
        assert!(first[0].id > first[1].id, "newest first");
        assert!(first.iter().all(|f| f.mime.is_some()));
        server.set_limit(120);
        let known: HashSet<String> = first.iter().map(|f| f.id.clone()).collect();
        let more = server.fetch(&known).unwrap();
        assert_eq!(more.len(), 120);
        assert_eq!(
            more.iter().filter(|f| f.mime.is_some()).count(),
            70,
            "only the new ones are read"
        );
    }

    #[test]
    fn a_moved_mail_changes_its_folder_and_every_tenth_move_fails() {
        let mut server = quick();
        assert_eq!(server.locate("t1999").unwrap().as_deref(), Some("Inbox"));
        server.move_mail("t1999", "Archiv").unwrap();
        assert_eq!(server.locate("t1999").unwrap().as_deref(), Some("Archiv"));
        assert!(server.move_mail("t0007", "Archiv").is_err());
        server.work_in("Archiv");
        let ids: Vec<String> = server
            .fetch(&HashSet::new())
            .unwrap()
            .into_iter()
            .map(|f| f.id)
            .collect();
        assert!(ids.contains(&"t1999".to_string()));
    }

    #[test]
    fn a_cancelled_fetch_stops() {
        let mut server = FakeServer::with_pause(Duration::from_millis(1));
        let progress = Arc::new(Progress::default());
        server.watch(progress.clone());
        progress.cancel();
        assert_eq!(server.fetch(&HashSet::new()).unwrap_err(), "Abgebrochen");
    }

    #[test]
    fn the_mails_can_be_read_as_invoices() {
        let mail = mailstash_core::mail::parse_eml(&FakeServer::mime(12), "t0012", "Inbox");
        assert_eq!(mail.subject, "Rechnung RE-2026-0012");
        assert!(mail.body.contains("Nettobetrag"));
    }
}
