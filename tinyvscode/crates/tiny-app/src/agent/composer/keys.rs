//! The draft's keys. Enter sends and Shift+Enter breaks the line; Cmd/Ctrl+Enter sends too.
//! A `/` or `@` list open above the draft takes Enter first, and Enter that ends an input
//! method's composition never sends.
use std::sync::Arc;

use egui::{Context, Id, Key, KeyboardShortcut, Modifiers};

use super::skill_picker;

/// The key that breaks a line in the draft; plain Enter is the composer's.
pub(in crate::agent) const NEW_LINE: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);
/// The key that sends the draft (or queues it while the agent works).
pub(in crate::agent) const SEND: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::NONE, Key::Enter);
/// Sends even while a `/` or `@` list is open.
const SEND_PAST_LISTS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter);
/// Hands the draft to the running turn.
const STEER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT, Key::Enter);
/// Stops the running turn.
const STOP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Escape);
/// Brings back the last queued or sent message into an empty draft.
const RECALL: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::ArrowUp);

/// What the draft's keys asked for this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    #[default]
    Nothing,
    Send,
    /// Escape with no list open, while a turn runs.
    Stop,
    /// Up in an empty draft: bring back the last queued or sent message.
    Recall,
    /// Alt/Option+Enter while a turn runs: hand the draft to the running turn.
    Steer,
}

/// Reads the draft's keys before its text field does, while it has the focus. `running`
/// says whether Escape stops a turn.
pub(super) fn submit(
    ctx: &Context,
    input: Id,
    draft: &mut String,
    lists: Option<(&skill_picker::Slash<'_>, &Arc<[String]>)>,
    (focused, running): (bool, bool),
) -> Asked {
    if !focused {
        // Esc stops the turn from anywhere in the chat: its transcript or one of its cards.
        let stop = running
            && crate::agent::panel_chat::chat_has_focus(ctx)
            && ctx
                .input_mut(|keys| tiny_ui::input::take_key(keys, STOP.modifiers, STOP.logical_key));
        return if stop { Asked::Stop } else { Asked::Nothing };
    }
    if tiny_ui::input::composing(ctx, input) {
        return Asked::default();
    }
    let list_open = lists.is_some_and(|lists| super::list_keys(ctx, input, draft, lists));
    let empty = draft.is_empty();
    ctx.input_mut(|keys| {
        let mut take = |chord: KeyboardShortcut| {
            tiny_ui::input::take_key(keys, chord.modifiers, chord.logical_key)
        };
        if take(SEND_PAST_LISTS) || (!list_open && take(SEND)) {
            Asked::Send
        } else if running && !empty && take(STEER) {
            Asked::Steer
        } else if running && !list_open && take(STOP) {
            Asked::Stop
        } else if empty && !list_open && take(RECALL) {
            Asked::Recall
        } else {
            Asked::Nothing
        }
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
        frame(ctx, events, |ctx| {
            sent = submit(ctx, input, draft, None, (true, false)) == Asked::Send;
        });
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
        let chord = key(SEND.logical_key, SEND.modifiers);
        assert!(
            sends(&ctx, input, &mut draft, vec![chord]),
            "SEND is the key that sends"
        );
    }

    #[test]
    fn escape_stops_only_a_running_turn_and_up_recalls_only_into_an_empty_draft() {
        let ctx = Context::default();
        let input = Id::unique("escape-draft");
        let ask_with = |draft: &mut String, k: Key, modifiers: Modifiers, running: bool| {
            let mut asked = Asked::default();
            frame(&ctx, vec![key(k, modifiers)], |ctx| {
                asked = submit(ctx, input, draft, None, (true, running));
            });
            asked
        };
        let ask = |draft: &mut String, k: Key, running: bool| {
            ask_with(draft, k, Modifiers::NONE, running)
        };
        let mut draft = String::new();
        assert_eq!(ask(&mut draft, Key::Escape, true), Asked::Stop);
        assert_eq!(ask(&mut draft, Key::Escape, false), Asked::Nothing);
        assert_eq!(ask(&mut draft, Key::ArrowUp, false), Asked::Recall);
        let mut typed = "typed".to_owned();
        assert_eq!(ask(&mut typed, Key::ArrowUp, false), Asked::Nothing);
        let alt_enter =
            |draft: &mut String, running| ask_with(draft, Key::Enter, Modifiers::ALT, running);
        assert_eq!(alt_enter(&mut typed, true), Asked::Steer);
        assert_eq!(
            alt_enter(&mut typed, false),
            Asked::Nothing,
            "no turn to steer"
        );
    }

    #[test]
    fn escape_in_the_transcript_stops_a_running_turn_too() {
        let ctx = Context::default();
        let input = Id::unique("transcript-draft");
        let mut draft = String::new();
        let ask = |draft: &mut String, running: bool| {
            let mut asked = Asked::default();
            frame(&ctx, vec![key(Key::Escape, Modifiers::NONE)], |ctx| {
                asked = submit(ctx, input, draft, None, (false, running));
            });
            asked
        };
        assert_eq!(
            ask(&mut draft, true),
            Asked::Nothing,
            "focus is outside the chat"
        );
        ctx.data_mut(|data| data.insert_temp(Id::NULL.with("chat-has-focus"), true));
        assert_eq!(ask(&mut draft, true), Asked::Stop);
        assert_eq!(ask(&mut draft, false), Asked::Nothing, "no turn to stop");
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
