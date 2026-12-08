//! Every command of the app, once: its name in the command palette, its keyboard shortcut and
//! what it does. The palette, the shortcut handling, the welcome screen, the top menu bar,
//! and the README's key table all read this list.

mod catalog;
pub mod keymap;
#[cfg(test)]
mod tests;
mod workbench;

use std::sync::OnceLock;

use eframe::egui::{Key, Modifiers};

use crate::app::Action;
pub use keymap::Keymap;

/// A keyboard shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub modifiers: Modifiers,
    pub key: Key,
    /// Outside macOS this combination is a shell key (Ctrl+P, Ctrl+W, …): while a terminal
    /// has focus it goes to the shell, not to the app.
    pub shell_first: bool,
    /// The second key press of a two-key shortcut (`Cmd+K Cmd+S`).
    pub then: Option<(Modifiers, Key)>,
}

/// A command's default shortcut on each platform.
#[derive(Clone, Copy)]
pub(super) struct Bind {
    mac: Option<Keys>,
    other: Option<Keys>,
}

/// No default shortcut.
pub(super) const NONE: Bind = Bind {
    mac: None,
    other: None,
};

impl Bind {
    const fn on(self, mac: bool) -> Option<Keys> {
        if mac { self.mac } else { self.other }
    }
}

pub(super) const COMMAND: Modifiers = Modifiers::COMMAND;
pub(super) const COMMAND_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
pub(super) const COMMAND_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);
pub(super) const CTRL: Modifiers = Modifiers::CTRL;
pub(super) const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
pub(super) const ALT: Modifiers = Modifiers::ALT;
pub(super) const SHIFT_ALT: Modifiers = Modifiers::SHIFT.plus(Modifiers::ALT);
/// Ctrl+Cmd on macOS; plain Ctrl elsewhere, where the two are one key.
pub(super) const CTRL_COMMAND: Modifiers = Modifiers::CTRL.plus(Modifiers::COMMAND);

/// The default that differs by platform, as VS Code's does: `mac` on macOS, `other` on
/// Windows and Linux.
pub(super) const fn per(mac: Bind, other: Bind) -> Bind {
    Bind {
        mac: mac.mac,
        other: other.other,
    }
}

/// `key` with the modifiers `mac` on macOS and `other` elsewhere.
pub(super) const fn per_mods(mac: Modifiers, other: Modifiers, key: Key) -> Bind {
    per(keys(mac, key), keys(other, key))
}

/// A two-key shortcut: `first` with Cmd/Ctrl, then `then` with `modifiers`.
pub(super) const fn chord(first: Key, modifiers: Modifiers, then: Key) -> Bind {
    let keys = Some(Keys {
        modifiers: COMMAND,
        key: first,
        shell_first: false,
        then: Some((modifiers, then)),
    });
    Bind {
        mac: keys,
        other: keys,
    }
}

/// Where a command's shortcut applies. A scoped command is tried before an unscoped one on
/// the same keys, so F2 renames a file in the Files view and a symbol in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Any,
    /// While the editor's text has the keyboard.
    Editor,
    /// While the Files view has the keyboard.
    Files,
    /// While a terminal has the keyboard.
    Terminal,
}

pub(super) const fn keys(modifiers: Modifiers, key: Key) -> Bind {
    let keys = Some(Keys {
        modifiers,
        key,
        shell_first: false,
        then: None,
    });
    Bind {
        mac: keys,
        other: keys,
    }
}

/// A shortcut that yields to the shell (see [`Keys::shell_first`]).
pub(super) const fn shell_first(modifiers: Modifiers, key: Key) -> Bind {
    let keys = Some(Keys {
        modifiers,
        key,
        shell_first: true,
        then: None,
    });
    Bind {
        mac: keys,
        other: keys,
    }
}

/// One key press as the user reads it.
fn press_label(modifiers: Modifiers, key: Key, mac: bool) -> String {
    let mut parts = Vec::new();
    if modifiers.ctrl || (modifiers.command && !mac) {
        parts.push("Ctrl");
    }
    if modifiers.command && mac {
        parts.push("Cmd");
    }
    if modifiers.alt {
        parts.push("Alt");
    }
    if modifiers.shift {
        parts.push("Shift");
    }
    parts.push(key.symbol_or_name());
    parts.join("+")
}

/// One key press as `[keys]` spells it.
fn press_chord(modifiers: Modifiers, key: Key) -> String {
    let mut parts = Vec::new();
    if modifiers.ctrl && (cfg!(target_os = "macos") || !modifiers.command) {
        parts.push("ctrl".to_owned());
    }
    if modifiers.command {
        parts.push("cmd".to_owned());
    }
    if modifiers.alt {
        parts.push("alt".to_owned());
    }
    if modifiers.shift {
        parts.push("shift".to_owned());
    }
    parts.push(key.name().to_ascii_lowercase());
    parts.join("+")
}

