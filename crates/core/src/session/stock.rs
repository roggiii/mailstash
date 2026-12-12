//! Keeping the inventory list in its file.

use super::*;

impl Session {
    /// Keeps the inventory list in this JSON file, reading what is already there. A file that cannot
    /// be read is never overwritten: the problem is reported in `inventory_file_error` instead.
    pub fn with_inventory_file(mut self, path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Inventory>(&text) {
                Ok(inventory) => {
                    self.inventory = inventory;
                    self.inventory_path = Some(path);
                }
                Err(err) => {
                    self.inventory_file_error = Some(format!(
                        "{} ist beschädigt ({err}) und wird nicht überschrieben",
                        path.display()
                    ));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.inventory_path = Some(path),
            Err(err) => {
                self.inventory_file_error = Some(format!("{} nicht lesbar: {err}", path.display()));
            }
        }
        self
    }

    /// Writes the inventory list to its file (after the person edited it, or an action changed it).
    pub fn save_inventory(&self) -> bool {
        let Some(path) = &self.inventory_path else {
            return true;
        };
        serde_json::to_string_pretty(&self.inventory)
            .ok()
            .is_some_and(|json| std::fs::write(path, json).is_ok())
    }
}
