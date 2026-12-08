//! Every command of the app, once: its name in the command palette, its keyboard shortcut and
//! what it does. The palette, the shortcut handling, the welcome screen, the top menu bar,
//! and the README's key table all read this list.

mod catalog;
mod keymap;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use eframe::egui::{Key, Modifiers};

use crate::app::Action;
pub use catalog::COMMANDS;
pub use keymap::Keymap;

/// A keyboard shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub modifiers: Modifiers,
    pub key: Key,
    /// Outside macOS this combination is a shell key (Ctrl+P, Ctrl+W, …): while a terminal
    /// has focus it goes to the shell, not to the app.
    pub shell_first: bool,
}

pub(super) const COMMAND: Modifiers = Modifiers::COMMAND;
pub(super) const COMMAND_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
pub(super) const COMMAND_ALT: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);
pub(super) const CTRL: Modifiers = Modifiers::CTRL;
pub(super) const CTRL_SHIFT: Modifiers = Modifiers::CTRL.plus(Modifiers::SHIFT);
pub(super) const ALT: Modifiers = Modifiers::ALT;
pub(super) const SHIFT_ALT: Modifiers = Modifiers::SHIFT.plus(Modifiers::ALT);

#[expect(
    clippy::unnecessary_wraps,
    reason = "builds the `Some` of a command's `keys` field inside the const table"
)]
pub(super) const fn keys(modifiers: Modifiers, key: Key) -> Option<Keys> {
    Some(Keys {
        modifiers,
        key,
        shell_first: false,
    })
}

/// A shortcut that yields to the shell (see [`Keys::shell_first`]).
#[expect(
    clippy::unnecessary_wraps,
    reason = "builds the `Some` of a command's `keys` field inside the const table"
)]
pub(super) const fn shell_first(modifiers: Modifiers, key: Key) -> Option<Keys> {
    Some(Keys {
        modifiers,
        key,
        shell_first: true,
    })
}

impl Keys {
    /// How the shortcut is written for the user: `Cmd+Shift+P` on macOS, `Ctrl+Shift+P`
    /// elsewhere.
    pub fn label(self) -> String {
        self.label_for(cfg!(target_os = "macos"))
    }

    fn label_for(self, mac: bool) -> String {
        let mut parts = Vec::new();
        if self.modifiers.command && mac {
            parts.push("Cmd");
        }
        if self.modifiers.ctrl || (self.modifiers.command && !mac) {
            parts.push("Ctrl");
        }
        if self.modifiers.alt {
            parts.push("Alt");
        }
        if self.modifiers.shift {
            parts.push("Shift");
        }
        parts.push(self.key.symbol_or_name());
        parts.join("+")
    }

    /// How specific the shortcut is. Shortcuts are tried most specific first, because a
    /// pressed Ctrl+Shift+P also satisfies Ctrl+P.
    fn specificity(self) -> u8 {
        let m = self.modifiers;
        u8::from(m.command) + u8::from(m.ctrl) + u8::from(m.alt) + u8::from(m.shift)
    }
}

pub struct Command {
    /// The name in the command palette.
    pub title: &'static str,
    pub keys: Option<Keys>,
    pub action: fn() -> Action,
    /// Listed on the empty-editor watermark when no tab is open.
    pub welcome: bool,
}

pub(super) const fn command(
    title: &'static str,
    keys: Option<Keys>,
    action: fn() -> Action,
) -> Command {
    Command {
        title,
        keys,
        action,
        welcome: false,
    }
}

pub(super) const fn welcome(
    title: &'static str,
    keys: Option<Keys>,
    action: fn() -> Action,
) -> Command {
    Command {
        title,
        keys,
        action,
        welcome: true,
    }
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
        ordered.sort_by_key(|(_, keys)| std::cmp::Reverse(keys.specificity()));
        ordered
    })
}
