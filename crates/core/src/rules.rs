//! User-defined sorting rules. The program ships a starter set; the person edits it in the app
//! and it is stored as `rules.json`.
//!
//! A rule has conditions (all must hold) and an outcome. A condition value may list alternatives
//! separated by `|` ("eines davon"). Matching ignores case. A condition with an empty value never
//! matches, and a rule without conditions never matches, so a half-edited rule cannot catch
//! every mail.
//!
//! Rules are evaluated in two phases: first those that only look at the mail text, then those that
//! use the derived fields `Status` (bezahlt / offen / unklar) and `Invoice` (ja / nein). The first
//! matching rule that names a folder decides the folder; the paid/open decisions of all matching
//! text rules must agree, otherwise the status is `Unknown` and the reasons say why.

use serde::{Deserialize, Serialize};

use crate::invoice::{Invoice, PaidStatus};
use crate::mail::Mail;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    Subject,
    From,
    Body,
    AttachmentNames,
    /// Subject, sender, body, attachment names and attachment text together.
    Anything,
    /// Derived: `bezahlt`, `offen` or `unklar`, after the text rules ran.
    Status,
    /// Derived: `ja` or `nein`.
    Invoice,
}

impl Field {
    pub const ALL: [Field; 7] = [
        Field::Subject,
        Field::From,
        Field::Body,
        Field::AttachmentNames,
        Field::Anything,
        Field::Status,
        Field::Invoice,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Subject => "Betreff",
            Field::From => "Absender",
            Field::Body => "Text",
            Field::AttachmentNames => "Anhang-Name",
            Field::Anything => "Irgendwo",
            Field::Status => "Status (abgeleitet)",
            Field::Invoice => "Ist Rechnung (abgeleitet)",
        }
    }

    fn derived(self) -> bool {
        matches!(self, Field::Status | Field::Invoice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Contains,
    NotContains,
}

impl Op {
    pub fn label(self) -> &'static str {
        match self {
            Op::Contains => "enthält",
            Op::NotContains => "enthält nicht",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub field: Field,
    pub op: Op,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub paid: Option<PaidStatus>,
    pub reminder: bool,
    pub invoice: bool,
    /// "Sonstiges": the mail is not an invoice (credit note, order confirmation), whatever else the
    /// reader or the other rules found in it. Wins over "ist Rechnung" and over a reminder.
    pub not_invoice: bool,
    pub move_to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    pub conditions: Vec<Condition>,
    pub outcome: Outcome,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: "Neue Regel".into(),
            enabled: true,
            conditions: Vec::new(),
            outcome: Outcome::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
}

/// The result of running the rules over one mail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    pub folder: Option<String>,
    /// Names of the rules that matched, in evaluation order.
    pub matched: Vec<String>,
    /// Every rule with the result of each condition, in the order of the rule list.
    pub trace: Vec<RuleTrace>,
    /// Whether the mail counted as an invoice (structure found, or a rule said so).
    pub is_invoice: bool,
}

/// How one rule fared on one mail: what the person needs to see to understand or fix it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTrace {
    pub index: usize,
    pub name: String,
    pub enabled: bool,
    pub matched: bool,
    /// Each condition in words, with whether it held.
    pub conditions: Vec<(String, bool)>,
    /// What the rule does when it matches, in words.
    pub outcome: String,
    /// This rule's folder is the one the verdict uses.
    pub decided_folder: bool,
}

struct Derived<'a> {
    status: &'a str,
    invoice: &'a str,
}

fn contains_any(haystack: &str, value: &str) -> bool {
    let hay = haystack.to_lowercase();
    value
        .split('|')
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
        .any(|v| hay.contains(&v))
}

fn has_alternatives(value: &str) -> bool {
    value.split('|').any(|v| !v.trim().is_empty())
}

impl Condition {
    /// The condition in words, e.g. `Irgendwo enthält "mahnung|erinnerung"`.
    pub fn describe(&self) -> String {
        format!("{} {} \"{}\"", self.field.label(), self.op.label(), self.value)
    }

