//! The bytes a terminal sends for a key press or a mouse event, xterm style, with Kitty's
//! disambiguated keys when a program asks for them.

use eframe::egui::{Key, Modifiers};

use super::is_mac_cmd;

/// Added to a button's code when the report is about the pointer moving.
pub(super) const MOUSE_MOVED: u8 = 32;
pub(super) const MOUSE_WHEEL_UP: u8 = 64;
pub(super) const MOUSE_WHEEL_DOWN: u8 = 65;

/// The bytes that tell a program about a mouse event at a cell (0-based), in the SGR form
/// (`CSI < code ; column ; line M`, or `m` for a release) or the older one-byte-per-value
/// form, which has no room past column or line 222 and reports nothing there.
pub fn mouse_report(code: u8, column: u16, line: u16, pressed: bool, sgr: bool) -> Option<Vec<u8>> {
    if sgr {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{};{}{end}", column + 1, line + 1).into_bytes());
    }
    let code = if pressed { code } else { 3 };
    let value = |n: u16| u8::try_from(n + 33).ok();
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + code,
        value(column)?,
        value(line)?,
    ])
}

/// The bytes a terminal sends for a non-text key press, xterm style.
pub fn key_bytes(key: Key, modifiers: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    key_bytes_with_kitty(key, modifiers, app_cursor, false)
}

