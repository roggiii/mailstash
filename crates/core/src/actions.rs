//! The person's own actions: named marks for a mail, each of which may set something off.
//! They are data the person edits in the program, not code.

use serde::{Deserialize, Serialize};

/// What setting an action on a mail does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// Only marks the mail.
    #[default]
    Mark,
    /// Forwards the mail to this address when the jobs are run: a server mailbox sends it,
    /// any other source writes an unsent draft.
    Forward { to: String },
    /// Reads the mail (text and PDFs) onto the inventory list.
    Inventory,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionDef {
    pub name: String,
    /// Colour of the mark (red, green, blue).
    pub color: [u8; 3],
    #[serde(default)]
    pub effect: Effect,
    /// The person's own words on what this action is for.
    #[serde(default)]
    pub description: String,
    /// The subject of a forward; [`crate::forward::SUBJECT_MARK`] stands for that of the mail.
    /// Empty means the usual one for a forward.
    #[serde(default)]
    pub subject: String,
    /// The person's own words above the forwarded mail.
    #[serde(default)]
    pub text: String,
}

/// What a fresh installation starts with. The addresses are empty: the person fills them in.
pub fn default_actions() -> Vec<ActionDef> {
    let def = |name: &str, color, effect, description: &str| ActionDef {
        name: name.into(),
        color,
        effect,
        description: description.into(),
        subject: String::new(),
        text: String::new(),
    };
    let forward = || Effect::Forward { to: String::new() };
    vec![
        def(
            "Buchhaltung",
            [15, 108, 189],
            forward(),
            "Rechnung an die Buchhaltung weiterleiten",
        ),
        def(
            "nicht gezahlt",
            [205, 120, 10],
            forward(),
            "Rechnung ist noch offen und muss bezahlt werden",
        ),
        def(
            "Inventarisieren",
            [120, 70, 180],
            Effect::Inventory,
            "Positionen der Rechnung auf die Inventarliste übernehmen",
        ),
    ]
}

/// Why this list cannot be used, in the person's words; `None` when it is fine.
pub fn problem(actions: &[ActionDef]) -> Option<String> {
    for (i, a) in actions.iter().enumerate() {
        if a.name.trim().is_empty() {
            return Some("Jede Aktion braucht einen Namen".into());
        }
        if actions[..i].iter().any(|b| b.name.trim() == a.name.trim()) {
            return Some(format!("Den Namen \"{}\" gibt es doppelt", a.name.trim()));
        }
        if let Effect::Forward { to } = &a.effect {
            let to = to.trim();
            let looks_wrong = !to.is_empty() && (!to.contains('@') || to.contains(char::is_whitespace));
            if looks_wrong || to.contains(['<', '>', ',', ';']) {
                return Some(format!("\"{to}\" ist keine einzelne E-Mail-Adresse"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_saved_without_a_description_still_load() {
        let old: ActionDef = serde_json::from_str(r#"{"name":"x","color":[1,2,3]}"#).unwrap();
        assert!(old.description.is_empty());
    }
}