impl Keys {
    /// How the shortcut is written for the user: `Cmd+Shift+P` on macOS, `Ctrl+Shift+P`
    /// elsewhere.
    pub fn label(self) -> String {
        self.label_for(cfg!(target_os = "macos"))
    }

    /// The label on macOS (`mac`) or on Windows and Linux; two key presses are separated
    /// by a space (`Cmd+K Cmd+S`).
    pub(super) fn label_for(self, mac: bool) -> String {
        let first = press_label(self.modifiers, self.key, mac);
        match self.then {
            Some((modifiers, key)) => format!("{first} {}", press_label(modifiers, key, mac)),
            None => first,
        }
    }

    /// How the shortcut is written in `[keys]` of `config.toml`: `cmd+shift+p`, or
    /// `cmd+k cmd+s` for two key presses. `cmd` is Cmd on macOS and Ctrl elsewhere; the key
    /// is spelled by name (`arrowup`, `minus`), so the text reads back with
    /// [`crate::host::keys::parse_chord`].
    pub fn chord(self) -> String {
        let first = press_chord(self.modifiers, self.key);
        match self.then {
            Some((modifiers, key)) => format!("{first} {}", press_chord(modifiers, key)),
            None => first,
        }
    }

    /// How specific the shortcut is. Shortcuts are tried most specific first, because a
    /// pressed Ctrl+Shift+P also satisfies Ctrl+P.
    fn specificity(self) -> u8 {
        let m = self.modifiers;
        u8::from(m.command) + u8::from(m.ctrl) + u8::from(m.alt) + u8::from(m.shift)
    }
}

/// Joins the two halves of the catalog at compile time.
const fn joined<const N: usize>(a: &[Command], b: &[Command]) -> [Command; N] {
    let mut all = [a[0]; N];
    let mut at = 0;
    while at < N {
        all[at] = if at < a.len() { a[at] } else { b[at - a.len()] };
        at += 1;
    }
    all
}

/// Every command, in the order the palette lists them.
pub const COMMANDS: &[Command] = &joined::<{ catalog::EDITING.len() + workbench::WORKBENCH.len() }>(
    catalog::EDITING,
    workbench::WORKBENCH,
);

#[derive(Clone, Copy)]
pub struct Command {
    /// The name in the command palette.
    pub title: &'static str,
    /// The default shortcut on this platform.
    pub keys: Option<Keys>,
    /// The default on the other kind of platform (Windows and Linux when this is macOS),
    /// kept so one build can check both tables.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "read by the tests of both tables")
    )]
    pub(super) foreign: Option<Keys>,
    pub action: fn() -> Action,
    /// Listed on the empty-editor watermark when no tab is open.
    pub welcome: bool,
    /// Where the shortcut applies.
    pub scope: Scope,
}

/// A command whose shortcut applies only in `scope`.
pub(super) const fn scoped(
    title: &'static str,
    keys: Bind,
    scope: Scope,
    action: fn() -> Action,
) -> Command {
    Command {
        title,
        keys: keys.on(MAC),
        foreign: keys.on(!MAC),
        action,
        welcome: false,
        scope,
    }
}

pub(super) const fn command(title: &'static str, keys: Bind, action: fn() -> Action) -> Command {
    Command {
        title,
        keys: keys.on(MAC),
        foreign: keys.on(!MAC),
        action,
        welcome: false,
        scope: Scope::Any,
    }
}

pub(super) const fn welcome(title: &'static str, keys: Bind, action: fn() -> Action) -> Command {
    Command {
        title,
        keys: keys.on(MAC),
        foreign: keys.on(!MAC),
        action,
        welcome: true,
        scope: Scope::Any,
    }
}

const MAC: bool = cfg!(target_os = "macos");

impl Command {
    /// The default shortcut on macOS (`mac`) or on Windows and Linux.
    #[cfg(test)]
    pub(super) fn keys_on(&self, mac: bool) -> Option<Keys> {
        if mac == MAC { self.keys } else { self.foreign }
    }
}

/// The order shortcuts are tried in: most specific first, a scoped command before an
/// unscoped one on the same keys, and a two-key shortcut before a one-key one that is its
/// first press.
pub(super) fn order(command: &Command, keys: Keys) -> impl Ord {
    std::cmp::Reverse((
        keys.specificity(),
        command.scope != Scope::Any,
        keys.then.is_some(),
    ))
}

/// The command with this palette name.
pub fn find(title: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.title == title)
}

/// The commands that have a shortcut, most specific shortcut first.
pub fn with_keys() -> &'static [(&'static Command, Keys)] {
    static ORDERED: OnceLock<Vec<(&'static Command, Keys)>> = OnceLock::new();
    ORDERED.get_or_init(|| {
        let mut ordered: Vec<_> = COMMANDS
            .iter()
            .filter_map(|command| Some((command, command.keys?)))
            .collect();
        ordered.sort_by_key(|(command, keys)| order(command, *keys));
        ordered
    })
}
