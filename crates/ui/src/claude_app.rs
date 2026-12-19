//! Connects the Claude app to Mailstash: one entry in its `claude_desktop_config.json` that starts
//! `mailstash --mcp` (see the stdio door in the program's `mcp_bridge`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::*;

const FILE: &str = "claude_desktop_config.json";

/// The Claude app's settings files. The app from the Microsoft Store has its own copy of
/// `%APPDATA%` under `%LOCALAPPDATA%\Packages` and does not read the usual one.
fn config_paths() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let mut paths = Vec::new();
    if cfg!(target_os = "windows") {
        paths.extend(var("APPDATA").map(|dir| dir.join("Claude").join(FILE)));
        if let Some(local) = var("LOCALAPPDATA") {
            paths.extend(store_configs(&local.join("Packages")));
        }
    } else if cfg!(target_os = "macos") {
        paths.extend(var("HOME").map(|home| home.join("Library/Application Support/Claude").join(FILE)));
    }
    paths
}

/// The settings files of a Claude app installed from the Store, found under `packages`.
fn store_configs(packages: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(packages) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("Claude_"))
        .map(|entry| entry.path().join("LocalCache/Roaming/Claude"))
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.join(FILE))
        .collect()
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

/// `text` without the `mailstash` server entry; `None` when there is none.
fn without_entry(text: &str) -> Result<Option<String>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let mut config: Value =
        serde_json::from_str(text).map_err(|e| format!("die Einstellungsdatei der Claude-App ist kein JSON: {e}"))?;
    let removed = config
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|servers| servers.remove("mailstash"));
    if removed.is_none() {
        return Ok(None);
    }
    serde_json::to_string_pretty(&config)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Takes the entry out of `path`; the old file is kept as `.bak`. Whether there was one.
fn disconnect(path: &Path) -> Result<bool, String> {
    let old = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let Some(new) = without_entry(&old)? else {
        return Ok(false);
    };
    std::fs::write(path.with_extension("json.bak"), &old).map_err(|e| e.to_string())?;
    std::fs::write(path, new).map_err(|e| e.to_string())?;
    Ok(true)
}

impl MailstashApp {
    /// The button "Verbindung entfernen".
    pub(crate) fn disconnect_claude_app(&mut self) {
        let result = config_paths()
            .iter()
            .try_fold(false, |any, path| disconnect(path).map(|removed| any || removed));
        match result {
            Ok(true) => self.session.event(
                "Von der Claude-App getrennt. Die Claude-App muss ganz beendet und neu gestartet werden.",
                None,
            ),
            Ok(false) => self
                .session
                .event("Mailstash ist in der Claude-App nicht eingetragen.", None),
            Err(why) => self.fail(Level::Error, format!("Claude-App nicht getrennt: {why}")),
        }
    }

    /// The button "Mit Claude-App verbinden".
    pub(crate) fn connect_claude_app(&mut self) {
        let paths = config_paths();
        let result = match std::env::current_exe() {
            _ if paths.is_empty() => Err("für dieses System ist die Claude-App nicht bekannt".to_string()),
            Ok(exe) => paths.iter().try_for_each(|path| connect(path, &exe)),
            Err(e) => Err(e.to_string()),
        };
        match result {
            Ok(()) => {
                let files: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
                self.session.event(
                    format!(
                        "Mit der Claude-App verbunden ({}). Die Claude-App muss ganz beendet und neu gestartet werden.",
                        files.join(", ")
                    ),
                    None,
                );
            }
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

    #[test]
    fn the_store_apps_own_settings_folder_is_found() {
        let packages = tempfile::tempdir().unwrap();
        let claude = packages.path().join("Claude_abc/LocalCache/Roaming/Claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::create_dir_all(packages.path().join("Other_abc/LocalCache/Roaming/Claude")).unwrap();
        assert_eq!(store_configs(packages.path()), [claude.join(FILE)]);
    }

    #[test]
    fn removing_takes_only_the_mailstash_entry() {
        let old = r#"{"theme":"x","mcpServers":{"other":{"command":"a"},"mailstash":{"command":"b"}}}"#;
        let new: Value = serde_json::from_str(&without_entry(old).unwrap().unwrap()).unwrap();
        assert_eq!(new, json!({"theme": "x", "mcpServers": {"other": {"command": "a"}}}));
        assert_eq!(without_entry(r#"{"theme":"x"}"#).unwrap(), None);
        assert_eq!(without_entry("").unwrap(), None);
        assert!(without_entry("{ not json").is_err());
    }
}