    fn holds(&self, mail: &Mail, derived: &Derived<'_>) -> bool {
        // An empty value would make "enthält nicht" true for every mail: treat it as unset.
        if !has_alternatives(&self.value) {
            return false;
        }
        let text = match self.field {
            Field::Subject => mail.subject.clone(),
            Field::From => mail.from.clone(),
            Field::Body => mail.body.clone(),
            Field::AttachmentNames => mail
                .attachments
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            Field::Anything => {
                let names: Vec<&str> = mail.attachments.iter().map(|a| a.name.as_str()).collect();
                format!(
                    "{}\n{}\n{}\n{}",
                    mail.subject,
                    mail.from,
                    mail.full_text(),
                    names.join("\n")
                )
            }
            Field::Status => derived.status.to_string(),
            Field::Invoice => derived.invoice.to_string(),
        };
        let found = contains_any(&text, &self.value);
        match self.op {
            Op::Contains => found,
            Op::NotContains => !found,
        }
    }
}

impl Outcome {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        match self.paid {
            Some(PaidStatus::Paid) => parts.push("Status bezahlt".to_string()),
            Some(PaidStatus::Open) => parts.push("Status offen".to_string()),
            _ => {}
        }
        if self.invoice {
            parts.push("ist Rechnung".into());
        }
        if self.reminder {
            parts.push("ist Mahnung".into());
        }
        if self.not_invoice {
            parts.push("Sonstiges (keine Rechnung)".into());
        }
        if let Some(folder) = &self.move_to {
            parts.push(format!("Ordner \"{folder}\""));
        }
        if parts.is_empty() {
            "tut nichts".into()
        } else {
            parts.join(", ")
        }
    }
}

impl Rule {
    fn trace(&self, index: usize, mail: &Mail, derived: &Derived<'_>) -> RuleTrace {
        let conditions: Vec<(String, bool)> = self
            .conditions
            .iter()
            .map(|c| (c.describe(), c.holds(mail, derived)))
            .collect();
        let matched = self.enabled && !conditions.is_empty() && conditions.iter().all(|(_, ok)| *ok);
        RuleTrace {
            index,
            name: self.name.clone(),
            enabled: self.enabled,
            matched,
            conditions,
            outcome: self.outcome.describe(),
            decided_folder: false,
        }
    }

    fn uses_derived(&self) -> bool {
        self.conditions.iter().any(|c| c.field.derived())
    }
}

impl RuleSet {
    /// Runs the rules, sets `invoice.paid` and `invoice.reminder`, adds reasons to the invoice and
    /// returns the folder decision.
    pub fn evaluate(&self, mail: &Mail, invoice: &mut Invoice) -> Verdict {
        let mut verdict = Verdict::default();
        let mut paid_votes: Vec<(PaidStatus, &str)> = Vec::new();
        let mut reminder = false;
        let mut not_invoice = false;
        let mut is_invoice = invoice.number.is_some() || invoice.net_cents.is_some() || invoice.gross_cents.is_some();

        let none = Derived {
            status: "",
            invoice: "",
        };
        for (index, rule) in self.rules.iter().enumerate().filter(|(_, r)| !r.uses_derived()) {
            let mut trace = rule.trace(index, mail, &none);
            if !trace.matched {
                verdict.trace.push(trace);
                continue;
            }
            verdict.matched.push(rule.name.clone());
            if let Some(p) = rule.outcome.paid {
                paid_votes.push((p, &rule.name));
            }
            reminder |= rule.outcome.reminder;
            not_invoice |= rule.outcome.not_invoice;
            is_invoice |= rule.outcome.invoice;
            if verdict.folder.is_none() && rule.outcome.move_to.is_some() {
                verdict.folder.clone_from(&rule.outcome.move_to);
                trace.decided_folder = true;
            }
            verdict.trace.push(trace);
        }

        let (paid, reasons) = decide_paid(&paid_votes);
        invoice.reasons.extend(reasons);
        is_invoice |= reminder;
        if not_invoice {
            is_invoice = false;
            reminder = false;
        }
        let derived = Derived {
            status: match paid {
                PaidStatus::Paid => "bezahlt",
                PaidStatus::Open => "offen",
                PaidStatus::Unknown => "unklar",
            },
            invoice: if is_invoice { "ja" } else { "nein" },
        };
        for (index, rule) in self.rules.iter().enumerate().filter(|(_, r)| r.uses_derived()) {
            let mut trace = rule.trace(index, mail, &derived);
            if trace.matched {
                verdict.matched.push(rule.name.clone());
                if verdict.folder.is_none() && rule.outcome.move_to.is_some() {
                    verdict.folder.clone_from(&rule.outcome.move_to);
                    trace.decided_folder = true;
                }
            }
            verdict.trace.push(trace);
        }
        verdict.trace.sort_by_key(|t| t.index);
        verdict.is_invoice = is_invoice;
        invoice.paid = paid;
        invoice.reminder = reminder;
        verdict
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Reads a rules file. Damaged input is an error here (unlike settings): silently replacing the
    /// person's rules with the starter set would lose their work.
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }

    /// The starter rules: what used to be hard-coded, now editable.
    pub fn starter() -> Self {
        let rule = |name: &str, conditions: Vec<Condition>, outcome: Outcome| Rule {
            name: name.into(),
            enabled: true,
            conditions,
            outcome,
        };
        let cond = |field, value: &str| Condition {
            field,
            op: Op::Contains,
            value: value.into(),
        };
        let folder = |f: &str| Some(f.to_string());
        Self {
            rules: vec![
                rule(
                    "Mahnung",
                    vec![cond(
                        Field::Anything,
                        "mahnung|zahlungserinnerung|zahlungsaufforderung|überfällig",
                    )],
                    Outcome {
                        paid: Some(PaidStatus::Open),
                        reminder: true,
                        invoice: true,
                        not_invoice: false,
                        move_to: folder("Mahnungen"),
                    },
                ),
                rule(
                    "Gutschrift = Sonstiges",
                    vec![cond(Field::Subject, "gutschrift|credit note")],
                    Outcome {
                        not_invoice: true,
                        ..Outcome::default()
                    },
                ),
                rule(
                    "Rechnung im Betreff",
                    vec![cond(Field::Subject, "rechnung|invoice")],
                    Outcome {
                        invoice: true,
                        ..Outcome::default()
                    },
                ),
                rule(
                    "Rechnung im Anhang",
                    vec![cond(Field::AttachmentNames, "rechnung|invoice")],
                    Outcome {
                        invoice: true,
                        ..Outcome::default()
                    },
                ),
                rule(
                    "Bezahlt-Hinweis",
                    vec![cond(
                        Field::Anything,
                        "bereits bezahlt|bereits beglichen|wurde beglichen|zahlung erhalten|zahlungseingang|\
                         vielen dank für ihre zahlung|bezahlt am|betrag dankend erhalten|per lastschrift|\
                         wird von ihrem konto abgebucht|wurde abgebucht|paid in full|payment received|\
                         mit kreditkarte bezahlt|per paypal bezahlt",
                    )],
                    Outcome {
                        paid: Some(PaidStatus::Paid),
                        ..Outcome::default()
                    },
                ),
                rule(
                    "Offen-Hinweis",
                    vec![cond(
                        Field::Anything,
                        "zahlbar bis|zahlbar innerhalb|fällig|bitte überweisen|überweisen sie|zahlungsziel|\
                         zahlungsfrist|ohne abzug|payment due|bitte begleichen|nicht bezahlt|unbezahlt|noch offen",
                    )],
                    Outcome {
                        paid: Some(PaidStatus::Open),
                        ..Outcome::default()
                    },
                ),
            ],
        }
    }
}

