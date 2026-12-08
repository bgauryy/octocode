//! The shortcuts in effect: each command's default from [`COMMANDS`], with the user's `[keys]`
//! overrides from `config.toml`. Built when the settings apply and published to the window, so
//! the shortcut handling, the palette, the menus and the tooltips show the same keys.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use eframe::egui::{Context, Id, Key, Modifiers};

use super::{COMMANDS, Command, Keys, Scope, find};

/// One key press: its modifiers and its key.
pub type Press = (Modifiers, Key);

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
            .sort_by_key(|(command, keys)| super::order(command, *keys));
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
                let default = command.keys.filter(|k| clash(*k, keys));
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

impl Keymap {
    /// Says that the Keyboard Shortcuts page waits for keys this frame, so the next frame's
    /// shortcut handling leaves them to it.
    pub fn set_recording(ctx: &Context) {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(recording_id(), frame));
    }

    /// Whether the Keyboard Shortcuts page waited for keys in the last frame.
    pub fn recording(ctx: &Context) -> bool {
        let last = ctx.data(|d| d.get_temp::<u64>(recording_id()));
        last.is_some_and(|last| last + 1 >= ctx.cumulative_frame_nr())
    }

    /// `text` followed by the shortcut in effect of the command `title` in brackets, for a
    /// tooltip: `Go Back (Alt+⏴)`.
    pub fn hint(ctx: &Context, text: &str, title: &str) -> String {
        match find(title).map(|command| Self::label_in(ctx, command)) {
            Some(keys) if !keys.is_empty() => format!("{text} ({keys})"),
            _ => text.to_owned(),
        }
    }

    /// The other command that `keys` would be taken from, by title: one in the same place
    /// (`scope`) with these keys, or with a two-key shortcut that starts with them.
    pub fn owner(&self, keys: Keys, scope: Scope, except: &str) -> Option<&'static str> {
        self.ordered
            .iter()
            .find(|(command, k)| {
                clash(*k, keys)
                    && command.title != except
                    && (command.scope == scope
                        || command.scope == Scope::Any
                        || scope == Scope::Any)
            })
            .map(|(command, _)| command.title)
    }

    /// The first key press of a two-key shortcut that waits for its second.
    pub fn pending(ctx: &Context) -> Option<Press> {
        ctx.data(|d| d.get_temp::<Option<Press>>(pending_id()))
            .flatten()
    }

    /// Sets or clears the first key press that waits for its second.
    pub fn set_pending(ctx: &Context, press: Option<Press>) {
        ctx.data_mut(|d| d.insert_temp(pending_id(), press));
    }
}

fn id() -> Id {
    Id::unique("tinyeditor-keymap")
}

fn pending_id() -> Id {
    Id::unique("tinyeditor-keymap-pending")
}

fn recording_id() -> Id {
    Id::unique("tinyeditor-keymap-recording")
}

/// The modifiers of a key press as the platform tells them apart: outside macOS Ctrl and
/// the command key are one key, so `ctrl+k` and `cmd+k` are too.
fn held(m: Modifiers) -> (bool, bool, bool, bool) {
    if cfg!(target_os = "macos") {
        (m.ctrl, m.command, m.alt, m.shift)
    } else {
        (false, m.ctrl || m.command, m.alt, m.shift)
    }
}

/// Whether two key presses are one.
pub fn same_press(a: Press, b: Press) -> bool {
    a.1 == b.1 && held(a.0) == held(b.0)
}

/// Whether two shortcuts are the same key presses.
fn same(a: Keys, b: Keys) -> bool {
    same_press((a.modifiers, a.key), (b.modifiers, b.key))
        && match (a.then, b.then) {
            (Some(a), Some(b)) => same_press(a, b),
            (None, None) => true,
            _ => false,
        }
}

/// Whether two shortcuts cannot both work: they are the same, or one is the first key
/// press of the other.
fn clash(a: Keys, b: Keys) -> bool {
    same_press((a.modifiers, a.key), (b.modifiers, b.key))
        && (same(a, b) || a.then.is_none() || b.then.is_none())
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
