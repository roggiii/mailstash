//! Connects the Claude app to Mailstash: one entry in its `claude_desktop_config.json` that starts
//! `mailstash --mcp` (see the stdio door in the program's `mcp_bridge`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::*;

/// The Claude app's settings file, where there is one.
fn config_path() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(target_os = "windows") {
        var("APPDATA").map(|dir| dir.join("Claude").join("claude_desktop_config.json"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support/Claude/claude_desktop_config.json"))
    } else {
        None
    }
}

/// `text` (the old settings file, may be empty) with the `mailstash` server entry for `exe`.
/// Everything else in the file stays as it is.
fn with_entry(text: &str, exe: &Path) -> Result<String, String> {
    let mut config: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).map_err(|e| format!("die Einstellungsdatei der Claude-App ist kein JSON: {e}"))?
    };
    let root = config
        .as_object_mut()
        .ok_or("die Einstellungsdatei der Claude-App ist kein JSON-Objekt")?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("mcpServers in der Einstellungsdatei der Claude-App ist kein Objekt")?;
    servers.insert(
        "mailstash".into(),
        json!({ "command": exe.to_string_lossy(), "args": ["--mcp"] }),
    );
    serde_json::to_string_pretty(&config).map_err(|e| e.to_string())
}

/// Writes the entry; the old file is kept as `.bak`. The path of the file written.
fn connect(path: &Path, exe: &Path) -> Result<(), String> {
    let old = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let new = with_entry(&old, exe)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if !old.is_empty() {
        std::fs::write(path.with_extension("json.bak"), &old).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, new).map_err(|e| e.to_string())
}

impl MailstashApp {
    /// The button "Mit Claude-App verbinden".
    pub(crate) fn connect_claude_app(&mut self) {
        let result = match (config_path(), std::env::current_exe()) {
            (Some(path), Ok(exe)) => connect(&path, &exe).map(|()| path),
            (None, _) => Err("für dieses System ist die Claude-App nicht bekannt".to_string()),
            (_, Err(e)) => Err(e.to_string()),
        };
        match result {
            Ok(path) => self.session.event(
                format!(
                    "Mit der Claude-App verbunden ({}). Die Claude-App muss ganz beendet und neu gestartet werden.",
                    path.display()
                ),
                None,
            ),
            Err(why) => self.fail(Level::Error, format!("Verbindung zur Claude-App: {why}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> PathBuf {
        PathBuf::from(r"C:\Programme\Mailstash\mailstash.exe")
    }

    #[test]
    fn the_entry_is_added_to_an_empty_or_missing_file() {
        let text = with_entry("", &exe()).unwrap();
        let config: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(config["mcpServers"]["mailstash"]["args"], json!(["--mcp"]));
        assert_eq!(
            config["mcpServers"]["mailstash"]["command"],
            r"C:\Programme\Mailstash\mailstash.exe"
        );
    }

    #[test]
    fn other_servers_and_settings_stay_and_an_old_entry_is_replaced() {
        let old = r#"{"theme":"x","mcpServers":{"other":{"command":"a"},"mailstash":{"command":"old"}}}"#;
        let config: Value = serde_json::from_str(&with_entry(old, &exe()).unwrap()).unwrap();
        assert_eq!(config["theme"], "x");
        assert_eq!(config["mcpServers"]["other"]["command"], "a");
        assert_ne!(config["mcpServers"]["mailstash"]["command"], "old");
    }

    #[test]
    fn a_file_that_is_not_json_is_refused_and_left_alone() {
        assert!(with_entry("{ not json", &exe()).is_err());
        assert!(with_entry("[1]", &exe()).is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(connect(&path, &exe()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    }

    #[test]
    fn writing_keeps_the_old_file_as_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Claude").join("c.json");
        connect(&path, &exe()).unwrap();
        assert!(
            !path.with_extension("json.bak").exists(),
            "nothing to keep the first time"
        );
        connect(&path, &exe()).unwrap();
        assert!(path.with_extension("json.bak").exists());
    }
}
