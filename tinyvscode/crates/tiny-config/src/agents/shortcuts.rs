//! The `[keys]` table of personal settings: one shortcut override per command.

use anyhow::Result;
use toml_edit::value;

use super::settings::{PersonalSettings, ensure_table};

impl PersonalSettings {
    /// Sets the shortcut of `command` (its palette title) to `chord`, where `"none"` leaves
    /// the command without one. `None` removes the entry, which brings the default back.
    pub fn set_shortcut(&mut self, command: &str, chord: Option<&str>) -> Result<()> {
        self.edit(|doc| {
            let keys = ensure_table(doc.as_table_mut(), "keys")?;
            match chord {
                Some(chord) => {
                    keys.insert(command, value(chord));
                }
                None => {
                    keys.remove(command);
                }
            }
            Ok(())
        })
    }
}
