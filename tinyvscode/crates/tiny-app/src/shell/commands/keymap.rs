//! The shortcuts in effect: each command's default from [`COMMANDS`], with the user's `[keys]`
//! overrides from `config.toml`. Built when the settings apply and published to the window, so
//! the shortcut handling, the palette, the menus and the tooltips show the same keys.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use eframe::egui::{Context, Id};

use super::{COMMANDS, Command, Keys, find};

/// The shortcuts in effect.
#[derive(Default)]
pub struct Keymap {
    /// A command's shortcut set by the user (`None`: unbound), by title.
    overrides: HashMap<&'static str, Option<Keys>>,
    /// Commands taken off a default shortcut that the user gave another command.
    displaced: Vec<&'static str>,
    /// Every bound command, most specific shortcut first.
    ordered: Vec<(&'static Command, Keys)>,
}

impl Keymap {
    /// The keymap for `user` (`[keys]`), and what in it could not be applied. An entry is a
    /// command title (as the palette shows it) and a chord (`"cmd+shift+k"`) or `"none"`;
    /// `<plugin_id>.<command>` entries belong to plugins and are left to them.
    pub fn build(user: &BTreeMap<String, String>) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut overrides = HashMap::new();
        for (name, chord) in user {
            let Some(command) = find(name) else {
                if !name.contains('.') {
                    problems.push(format!("[keys] \"{name}\": no command has that name"));
                }
                continue;
            };
            let keys = if chord.trim().is_empty() || chord.eq_ignore_ascii_case("none") {
                None
            } else if let Some(keys) = crate::host::keys::parse_chord(chord) {
                Some(keys)
            } else {
                problems.push(format!(
                    "[keys] \"{name}\": cannot read the shortcut \"{chord}\""
                ));
                continue;
            };
            overrides.insert(command.title, keys);
        }
        let mut keymap = Self {
            overrides,
            displaced: Vec::new(),
            ordered: Vec::new(),
        };
        keymap.settle_conflicts(&mut problems);
        keymap.ordered = COMMANDS
            .iter()
            .filter_map(|command| Some((command, keymap.keys(command)?)))
            .collect();
        keymap
            .ordered
            .sort_by_key(|(_, keys)| std::cmp::Reverse(keys.specificity()));
        (keymap, problems)
    }

    /// A shortcut the user gave one command is taken off the command that had it by default;
    /// two user shortcuts on one chord keep the first.
    fn settle_conflicts(&mut self, problems: &mut Vec<String>) {
        let mut chosen: Vec<(&'static str, Keys)> = Vec::new();
        let mut titles: Vec<&'static str> = self.overrides.keys().copied().collect();
        titles.sort_unstable();
        for title in titles {
            let Some(Some(keys)) = self.overrides.get(title).copied() else {
                continue;
            };
            if let Some((first, _)) = chosen.iter().find(|(_, k)| same(*k, keys)) {
                problems.push(format!(
                    "[keys] \"{title}\" and \"{first}\" share {}; \"{first}\" keeps it",
                    keys.label()
                ));
                self.overrides.insert(title, None);
                continue;
            }
            chosen.push((title, keys));
            for command in COMMANDS {
                let default = command.keys.filter(|k| same(*k, keys));
                if default.is_some()
                    && command.title != title
                    && !self.overrides.contains_key(command.title)
                {
                    problems.push(format!(
                        "[keys] \"{title}\" takes {} from \"{}\"",
                        keys.label(),
                        command.title
                    ));
                    self.displaced.push(command.title);
                }
            }
        }
    }

    /// The shortcut of `command` in effect.
    pub fn keys(&self, command: &Command) -> Option<Keys> {
        if self.displaced.contains(&command.title) {
            return None;
        }
        match self.overrides.get(command.title) {
            Some(keys) => *keys,
            None => command.keys,
        }
    }

    /// Every bound command, most specific shortcut first (a pressed Ctrl+Shift+P also
    /// satisfies Ctrl+P).
    pub fn ordered(&self) -> &[(&'static Command, Keys)] {
        &self.ordered
    }

    /// Makes this the window's keymap.
    pub fn publish(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(id(), Arc::new(self)));
    }

    /// The window's keymap; the defaults until settings have applied.
    pub fn current(ctx: &Context) -> Arc<Self> {
        ctx.data(|d| d.get_temp::<Arc<Self>>(id()))
            .unwrap_or_else(|| Arc::new(Self::build(&BTreeMap::new()).0))
    }

    /// The label of `command`'s shortcut in effect in the window `ctx`, or `""`.
    pub fn label_in(ctx: &Context, command: &Command) -> String {
        Self::current(ctx)
            .keys(command)
            .map(Keys::label)
            .unwrap_or_default()
    }
}

fn id() -> Id {
    Id::unique("tinyeditor-keymap")
}

fn same(a: Keys, b: Keys) -> bool {
    a.key == b.key && a.modifiers == b.modifiers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn a_user_shortcut_rebinds_a_command_and_takes_its_chord_from_the_default_owner() {
        let save = find("File: Save").unwrap();
        let comment = find("Edit: Toggle Line Comment").unwrap();
        let (keymap, problems) = Keymap::build(&user(&[("Edit: Toggle Line Comment", "cmd+s")]));
        let chord = save.keys.unwrap();
        assert!(keymap.keys(comment).is_some_and(|k| same(k, chord)));
        assert_eq!(keymap.keys(save), None, "the default owner loses the chord");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            keymap
                .ordered()
                .iter()
                .all(|(c, _)| c.title != "File: Save")
        );
    }

    #[test]
    fn unknown_names_bad_chords_and_unbinding_are_reported_or_applied() {
        let (keymap, problems) = Keymap::build(&user(&[
            ("Nope", "cmd+k"),
            ("File: Save", "none"),
            ("Edit: Delete Line", "cmd+nonsense"),
            ("radar.scan", "cmd+j"),
        ]));
        assert_eq!(keymap.keys(find("File: Save").unwrap()), None);
        let delete = find("Edit: Delete Line").unwrap();
        assert_eq!(
            keymap.keys(delete),
            delete.keys,
            "an unreadable chord keeps the default"
        );
        assert_eq!(
            problems.len(),
            2,
            "plugin entries are not reported here: {problems:?}"
        );
    }

    #[test]
    fn without_overrides_the_keymap_is_the_default_table() {
        let (keymap, problems) = Keymap::build(&BTreeMap::new());
        assert!(problems.is_empty());
        assert_eq!(keymap.ordered().len(), super::super::with_keys().len());
    }
}
