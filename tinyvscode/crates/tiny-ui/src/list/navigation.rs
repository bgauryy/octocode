//! Ordered keyboard movement for lists; focus ownership belongs to the caller.
use egui::{Event, InputState, Key, Modifiers};

/// Query fields retain Home/End for caret movement; focused lists own them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyScope {
    Arrows,
    List,
}

/// Consume unmodified list movement in event order, including multiple repeats in a frame.
/// Stop at either end; an empty list leaves keys to its parent.
pub fn navigate(input: &mut InputState, len: usize, cursor: &mut usize, scope: KeyScope) -> bool {
    if len == 0 {
        return false;
    }
    *cursor = (*cursor).min(len - 1);
    let mut handled = false;
    input.events.retain(|event| {
        let Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        if !modifiers.matches_exact(Modifiers::NONE) {
            return true;
        }
        match key {
            Key::ArrowDown => *cursor = cursor.saturating_add(1).min(len - 1),
            Key::ArrowUp => *cursor = cursor.saturating_sub(1),
            Key::Home if scope == KeyScope::List => *cursor = 0,
            Key::End if scope == KeyScope::List => *cursor = len - 1,
            _ => return true,
        }
        handled = true;
        false
    });
    handled
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    #[test]
    fn query_navigation_leaves_caret_keys_modified_arrows_and_releases_alone() {
        let ctx = crate::typeface::test_context();
        let key = |key, modifiers, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let events = vec![
            key(Key::Home, Modifiers::NONE, true),
            key(Key::End, Modifiers::NONE, true),
            key(Key::ArrowDown, Modifiers::SHIFT, true),
            key(Key::ArrowUp, Modifiers::NONE, false),
            key(Key::ArrowDown, Modifiers::NONE, true),
        ];
        let mut cursor = 0;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                ui.input_mut(|input| {
                    assert!(navigate(input, 5, &mut cursor, KeyScope::Arrows));
                    assert_eq!(input.events.len(), 4);
                    assert!(!navigate(input, 0, &mut cursor, KeyScope::List));
                    assert_eq!(input.events.len(), 4);
                });
            },
        );
        output.textures_delta.clear();
        assert_eq!(cursor, 1);
    }
}
