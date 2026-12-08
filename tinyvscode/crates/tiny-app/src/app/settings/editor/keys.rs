//! The Keyboard Shortcuts page: every command with the shortcut in effect. Clicking a
//! command waits for its new keys, shows what they would be taken from, and saves them to
//! `[keys]` of `config.toml`.

use std::collections::BTreeMap;

use egui::{Event, Key, Modifiers, Ui};

use super::{Section, SettingsEditor, layout, operations::Change};
use crate::app::{App, Tab};
use crate::host::keys::parse_chord;
use crate::look::design;
use crate::shell::commands::{COMMANDS, Keymap, Keys, Scope};

/// A plugin command that declares a shortcut.
pub(super) struct PluginKey {
    /// Its name in `[keys]`: `<plugin id>.<command>`.
    id: String,
    title: String,
    /// The shortcut the plugin asks for.
    default: String,
}

/// What the page shows and waits for.
#[derive(Default)]
pub(super) struct KeysView {
    /// The text that narrows the list, by command name or shortcut.
    filter: String,
    /// The command whose new keys the page waits for, by its name in `[keys]`.
    recording: Option<String>,
    /// The keys pressed for it so far.
    taken: Option<Keys>,
    pub(super) plugins: Vec<PluginKey>,
}

/// A row of the page.
struct Entry {
    /// The name in `[keys]`.
    id: String,
    title: String,
    keys: Option<Keys>,
    /// The user set this shortcut.
    changed: bool,
    has_default: bool,
    scope: Scope,
    plugin: bool,
}

impl App {
    pub(in crate::app) fn open_keyboard_shortcuts(&mut self) {
        self.open_settings(None);
        if let Some(Tab::Settings(editor)) = self.tabs.get_mut(self.active_tab) {
            SettingsEditor::select_section(editor, Section::Keys);
        }
    }

    /// The shortcuts the enabled plugins declare, for the page.
    pub(super) fn plugin_key_rows(&self) -> Vec<PluginKey> {
        let mut rows = Vec::new();
        for plugin in self.plugins.iter().filter(|plugin| plugin.is_enabled()) {
            for decl in &plugin.manifest.keybindings {
                let name = plugin
                    .commands()
                    .iter()
                    .find(|command| command.id == decl.command)
                    .map_or(decl.command.as_str(), |command| command.title.as_str());
                rows.push(PluginKey {
                    id: format!("{}.{}", plugin.id, decl.command),
                    title: format!("{}: {name}", plugin.name()),
                    default: decl.key.clone(),
                });
            }
        }
        rows
    }
}

/// What the keyboard said while the page waits.
enum Typed {
    Cancel,
    Confirm,
    Press(Modifiers, Key),
}

fn typed(ui: &Ui) -> Option<Typed> {
    ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some(match key {
                Key::Escape if modifiers.is_none() => Typed::Cancel,
                Key::Enter if modifiers.is_none() => Typed::Confirm,
                _ => Typed::Press(*modifiers, *key),
            }),
            _ => None,
        })
    })
}

/// The shortcut as `[keys]` reads it back, so it compares equal to the built-in ones.
fn canonical(keys: Keys) -> Keys {
    parse_chord(&keys.chord()).unwrap_or(keys)
}

/// The keys so far (`taken`) with one more press. The first press needs Ctrl, Cmd or Alt, or
/// is a function key: anything else is text to type. A press after it is the second of a
/// two-key shortcut, which a plugin command cannot have.
fn with_press(taken: Option<Keys>, modifiers: Modifiers, key: Key, plugin: bool) -> Option<Keys> {
    let single = Keys {
        modifiers,
        key,
        shell_first: false,
        then: None,
    };
    match taken {
        Some(first) if first.then.is_none() && !plugin => Some(canonical(Keys {
            then: Some((modifiers, key)),
            ..first
        })),
        _ => {
            let function = key.name().starts_with('F') && key.name().len() > 1;
            let held = modifiers.ctrl || modifiers.command || modifiers.alt;
            (function || held).then(|| canonical(single))
        }
    }
}

impl KeysView {
    fn entries(&self, keymap: &Keymap, user: &BTreeMap<String, String>) -> Vec<Entry> {
        let builtin = COMMANDS.iter().map(|command| Entry {
            id: command.title.to_owned(),
            title: command.title.to_owned(),
            keys: keymap.keys(command),
            changed: user.contains_key(command.title),
            has_default: command.keys.is_some(),
            scope: command.scope,
            plugin: false,
        });
        let plugins = self.plugins.iter().map(|plugin| {
            let chord = user.get(&plugin.id).unwrap_or(&plugin.default);
            Entry {
                id: plugin.id.clone(),
                title: plugin.title.clone(),
                keys: parse_chord(chord),
                changed: user.contains_key(&plugin.id),
                has_default: true,
                scope: Scope::Any,
                plugin: true,
            }
        });
        builtin.chain(plugins).collect()
    }

