//! The list of purchased items that still need to be entered into the asset inventory.

use serde::{Deserialize, Serialize};

use crate::invoice::{Invoice, format_cents};
use crate::mail::Mail;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryItem {
    pub mail_id: String,
    /// The dealer ("Händler"): the sender's name.
    pub supplier: String,
    /// The dealer's article number ("Händlernummer"); empty if the invoice shows none.
    #[serde(default)]
    pub article: String,
    pub invoice_number: String,
    pub date: String,
    pub description: String,
    pub quantity: i64,
    pub net_unit_cents: i64,
    pub net_total_cents: i64,
    /// The person struck this position through: it stays with its mail but is not on the list and
    /// not in the export.
    #[serde(default)]
    pub skipped: bool,
    /// The person added this position by hand: it is not in the invoice, so taking it off the list
    /// removes it for good instead of striking it through.
    #[serde(default)]
    pub manual: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub items: Vec<InventoryItem>,
}

impl Inventory {
    /// Adds the invoice's line items, or one item for the whole net total when no lines were
    /// recognised. Returns how many items were added; a mail that is already on the list adds none.
    pub fn add_from_invoice(&mut self, mail: &Mail, invoice: &Invoice) -> usize {
        if self.items.iter().any(|i| i.mail_id == mail.id) {
            return 0;
        }
        let supplier = dealer_name(&mail.from);
        let base = |article: String, description: String, quantity: i64, unit: i64, total: i64| InventoryItem {
            mail_id: mail.id.clone(),
            supplier: supplier.clone(),
            article,
            invoice_number: invoice.number.clone().unwrap_or_default(),
            date: mail.date.clone(),
            description,
            quantity,
            net_unit_cents: unit,
            net_total_cents: total,
            skipped: false,
            manual: false,
        };
        let new: Vec<InventoryItem> = if invoice.lines.is_empty() {
            match invoice.net_cents {
                Some(net) => vec![base(String::new(), mail.subject.clone(), 1, net, net)],
                // Nothing could be read: still list the invoice, with the price left to fill in by hand.
                None => vec![base(String::new(), mail.subject.clone(), 1, 0, 0)],
            }
        } else {
            invoice
                .lines
                .iter()
                .map(|l| {
                    base(
                        l.article.clone().unwrap_or_default(),
                        l.description.clone(),
                        l.quantity,
                        l.net_unit_cents,
                        l.net_total_cents,
                    )
                })
                .collect()
        };
        let added = new.len();
        self.items.extend(new);
        added
    }

    /// The rows the mail has or would get on the list: its rows if it is on the list, else what
    /// adding it would put there. Changes nothing.
    pub fn preview(&self, mail: &Mail, invoice: &Invoice) -> Vec<InventoryItem> {
        if self.has_mail(&mail.id) {
            return self.items.iter().filter(|i| i.mail_id == mail.id).cloned().collect();
        }
        let mut scratch = Inventory::default();
        scratch.add_from_invoice(mail, invoice);
        scratch.items
    }

    /// Whether the mail's positions are on the list.
    pub fn has_mail(&self, mail_id: &str) -> bool {
        self.items.iter().any(|i| i.mail_id == mail_id)
    }

    /// Adds one position by hand to the rows of a mail that is on the list, right after its last
    /// row. The dealer, invoice number and date are taken over from the mail's other rows.
    /// Returns `false` when the mail is not on the list: there is nothing to add to.
    pub fn add_manual(
        &mut self,
        mail: &Mail,
        article: &str,
        description: &str,
        quantity: i64,
        net_unit_cents: i64,
    ) -> bool {
        let Some(last) = self.items.iter().rposition(|i| i.mail_id == mail.id) else {
            return false;
        };
        let row = &self.items[last];
        let item = InventoryItem {
            mail_id: mail.id.clone(),
            supplier: row.supplier.clone(),
            article: article.trim().to_string(),
            invoice_number: row.invoice_number.clone(),
            date: mail.date.clone(),
            description: description.trim().to_string(),
            quantity,
            net_unit_cents,
            net_total_cents: quantity.saturating_mul(net_unit_cents),
            skipped: false,
            manual: true,
        };
        self.items.insert(last + 1, item);
        true
    }

    /// Takes all rows of this mail off the list; returns how many there were.
    pub fn remove_mail(&mut self, mail_id: &str) -> usize {
        let before = self.items.len();
        self.items.retain(|i| i.mail_id != mail_id);
        before - self.items.len()
    }

    /// The positions that count: those not struck through.
    pub fn listed(&self) -> impl Iterator<Item = &InventoryItem> {
        self.items.iter().filter(|i| !i.skipped)
    }

    pub fn total_net_cents(&self) -> i64 {
        self.listed().fold(0i64, |acc, i| acc.saturating_add(i.net_total_cents))
    }

    /// Semicolon-separated CSV with German amounts, which Excel in a German locale opens directly.
    /// Cells starting with `= + - @` are prefixed with `'` so a hostile mail cannot inject formulas.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("Händler;Händlernummer;Anzahl;Beschreibung;Netto Einzel;Rechnungsnr;Datum\r\n");
        for i in self.listed() {
            let cells = [
                cell(&i.supplier),
                cell(&i.article),
                i.quantity.to_string(),
                cell(&i.description),
                format_cents(i.net_unit_cents),
                cell(&i.invoice_number),
                cell(&i.date),
            ];
            out.push_str(&cells.join(";"));
            out.push_str("\r\n");
        }
        out
    }
}

