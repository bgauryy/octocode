//! The draft's keys. Enter sends and Shift+Enter breaks the line; Cmd/Ctrl+Enter sends too.
//! A `/` or `@` list open above the draft takes Enter first, and Enter that ends an input
//! method's composition never sends.
use egui::{Context, Id, Key, KeyboardShortcut, Modifiers};

use super::{file_picker, skill_picker};

/// The key that breaks a line in the draft; plain Enter is the composer's.
pub(super) const NEW_LINE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);

/// Reads the focused draft's keys before its text field does. Returns whether the draft
/// asks to be sent.
pub(super) fn submit(
    ctx: &Context,
    input: Id,
    draft: &mut String,
    lists: Option<(&skill_picker::Slash<'_>, &[String])>,
) -> bool {
    if tiny_ui::input::composing(ctx, input) {
        return false;
    }
    let list_open = lists.is_some_and(|(slash, files)| {
        skill_picker::keys(ctx, input, draft, slash) || file_picker::keys(ctx, input, draft, files)
    });
    ctx.input_mut(|keys| {
        tiny_ui::input::take_key(keys, Modifiers::COMMAND, Key::Enter)
            || (!list_open && tiny_ui::input::take_key(keys, Modifiers::NONE, Key::Enter))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, ImeEvent};

    fn frame(ctx: &Context, events: Vec<Event>, mut run: impl FnMut(&Context)) {
        let raw = egui::RawInput {
            events,
            ..egui::RawInput::default()
        };
        ctx.run_ui(raw, |ui| run(ui.ctx())).textures_delta.clear();
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn sends(ctx: &Context, input: Id, draft: &mut String, events: Vec<Event>) -> bool {
        let mut sent = false;
        frame(ctx, events, |ctx| sent = submit(ctx, input, draft, None));
        sent
    }

    #[test]
    fn enter_and_cmd_enter_send_and_shift_enter_does_not() {
        let ctx = Context::default();
        let input = Id::unique("keys-draft");
        let mut draft = "hello".to_owned();
        assert!(sends(
            &ctx,
            input,
            &mut draft,
            vec![key(Key::Enter, Modifiers::NONE)]
        ));
        assert!(sends(
            &ctx,
            input,
            &mut draft,
            vec![key(Key::Enter, Modifiers::COMMAND)]
        ));
        assert!(!sends(
            &ctx,
            input,
            &mut draft,
            vec![key(Key::Enter, Modifiers::SHIFT)]
        ));
        assert!(NEW_LINE.modifiers.shift && NEW_LINE.logical_key == Key::Enter);
    }

    #[test]
    fn enter_during_or_ending_an_ime_composition_never_sends() {
        let ctx = Context::default();
        let input = Id::unique("ime-draft");
        let mut draft = "ni".to_owned();
        let preedit = |text: &str| {
            Event::Ime(ImeEvent::Preedit {
                text: text.into(),
                active_range_chars: None,
            })
        };
        let enter = || key(Key::Enter, Modifiers::NONE);
        assert!(!sends(
            &ctx,
            input,
            &mut draft,
            vec![preedit("你"), enter()]
        ));
        assert!(
            !sends(&ctx, input, &mut draft, vec![enter()]),
            "still composing"
        );
        assert!(!sends(
            &ctx,
            input,
            &mut draft,
            vec![Event::Ime(ImeEvent::Commit("你".into())), enter()]
        ));
        assert!(
            sends(&ctx, input, &mut draft, vec![enter()]),
            "composition ended"
        );
    }
}