    fn stop(&mut self) {
        self.recording = None;
        self.taken = None;
    }

    /// Draws the page. Returns the change to save.
    pub(super) fn show(&mut self, ui: &mut Ui, user: &BTreeMap<String, String>) -> Option<Change> {
        let keymap = Keymap::current(ui.ctx());
        let entries = self.entries(&keymap, user);
        let mut change = None;
        let active = entries
            .iter()
            .find(|entry| Some(&entry.id) == self.recording.as_ref());
        if let Some(entry) = active {
            Keymap::set_recording(ui.ctx());
            match typed(ui) {
                Some(Typed::Cancel) => self.stop(),
                Some(Typed::Confirm) => change = self.save(&keymap, entry),
                Some(Typed::Press(modifiers, key)) => {
                    self.taken =
                        with_press(self.taken, modifiers, key, entry.plugin).or(self.taken);
                }
                None => {}
            }
        }
        ui.add_enabled(
            self.recording.is_none(),
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Search by command or shortcut")
                .desired_width(layout::FORM_WIDTH.min(ui.available_width())),
        );
        ui.add_space(2.0 * design::UNIT);
        let needle = self.filter.trim().to_lowercase();
        ui.spacing_mut().item_spacing.y = 0.0;
        for entry in &entries {
            let label = entry.keys.map(Keys::label).unwrap_or_default();
            if !needle.is_empty()
                && !entry.title.to_lowercase().contains(&needle)
                && !label.to_lowercase().contains(&needle)
            {
                continue;
            }
            let recording = self.recording.as_ref() == Some(&entry.id);
            let shown = match (recording, self.taken) {
                (true, Some(taken)) => taken.label(),
                (true, None) => String::new(),
                (false, _) => label.clone(),
            };
            if row(ui, entry, &shown, recording) {
                self.taken = None;
                self.recording = (!recording).then(|| entry.id.clone());
                // The search box gives the keyboard up, so the new keys are not typed in it.
                if let Some(id) = ui.memory(egui::Memory::focused) {
                    ui.memory_mut(|memory| memory.surrender_focus(id));
                }
            }
            if recording {
                change = change.or(self.choices(ui, &keymap, entry, &label));
            }
        }
        change
    }

    /// Why the keys pressed cannot be saved for `entry`, or what saving them takes away.
    fn warning(&self, keymap: &Keymap, entry: &Entry) -> (bool, String) {
        let Some(taken) = self.taken else {
            return (false, "Press the new keys. Esc cancels.".to_owned());
        };
        let owner = keymap.owner(taken, entry.scope, &entry.id);
        match owner {
            Some(owner) if entry.plugin => (
                false,
                format!("{owner} has these keys, and a plugin command cannot take them."),
            ),
            Some(owner) => (
                true,
                format!("Enter saves, and takes these keys from {owner}."),
            ),
            None if taken.then.is_none() && !entry.plugin => (
                true,
                "Enter saves. Another key makes it a two-key shortcut.".to_owned(),
            ),
            None => (true, "Enter saves.".to_owned()),
        }
    }

    fn save(&mut self, keymap: &Keymap, entry: &Entry) -> Option<Change> {
        let (allowed, _) = self.warning(keymap, entry);
        let taken = self.taken.filter(|_| allowed)?;
        self.stop();
        Some(bind(keymap, entry, taken))
    }

    /// What to do with the command being changed, under its row.
    fn choices(
        &mut self,
        ui: &mut Ui,
        keymap: &Keymap,
        entry: &Entry,
        label: &str,
    ) -> Option<Change> {
        let mut change = None;
        let (allowed, text) = self.warning(keymap, entry);
        ui.add_space(design::UNIT);
        ui.horizontal(|ui| {
            ui.add_space(f32::from(design::PAD));
            let title = &entry.title;
            if ui.add_enabled(allowed, egui::Button::new("Save")).clicked() {
                change = self.save(keymap, entry);
            }
            if ui
                .add_enabled(entry.changed, egui::Button::new("Reset to Default"))
                .clicked()
            {
                let saved = format!("{title} has its default shortcut again");
                change = Some(Change::Shortcut(entry.id.clone(), None, saved));
            }
            if ui
                .add_enabled(!label.is_empty(), egui::Button::new("Remove Shortcut"))
                .clicked()
            {
                // A command with no default needs no entry to have no shortcut.
                let chord = entry.has_default.then(|| "none".to_owned());
                let saved = format!("{title} has no shortcut");
                change = Some(Change::Shortcut(entry.id.clone(), chord, saved));
            }
            if ui.button("Cancel").clicked() || change.is_some() {
                self.stop();
            }
            ui.add_space(design::UNIT);
            layout::note(ui, &text);
        });
        ui.add_space(design::UNIT);
        change
    }
}