/// The dealer's name from `Name <address>`; the address if there is no name.
pub fn dealer_name(from: &str) -> String {
    let name = from.split('<').next().unwrap_or(from).trim().trim_matches('"').trim();
    if name.is_empty() {
        from.trim_matches(['<', '>', ' ']).to_string()
    } else {
        name.to_string()
    }
}

fn cell(text: &str) -> String {
    let safe = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_string()
    };
    if safe.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoice::{LineItem, analyze};

    fn mail() -> Mail {
        Mail {
            id: "m1".into(),
            from: "Lieferant GmbH".into(),
            subject: "Rechnung".into(),
            ..Mail::default()
        }
    }

    #[test]
    fn lines_become_items_and_a_mail_is_added_only_once() {
        let inv = Invoice {
            lines: vec![LineItem {
                article: Some("DOCK-01".into()),
                quantity: 2,
                description: "Dock".into(),
                net_unit_cents: 8_900,
                net_total_cents: 17_800,
            }],
            ..Invoice::default()
        };
        let mut list = Inventory::default();
        assert_eq!(list.add_from_invoice(&mail(), &inv), 1);
        assert_eq!(list.add_from_invoice(&mail(), &inv), 0);
        assert_eq!(list.total_net_cents(), 17_800);
        assert_eq!(list.items[0].article, "DOCK-01");
    }

    #[test]
    fn a_position_added_by_hand_joins_the_rows_of_its_mail() {
        let mut inv = Inventory::default();
        let m = mail();
        let other = Mail {
            id: "m2".into(),
            from: "Anderer <a@b.example>".into(),
            ..Mail::default()
        };
        inv.add_from_invoice(&m, &analyze("Rechnung\nNetto 10,00 EUR"));
        inv.add_from_invoice(&other, &analyze("Rechnung\nNetto 5,00 EUR"));
        inv.add_manual(&m, " A-1 ", " Versand ", 3, 250);
        assert_eq!(inv.items.len(), 3);
        // Right behind the first mail's row, in front of the other mail's.
        let added = &inv.items[1];
        assert_eq!(
            (added.mail_id.as_str(), added.supplier.as_str()),
            ("m1", "Lieferant GmbH")
        );
        assert_eq!((added.article.as_str(), added.description.as_str()), ("A-1", "Versand"));
        assert_eq!(
            (added.quantity, added.net_unit_cents, added.net_total_cents),
            (3, 250, 750)
        );
        assert_eq!(inv.items[2].mail_id, "m2");
        // A mail that is not on the list has nothing to add to; the preview shows what adding it would do.
        let third = Mail {
            id: "m3".into(),
            from: "Neu <n@x.example>".into(),
            ..Mail::default()
        };
        assert!(!inv.add_manual(&third, "", "X", 1, 100));
        assert_eq!(inv.items.len(), 3);
        let invoice = analyze("Rechnung Nr. 9\nNetto 20,00 EUR");
        assert_eq!(inv.preview(&third, &invoice).len(), 1);
        assert_eq!(inv.items.len(), 3, "a preview changes nothing");
    }

    #[test]
    fn without_lines_the_net_total_is_one_item() {
        let mut list = Inventory::default();
        let with_net = analyze("Nettobetrag: 100,00 EUR");
        assert_eq!(list.add_from_invoice(&mail(), &with_net), 1);
        assert_eq!(list.total_net_cents(), 10_000);
    }

    #[test]
    fn csv_uses_german_amounts_and_blocks_formula_injection() {
        let mut list = Inventory::default();
        let mut m = mail();
        m.from = "=SUM(1;2) <a@b.example>".into();
        let inv = analyze("Nettobetrag: 1.234,50 EUR");
        list.add_from_invoice(&m, &inv);
        let csv = list.to_csv();
        assert!(csv.contains("1.234,50"));
        // The dealer cell starts with an apostrophe, so a spreadsheet does not run it as a formula.
        assert!(csv.contains("\"'=SUM(1;2)\""), "{csv}");
    }

    #[test]
    fn the_csv_has_the_five_inventory_columns_first() {
        let mut list = Inventory::default();
        let mut m = mail();
        m.from = "Talblick Order Team <order@talblick.example>".into();
        let inv = Invoice {
            number: Some("RE1".into()),
            lines: vec![LineItem {
                article: Some("TBX006".into()),
                quantity: 3,
                description: "Montageset".into(),
                net_unit_cents: 1_500,
                net_total_cents: 4_500,
            }],
            ..Invoice::default()
        };
        list.add_from_invoice(&m, &inv);
        let csv = list.to_csv();
        let mut rows = csv.lines();
        assert!(
            rows.next()
                .unwrap()
                .starts_with("Händler;Händlernummer;Anzahl;Beschreibung;Netto")
        );
        assert!(
            rows.next()
                .unwrap()
                .starts_with("Talblick Order Team;TBX006;3;Montageset;15,00;RE1")
        );
    }

    #[test]
    fn an_invoice_with_nothing_readable_still_gets_a_row_to_fill_in_by_hand() {
        let mut list = Inventory::default();
        let inv = Invoice::default();
        assert_eq!(list.add_from_invoice(&mail(), &inv), 1);
        assert_eq!(list.items[0].net_total_cents, 0);
        assert_eq!(list.items[0].description, mail().subject);
        assert_eq!(list.add_from_invoice(&mail(), &inv), 0, "not twice");
    }
}