/// Combines the paid/open votes of the matching rules. Disagreement is `Unknown`, never a guess.
fn decide_paid(votes: &[(PaidStatus, &str)]) -> (PaidStatus, Vec<String>) {
    let paid: Vec<&str> = votes
        .iter()
        .filter(|(p, _)| *p == PaidStatus::Paid)
        .map(|(_, n)| *n)
        .collect();
    let open: Vec<&str> = votes
        .iter()
        .filter(|(p, _)| *p == PaidStatus::Open)
        .map(|(_, n)| *n)
        .collect();
    match (paid.is_empty(), open.is_empty()) {
        (false, true) => (
            PaidStatus::Paid,
            vec![format!("bezahlt: Regel \"{}\"", paid.join("\", \""))],
        ),
        (true, false) => (
            PaidStatus::Open,
            vec![format!("offen: Regel \"{}\"", open.join("\", \""))],
        ),
        (false, false) => (
            PaidStatus::Unknown,
            vec![format!(
                "widersprüchlich: bezahlt (\"{}\") und offen (\"{}\") – bitte prüfen",
                paid.join("\", \""),
                open.join("\", \"")
            )],
        ),
        (true, true) => (PaidStatus::Unknown, Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoice::analyze;

    fn mail(subject: &str, body: &str) -> Mail {
        Mail {
            id: "1".into(),
            folder: "Inbox".into(),
            subject: subject.into(),
            body: body.into(),
            ..Mail::default()
        }
    }

    fn run(rules: &RuleSet, m: &Mail) -> (Invoice, Verdict) {
        let mut inv = analyze(&m.full_text());
        let v = rules.evaluate(m, &mut inv);
        (inv, v)
    }

    /// What a person adds in the rules tab: one folder rule per payment status.
    fn with_folder_rules() -> RuleSet {
        let mut rules = RuleSet::starter();
        for (name, status, folder) in [
            ("Ordner: bezahlte Rechnung", "bezahlt", "Rechnungen bezahlt"),
            ("Ordner: offene Rechnung", "offen", "Rechnungen offen"),
            ("Ordner: Rechnung prüfen", "unklar", "Rechnungen prüfen"),
        ] {
            rules.rules.push(Rule {
                name: name.into(),
                enabled: true,
                conditions: vec![
                    Condition {
                        field: Field::Invoice,
                        op: Op::Contains,
                        value: "ja".into(),
                    },
                    Condition {
                        field: Field::Status,
                        op: Op::Contains,
                        value: status.into(),
                    },
                ],
                outcome: Outcome {
                    move_to: Some(folder.into()),
                    ..Outcome::default()
                },
            });
        }
        rules
    }

    #[test]
    fn paid_and_open_follow_the_rules_and_the_starter_names_no_invoice_folder() {
        let (inv, v) = run(
            &RuleSet::starter(),
            &mail("Rechnung 1", "Der Betrag wurde bereits bezahlt."),
        );
        assert_eq!((inv.paid, v.folder), (PaidStatus::Paid, None));
        let (inv, v) = run(&RuleSet::starter(), &mail("Rechnung 2", "Zahlbar bis 31.12."));
        assert_eq!((inv.paid, v.folder), (PaidStatus::Open, None));
        // Folder rules a person writes work on the derived status and invoice fields.
        let rules = with_folder_rules();
        let (_, v) = run(&rules, &mail("Rechnung 1", "Der Betrag wurde bereits bezahlt."));
        assert_eq!(v.folder.as_deref(), Some("Rechnungen bezahlt"));
        let (_, v) = run(&rules, &mail("Rechnung 2", "Zahlbar bis 31.12."));
        assert_eq!(v.folder.as_deref(), Some("Rechnungen offen"));
    }

    #[test]
    fn disagreeing_rules_give_unknown_and_say_why() {
        let (inv, v) = run(
            &with_folder_rules(),
            &mail("Rechnung", "Per Lastschrift. Zahlbar bis 01.02."),
        );
        assert_eq!(inv.paid, PaidStatus::Unknown);
        assert!(inv.reasons.iter().any(|r| r.contains("widersprüchlich")));
        assert_eq!(v.folder.as_deref(), Some("Rechnungen prüfen"));
    }

    #[test]
    fn a_credit_note_is_no_invoice_even_with_amounts_but_an_invoice_mentioning_one_stays() {
        let rules = RuleSet::starter();
        let credit = mail(
            "Ihre Gutschrift / Credit note (91407)",
            "Gutschriftsbetrag\nNettobetrag: 5,00 EUR\nBruttobetrag: 5,95 EUR",
        );
        let (inv, v) = run(&rules, &credit);
        assert!(!v.is_invoice, "{:?}", v.matched);
        assert!(inv.net_cents.is_some(), "the reader still shows what it found");
        // The word in the text only (an invoice that refers to a credit note) changes nothing.
        let invoice = mail(
            "Muster Rechnung Nr. 1",
            "Gutschrift zu Rechnung 173022 vom 26.08.2026.\nNettobetrag: 9,00 EUR",
        );
        assert!(run(&rules, &invoice).1.is_invoice);
        // "Sonstiges" also beats a reminder rule.
        let reminder = mail("Gutschrift und Zahlungserinnerung", "x");
        let (inv, v) = run(&rules, &reminder);
        assert!(!v.is_invoice && !inv.reminder);
    }

    #[test]
    fn a_reminder_wins_the_folder_and_marks_the_invoice_open() {
        let (inv, v) = run(
            &RuleSet::starter(),
            &mail("Zahlungserinnerung", "Bitte überweisen Sie 10,00 EUR"),
        );
        assert!(inv.reminder);
        assert_eq!(v.folder.as_deref(), Some("Mahnungen"));
    }

    #[test]
    fn a_mail_that_is_not_an_invoice_gets_no_folder() {
        let (inv, v) = run(&RuleSet::starter(), &mail("Newsletter", "Jetzt 20 % Rabatt"));
        assert_eq!(inv.paid, PaidStatus::Unknown);
        assert_eq!(v.folder, None);
        assert!(v.matched.is_empty());
    }

    #[test]
    fn user_rules_work_without_any_built_in_knowledge() {
        let rules = RuleSet {
            rules: vec![Rule {
                name: "Cloud".into(),
                enabled: true,
                conditions: vec![Condition {
                    field: Field::From,
                    op: Op::Contains,
                    value: "wolkenhost|rechenwerk".into(),
                }],
                outcome: Outcome {
                    move_to: Some("Hosting".into()),
                    ..Outcome::default()
                },
            }],
        };
        let mut m = mail("x", "y");
        m.from = "Billing <billing@Rechenwerk.example>".into();
        assert_eq!(run(&rules, &m).1.folder.as_deref(), Some("Hosting"));
    }

    #[test]
    fn disabled_empty_and_valueless_rules_never_match() {
        let c = |value: &str| Condition {
            field: Field::Anything,
            op: Op::NotContains,
            value: value.into(),
        };
        let outcome = Outcome {
            move_to: Some("X".into()),
            ..Outcome::default()
        };
        let mk = |enabled, conditions| Rule {
            name: "r".into(),
            enabled,
            conditions,
            outcome: outcome.clone(),
        };
        let rules = RuleSet {
            rules: vec![
                mk(false, vec![c("zzz")]),
                mk(true, vec![]),
                mk(true, vec![c("")]),
                mk(true, vec![c(" | ")]),
            ],
        };
        assert_eq!(run(&rules, &mail("a", "b")).1.folder, None);
    }

    #[test]
    fn rules_survive_a_json_round_trip_and_damaged_files_are_an_error() {
        let rules = RuleSet::starter();
        assert_eq!(RuleSet::from_json(&rules.to_json()), Ok(rules));
        assert!(RuleSet::from_json("{ kaputt").is_err());
    }

    #[test]
    fn the_trace_lists_every_rule_with_its_conditions_and_the_deciding_folder() {
        let rules = with_folder_rules();
        let m = mail("Rechnung 1", "Der Betrag wurde bereits bezahlt.");
        let mut inv = analyze(&m.full_text());
        let v = rules.evaluate(&m, &mut inv);
        assert_eq!(v.trace.len(), rules.rules.len());
        assert!(v.trace.windows(2).all(|w| w[0].index < w[1].index));
        let decided: Vec<_> = v.trace.iter().filter(|t| t.decided_folder).collect();
        assert_eq!(decided.len(), 1);
        assert_eq!(decided[0].name, "Ordner: bezahlte Rechnung");
        let mahnung = v.trace.iter().find(|t| t.name == "Mahnung").unwrap();
        assert!(!mahnung.matched && mahnung.conditions.iter().all(|(_, ok)| !ok));
        assert!(mahnung.outcome.contains("Ordner \"Mahnungen\""));
        assert!(v.is_invoice);
    }
}
