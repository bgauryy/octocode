//! Shared event ownership for app shortcuts and custom text surfaces.
//! Callers establish focus/modal priority; a handled event is removed exactly once.
use egui::{Context, Event, Id, ImeEvent, InputState, Key, Modifiers};

/// Consume presses matching the complete chord, preserving other modifiers and key releases.
/// Command still means Cmd on macOS and Ctrl elsewhere through egui's exact matcher.
pub fn take_key(input: &mut InputState, modifiers: Modifiers, key: Key) -> bool {
    let mut taken = false;
    input.events.retain(|event| {
        let matches = matches!(event, Event::Key { key: pressed_key, pressed: true, modifiers: held, .. }
            if *pressed_key == key && held.matches_exact(modifiers));
        taken |= matches;
        !matches
    });
    taken
}

/// The focused custom text surface takes keyboard/clipboard/IME events, leaving pointer,
/// wheel, touch and window events for their owners. Native text widgets consume egui input.
pub fn take_text_events(input: &mut InputState) -> Vec<Event> {
    input
        .events
        .extract_if(.., |event| {
            matches!(
                event,
                Event::Key { .. }
                    | Event::Text(_)
                    | Event::Paste(_)
                    | Event::Copy
                    | Event::Cut
                    | Event::Ime(_)
            )
        })
        .collect()
}

/// IME commits keep Enter in the text widget, never activating an app action in that frame.
pub fn composing(ctx: &Context, widget: Id) -> bool {
    let key = widget.with("input-composing");
    let previous = ctx.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    let (mut open, mut touched) = (previous, false);
    ctx.input(|input| {
        for event in &input.events {
            if let Event::Ime(ime) = event {
                touched = true;
                open = matches!(ime, ImeEvent::Preedit { text, .. } if !text.is_empty());
            }
        }
    });
    ctx.data_mut(|data| data.insert_temp(key, open));
    previous || open || touched
}

#[cfg(test)]
mod tests;
