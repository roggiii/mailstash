//! Mailstash's state and the commands that change it.
//!
//! Nothing here knows about egui or any other UI toolkit. The window, a future CLI and
//! automation all change [`State`] only through [`State::apply`], so each of them can do
//! everything a panel does.

pub mod actions;
pub mod forward;
pub mod inventory;
pub mod inventory_pdf;
pub mod invoice;
pub mod mail;
pub mod pdf;
pub mod pst;
pub mod session;
pub mod smime;
pub mod snapshot;

use serde::{Deserialize, Serialize};

/// Which colour scheme the window uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

/// Settings changes. The UI turns clicks into these; it never edits [`State`] directly.
/// (Mailbox work goes through [`session::Session`], which has its own safety mode and log.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    SetTheme(Theme),
    SetCheckUpdatesAtStart(bool),
    /// The last folder of `.eml` test mails that was opened.
    SetEmlFolder(String),
    /// Whether an AI may reach the program over MCP.
    SetMcp(bool),
}

/// The persisted application state.
///
/// `#[serde(default)]` keeps settings files written by an older or newer version loadable:
/// a missing field takes its default instead of discarding the whole file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub theme: Theme,
    /// Look for a newer version once at start. On by default; the user can turn it off.
    pub check_updates_at_start: bool,
    pub eml_folder: String,
    /// The MCP server runs. Off until the person turns it on.
    pub mcp: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            check_updates_at_start: true,
            eml_folder: String::new(),
            mcp: false,
        }
    }
}

impl State {
    pub fn apply(&mut self, command: Command) {
        match command {
            Command::SetTheme(theme) => self.theme = theme,
            Command::SetCheckUpdatesAtStart(on) => self.check_updates_at_start = on,
            Command::SetEmlFolder(path) => self.eml_folder = path,
            Command::SetMcp(on) => self.mcp = on,
        }
    }

    /// Serialises the state for the settings store.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads settings written by [`State::to_json`]. Damaged or foreign input gives the default
    /// state instead of an error: a broken settings file must never stop the app from starting.
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }
}

/// GitHub repository (`owner/name`) that releases are published to and updates are read from.
/// Change this to your repository before the first release; updates stay off while it starts
/// with `owner/`.
pub const UPDATE_REPO: &str = "roggiii/mailstash";

/// Ed25519 public key that update payloads must be signed with (`cargo xtask keygen` prints it).
/// All zeros would keep updates off.
pub const UPDATE_PUBLIC_KEY: [u8; 32] = [
    10, 162, 138, 219, 130, 230, 112, 234, 43, 179, 53, 35, 177, 99, 159, 117, 3, 21, 109, 212, 199, 18, 123, 191, 173,
    161, 163, 227, 18, 223, 170, 135,
];

/// The version this build reports for `--version` and the About line.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_check_is_on_by_default_and_can_be_turned_off() {
        let mut state = State::default();
        assert!(state.check_updates_at_start);
        state.apply(Command::SetCheckUpdatesAtStart(false));
        assert!(!state.check_updates_at_start);
        // An old settings file without the field keeps the default, not "off".
        assert!(State::from_json(r#"{"theme": "Dark"}"#).check_updates_at_start);
    }

    #[test]
    fn saved_state_loads_back_unchanged() {
        let mut state = State::default();
        state.apply(Command::SetTheme(Theme::Light));
        state.apply(Command::SetEmlFolder("C:\\test".into()));
        assert_eq!(State::from_json(&state.to_json()), state);
    }

    #[test]
    fn damaged_settings_start_the_app_with_defaults() {
        for text in ["", "{", "not json", r#"{"theme": 5}"#, "[1, 2]"] {
            assert_eq!(State::from_json(text), State::default(), "{text:?}");
        }
    }
}
