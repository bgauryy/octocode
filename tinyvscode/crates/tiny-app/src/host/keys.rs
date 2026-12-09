//! Chord parser and conflict-safe keybinding precedence (`config.keys` > built-in `COMMANDS` > plugin `[[keybinding]]`).

use std::collections::BTreeMap;

use eframe::egui::{Key, Modifiers};
use tiny_core::plugin::manifest::{KeyWhen, KeybindingDecl};

use crate::shell::commands::{Keys, with_keys};

/// Resolved plugin shortcut ready to test in `App::shortcuts`.
#[derive(Debug, Clone)]
pub struct BoundPluginKey {
    pub plugin_index: usize,
    pub command: String,
    pub title: String,
    pub keys: Keys,
    pub when: KeyWhen,
}

/// Parses a human chord like `"Cmd/Ctrl+Shift+M"`, `"Alt+R"`, or `"F8"` into [`Keys`]. Two
/// key presses are separated by a space: `"cmd+k cmd+s"`.
pub fn parse_chord(chord: &str) -> Option<Keys> {
    let mut presses = chord.split_whitespace().map(parse_press);
    let (modifiers, key) = presses.next()??;
    let then = match presses.next() {
        Some(press) => Some(press?),
        None => None,
    };
    if presses.next().is_some() {
        return None;
    }
    let shell_first = then.is_none() && modifiers.command && !modifiers.alt && !modifiers.shift;
    Some(Keys {
        modifiers,
        key,
        shell_first,
        then,
    })
}

/// One key press: its modifiers and its key.
fn parse_press(press: &str) -> Option<(Modifiers, Key)> {
    let mut modifiers = Modifiers::NONE;
    let mut main_key: Option<Key> = None;
    for raw in press.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "cmd/ctrl" | "cmdorctrl" | "mod" | "command" | "cmd" => {
                modifiers.command = true;
            }
            "ctrl" | "control" => {
                modifiers.ctrl = true;
            }
            "alt" | "opt" | "option" => {
                modifiers.alt = true;
            }
            "shift" => {
                modifiers.shift = true;
            }
            other => {
                if main_key.is_some() {
                    return None;
                }
                main_key = parse_key_name(other);
            }
        }
    }
    Some((modifiers, main_key?))
}

fn parse_key_name(lower: &str) -> Option<Key> {
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        return match b {
            b'a' => Some(Key::A),
            b'b' => Some(Key::B),
            b'c' => Some(Key::C),
            b'd' => Some(Key::D),
            b'e' => Some(Key::E),
            b'f' => Some(Key::F),
            b'g' => Some(Key::G),
            b'h' => Some(Key::H),
            b'i' => Some(Key::I),
            b'j' => Some(Key::J),
            b'k' => Some(Key::K),
            b'l' => Some(Key::L),
            b'm' => Some(Key::M),
            b'n' => Some(Key::N),
            b'o' => Some(Key::O),
            b'p' => Some(Key::P),
            b'q' => Some(Key::Q),
            b'r' => Some(Key::R),
            b's' => Some(Key::S),
            b't' => Some(Key::T),
            b'u' => Some(Key::U),
            b'v' => Some(Key::V),
            b'w' => Some(Key::W),
            b'x' => Some(Key::X),
            b'y' => Some(Key::Y),
            b'z' => Some(Key::Z),
            b'0' => Some(Key::Num0),
            b'1' => Some(Key::Num1),
            b'2' => Some(Key::Num2),
            b'3' => Some(Key::Num3),
            b'4' => Some(Key::Num4),
            b'5' => Some(Key::Num5),
            b'6' => Some(Key::Num6),
            b'7' => Some(Key::Num7),
            b'8' => Some(Key::Num8),
            b'9' => Some(Key::Num9),
            b'`' => Some(Key::Backtick),
            b'-' => Some(Key::Minus),
            b'=' => Some(Key::Equals),
            b'\\' => Some(Key::Backslash),
            b',' => Some(Key::Comma),
            b'.' => Some(Key::Period),
            b'/' => Some(Key::Slash),
            b';' => Some(Key::Semicolon),
            _ => None,
        };
    }
    match lower {
        "f1" => Some(Key::F1),
        "f2" => Some(Key::F2),
        "f3" => Some(Key::F3),
        "f4" => Some(Key::F4),
        "f5" => Some(Key::F5),
        "f6" => Some(Key::F6),
        "f7" => Some(Key::F7),
        "f8" => Some(Key::F8),
        "f9" => Some(Key::F9),
        "f10" => Some(Key::F10),
        "f11" => Some(Key::F11),
        "f12" => Some(Key::F12),
        "space" => Some(Key::Space),
        "enter" | "return" => Some(Key::Enter),
        "tab" => Some(Key::Tab),
        "escape" | "esc" => Some(Key::Escape),
        "backtick" => Some(Key::Backtick),
        // Any other key by egui's name for it (`arrowup`, `minus`, `pageup`) or its symbol.
        _ => Key::ALL
            .iter()
            .copied()
            .find(|key| key.name().eq_ignore_ascii_case(lower) || key.symbol_or_name() == lower),
    }
}

/// Whether `candidate` collides with a built-in `COMMANDS` shortcut or `Cmd+1..9` / `Cmd+Y`.
pub fn shadows_builtin(candidate: Keys) -> bool {
    if candidate.modifiers == Modifiers::COMMAND
        && matches!(
            candidate.key,
            Key::Y
                | Key::Num1
                | Key::Num2
                | Key::Num3
                | Key::Num4
                | Key::Num5
                | Key::Num6
                | Key::Num7
                | Key::Num8
                | Key::Num9
        )
    {
        return true;
    }
    with_keys().iter().any(|(_, builtin)| {
        builtin.key == candidate.key && builtin.modifiers == candidate.modifiers
    })
}

/// Resolves a plugin's `[[keybinding]]` declarations, honoring `[keys]` overrides in `config.toml`
/// (`"<plugin_id>.<command>" = "<chord>"` or `"<chord>" = "none"`) and refusing to shadow built-in shortcuts.
pub fn resolve_plugin_bindings(
    plugin_index: usize,
    plugin_id: &str,
    plugin_name: &str,
    decls: &[KeybindingDecl],
    command_titles: &BTreeMap<&str, &str>,
    user_keys: &BTreeMap<String, String>,
) -> Vec<BoundPluginKey> {
    let mut out = Vec::new();
    for decl in decls {
        let override_key = format!("{plugin_id}.{}", decl.command);
        let raw_chord = match user_keys.get(&override_key) {
            Some(v) if v.trim().is_empty() || v.eq_ignore_ascii_case("none") => continue,
            Some(v) => v.as_str(),
            None => decl.key.as_str(),
        };
        let Some(keys) = parse_chord(raw_chord) else {
            continue;
        };
        if shadows_builtin(keys) {
            continue;
        }
        let cmd_title = command_titles
            .get(decl.command.as_str())
            .copied()
            .unwrap_or(decl.command.as_str());
        out.push(BoundPluginKey {
            plugin_index,
            command: decl.command.clone(),
            title: format!("{plugin_name}: {cmd_title}"),
            keys,
            when: decl.when,
        });
    }
    out
}