/// Gives `entry` the shortcut `keys`, and says which command had it.
fn bind(keymap: &Keymap, entry: &Entry, keys: Keys) -> Change {
    let mut saved = format!("{} is now {}", entry.title, keys.label());
    if let Some(owner) = keymap.owner(keys, entry.scope, &entry.id) {
        saved = format!("{saved}, taken from {owner}");
    }
    Change::Shortcut(entry.id.clone(), Some(keys.chord()), saved)
}

/// A command's row: its name, "changed" when the user set its shortcut, and the shortcut as
/// keycaps at the right. Returns whether it was clicked.
fn row(ui: &mut Ui, entry: &Entry, label: &str, recording: bool) -> bool {
    let (rect, response) = design::list_row(ui, recording);
    let pad = f32::from(design::PAD);
    let weak = ui.visuals().weak_text_color();
    let right = rect.right() - pad;
    let keys_left = design::keycaps(ui, right, rect.center().y, rect.width() / 2.0, label);
    let note = if entry.changed { "  changed" } else { "" };
    let job = design::row_text(
        ui,
        &[(&entry.title, ui.visuals().text_color()), (note, weak)],
    );
    let galley = design::one_line(ui, job, keys_left - rect.left() - 3.0 * pad);
    design::paint_left(ui, rect, rect.left() + pad, galley);
    let hint = if label.is_empty() {
        "Click, then press the keys for this command".to_owned()
    } else {
        format!("{label} · click, then press the new keys")
    };
    response.on_hover_text(hint).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_config::PersonalSettings;

    fn entry(view: &KeysView, keymap: &Keymap, title: &str) -> Entry {
        view.entries(keymap, &BTreeMap::new())
            .into_iter()
            .find(|entry| entry.title == title)
            .unwrap()
    }

    #[test]
    fn a_new_shortcut_is_saved_applies_and_resets_to_the_default() {
        let home = tempfile::tempdir().unwrap();
        let title = "View: Toggle Terminal";
        let command = crate::shell::commands::find(title).unwrap();
        let (defaults, _) = Keymap::build(&BTreeMap::new());
        let view = KeysView::default();
        let keys = with_press(None, Modifiers::COMMAND | Modifiers::ALT, Key::K, false).unwrap();
        let settings = PersonalSettings::load(home.path()).unwrap();
        let change = bind(&defaults, &entry(&view, &defaults, title), keys);
        let reply = change.run(home.path(), Some(settings));
        assert!(reply.status.starts_with(title), "{}", reply.status);
        let settings = reply.settings.unwrap();
        let (keymap, problems) = Keymap::build(&settings.config.keys);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(keymap.keys(command).map(Keys::label), Some(keys.label()));

        let reset = Change::Shortcut(title.into(), None, String::new());
        let settings = reset.run(home.path(), Some(settings)).settings.unwrap();
        assert!(settings.config.keys.is_empty());
        assert!(
            PersonalSettings::load(home.path())
                .unwrap()
                .config
                .keys
                .is_empty()
        );
    }

    #[test]
    fn keys_another_command_has_are_named_before_and_after_saving() {
        let (defaults, _) = Keymap::build(&BTreeMap::new());
        let save = crate::shell::commands::find("File: Save").unwrap();
        let mut view = KeysView::default();
        view.taken = save.keys;
        let terminal = entry(&view, &defaults, "View: Toggle Terminal");
        let (allowed, text) = view.warning(&defaults, &terminal);
        assert!(allowed && text.contains("File: Save"), "{text}");
        let Change::Shortcut(_, chord, saved) = bind(&defaults, &terminal, save.keys.unwrap())
        else {
            unreachable!("bind makes a shortcut change")
        };
        assert!(saved.ends_with("taken from File: Save"), "{saved}");
        assert_eq!(chord.as_deref(), Some("cmd+s"));
        // A plugin command cannot take a built-in shortcut.
        let plugin = Entry {
            plugin: true,
            ..terminal
        };
        assert!(!view.warning(&defaults, &plugin).0);
    }

    #[test]
    fn a_second_press_makes_a_two_key_shortcut_that_reads_back() {
        let first = with_press(None, Modifiers::COMMAND, Key::K, false).unwrap();
        assert_eq!(with_press(None, Modifiers::NONE, Key::A, false), None);
        let both = with_press(Some(first), Modifiers::NONE, Key::A, false).unwrap();
        assert_eq!(both.chord(), "cmd+k a");
        assert_eq!(
            parse_chord(&both.chord()).map(Keys::label),
            Some(both.label())
        );
        // A plugin command keeps one press: the next one starts over.
        let again = with_press(Some(first), Modifiers::COMMAND, Key::J, true).unwrap();
        assert!(again.then.is_none() && again.key == Key::J);
    }
}
