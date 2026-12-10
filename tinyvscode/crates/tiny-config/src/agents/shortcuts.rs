//! The `[keys]` table of personal settings (one shortcut override per command), and the
//! agent notification switch.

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

impl PersonalSettings {
    /// Sets `[agent] notify_when_unfocused`: whether a chat that finishes, fails or needs an
    /// approval while the window is in the background tells the system's notifications.
    pub fn set_notify_when_unfocused(&mut self, on: bool) -> Result<()> {
        self.edit(|doc| {
            ensure_table(doc.as_table_mut(), "agent")?.insert("notify_when_unfocused", value(on));
            Ok(())
        })
    }
}

#[cfg(test)]
mod notify_tests {
    use super::PersonalSettings;

    #[test]
    fn the_background_notification_setting_is_kept_in_the_settings_file() {
        let home = tempfile::tempdir().unwrap();
        let mut settings = PersonalSettings::load(home.path()).unwrap();
        assert!(settings.config.agent.notify_when_unfocused, "on by default");
        settings.set_notify_when_unfocused(false).unwrap();
        assert!(!settings.config.agent.notify_when_unfocused);
        let reloaded = PersonalSettings::load(home.path()).unwrap();
        assert!(!reloaded.config.agent.notify_when_unfocused, "persisted");
        let text = std::fs::read_to_string(home.path().join("config.toml")).unwrap();
        assert!(text.contains("notify_when_unfocused = false"), "{text}");
    }
}