/// Like [`key_bytes`], additionally honoring Kitty keyboard `DISAMBIGUATE_ESC_CODES` (`CSI > 1 u`)
/// when requested by modern TUI apps (Claude Code, Neovim, Helix, Fish).
pub fn key_bytes_with_kitty(
    key: Key,
    modifiers: Modifiers,
    app_cursor: bool,
    kitty_disambiguate: bool,
) -> Option<Vec<u8>> {
    if is_mac_cmd(modifiers) {
        return None;
    }
    let Modifiers {
        alt, ctrl, shift, ..
    } = modifiers;
    let modifier = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);

    if kitty_disambiguate {
        match key {
            Key::Enter if modifier > 1 => {
                return Some(format!("\x1b[13;{modifier}u").into_bytes());
            }
            Key::Tab if ctrl || alt => {
                return Some(format!("\x1b[9;{modifier}u").into_bytes());
            }
            Key::Escape => {
                return Some(if modifier > 1 {
                    format!("\x1b[27;{modifier}u").into_bytes()
                } else {
                    b"\x1b[27u".to_vec()
                });
            }
            Key::Backspace if modifier > 1 => {
                return Some(format!("\x1b[127;{modifier}u").into_bytes());
            }
            Key::I if ctrl => {
                return Some(format!("\x1b[105;{modifier}u").into_bytes());
            }
            Key::M if ctrl => {
                return Some(format!("\x1b[109;{modifier}u").into_bytes());
            }
            _ => {}
        }
    }

    let cursor = |letter: char| {
        Some(if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        })
    };
    let tilde = |code: u8| {
        Some(if modifier > 1 {
            format!("\x1b[{code};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{code}~").into_bytes()
        })
    };
    let escaped = |byte: u8| Some(if alt { vec![0x1b, byte] } else { vec![byte] });

    match key {
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => cursor('P').map(|b| if modifier > 1 { b } else { b"\x1bOP".to_vec() }),
        Key::F2 => cursor('Q').map(|b| if modifier > 1 { b } else { b"\x1bOQ".to_vec() }),
        Key::F3 => cursor('R').map(|b| if modifier > 1 { b } else { b"\x1bOR".to_vec() }),
        Key::F4 => cursor('S').map(|b| if modifier > 1 { b } else { b"\x1bOS".to_vec() }),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Enter if shift || alt => Some(b"\x1b\r".to_vec()),
        Key::Enter => Some(b"\r".to_vec()),
        Key::Tab if shift => Some(b"\x1b[Z".to_vec()),
        Key::Tab => Some(b"\t".to_vec()),
        Key::Escape => Some(b"\x1b".to_vec()),
        Key::Backspace if ctrl => escaped(0x17),
        Key::Backspace => escaped(0x7f),
        Key::Space if ctrl => escaped(0x00),
        _ if ctrl => {
            let name = key.name();
            let byte = match name.as_bytes() {
                [letter @ b'A'..=b'Z'] => letter & 0x1f,
                _ => match key {
                    Key::OpenBracket => 0x1b,
                    Key::Backslash => 0x1c,
                    Key::CloseBracket => 0x1d,
                    Key::Minus => 0x1f,
                    _ => return None,
                },
            };
            escaped(byte)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(key: Key, modifiers: Modifiers) -> Option<Vec<u8>> {
        key_bytes(key, modifiers, false)
    }

    #[test]
    fn control_letters_map_to_c0_codes() {
        assert_eq!(bytes(Key::C, Modifiers::CTRL), Some(vec![0x03]));
        assert_eq!(bytes(Key::D, Modifiers::CTRL), Some(vec![0x04]));
        assert_eq!(bytes(Key::Z, Modifiers::CTRL), Some(vec![0x1a]));
        assert_eq!(
            bytes(Key::C, Modifiers::CTRL | Modifiers::ALT),
            Some(vec![0x1b, 0x03])
        );
        assert_eq!(
            bytes(Key::A, Modifiers::NONE),
            None,
            "plain letters arrive as text"
        );
    }

    #[test]
    fn cursor_keys_follow_application_mode_and_modifiers() {
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_bytes(Key::ArrowLeft, Modifiers::CTRL, true),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            bytes(Key::ArrowRight, Modifiers::SHIFT | Modifiers::ALT),
            Some(b"\x1b[1;4C".to_vec())
        );
        assert_eq!(
            bytes(Key::Delete, Modifiers::NONE),
            Some(b"\x1b[3~".to_vec())
        );
        assert_eq!(
            bytes(Key::PageUp, Modifiers::SHIFT),
            Some(b"\x1b[5;2~".to_vec())
        );
        assert_eq!(bytes(Key::F1, Modifiers::NONE), Some(b"\x1bOP".to_vec()));
        assert_eq!(bytes(Key::F5, Modifiers::NONE), Some(b"\x1b[15~".to_vec()));
    }

    #[test]
    fn editing_keys_and_kitty_disambiguation() {
        assert_eq!(bytes(Key::Enter, Modifiers::NONE), Some(b"\r".to_vec()));
        assert_eq!(
            bytes(Key::Enter, Modifiers::SHIFT),
            Some(b"\x1b\r".to_vec())
        );
        assert_eq!(
            key_bytes_with_kitty(Key::Enter, Modifiers::SHIFT, false, true),
            Some(b"\x1b[13;2u".to_vec())
        );
        assert_eq!(
            key_bytes_with_kitty(Key::I, Modifiers::CTRL, false, true),
            Some(b"\x1b[105;5u".to_vec())
        );
        assert_eq!(
            key_bytes_with_kitty(Key::Escape, Modifiers::NONE, false, true),
            Some(b"\x1b[27u".to_vec())
        );
        assert_eq!(bytes(Key::Tab, Modifiers::SHIFT), Some(b"\x1b[Z".to_vec()));
        assert_eq!(bytes(Key::Backspace, Modifiers::NONE), Some(vec![0x7f]));
        assert_eq!(
            bytes(Key::Backspace, Modifiers::ALT),
            Some(vec![0x1b, 0x7f])
        );
        assert_eq!(bytes(Key::Escape, Modifiers::NONE), Some(vec![0x1b]));
    }

    #[test]
    fn mouse_reports_in_both_forms() {
        assert_eq!(
            mouse_report(0, 0, 0, true, true),
            Some(b"\x1b[<0;1;1M".to_vec())
        );
        assert_eq!(
            mouse_report(0, 0, 0, false, true),
            Some(b"\x1b[<0;1;1m".to_vec())
        );
        assert_eq!(
            mouse_report(MOUSE_WHEEL_UP, 9, 4, true, true),
            Some(b"\x1b[<64;10;5M".to_vec())
        );
        assert_eq!(
            mouse_report(MOUSE_MOVED, 300, 2, true, true),
            Some(b"\x1b[<32;301;3M".to_vec())
        );
        assert_eq!(
            mouse_report(2, 0, 0, true, false),
            Some(vec![0x1b, b'[', b'M', 34, 33, 33])
        );
        assert_eq!(
            mouse_report(2, 0, 0, false, false),
            Some(vec![0x1b, b'[', b'M', 35, 33, 33])
        );
        assert_eq!(mouse_report(0, 300, 0, true, false), None);
    }

    #[test]
    fn mac_command_shortcuts_are_left_to_the_app() {
        let cmd = Modifiers {
            mac_cmd: true,
            command: true,
            ..Modifiers::NONE
        };
        assert_eq!(bytes(Key::C, cmd), None);
        assert_eq!(bytes(Key::ArrowUp, cmd), None);
        assert!(is_mac_cmd(Modifiers::MAC_CMD));
        assert!(!is_mac_cmd(Modifiers::CTRL));
        assert!(!is_mac_cmd(Modifiers::CTRL.plus(Modifiers::COMMAND)));
        if cfg!(target_os = "macos") {
            assert!(is_mac_cmd(Modifiers::COMMAND));
            assert_eq!(bytes(Key::F, Modifiers::COMMAND), None);
        }
    }
}
