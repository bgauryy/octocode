//! Input a scripted run gives the window as a person would: keys, typed text, clicks and
//! the close button.

use eframe::egui::{
    Context, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportEvent,
    ViewportId,
};

use super::Smoke;

/// One frame's worth of input a scripted run gives the window.
pub(super) enum Input {
    Events(Vec<Event>),
    /// What the window's close button sends.
    CloseRequest,
}

/// Returns whether scripted smoke button coordinates should be recorded on this session.
pub fn is_active() -> bool {
    #[cfg(test)]
    {
        TEST_INACTIVE.with(|cell| !cell.get())
    }
    #[cfg(not(test))]
    {
        static ACTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ACTIVE.get_or_init(|| crate::env("SMOKE").is_some())
    }
}

#[cfg(test)]
thread_local! {
    static TEST_INACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub fn set_active_for_test(active: bool) {
    TEST_INACTIVE.with(|cell| cell.set(!active));
}

/// Where the button of a question with this label was drawn, for `click:<label>`.
pub fn publish_button(ctx: &Context, label: &str, rect: Rect) {
    if !is_active() {
        return;
    }
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(button_id(label), (rect, frame)));
}

/// The button of a question with this label, when one was drawn on the last frames: a
/// button of a closed question is gone.
pub fn button_rect(ctx: &Context, label: &str) -> Option<Rect> {
    let now = ctx.cumulative_frame_nr();
    let (rect, frame) = ctx.data(|data| data.get_temp::<(Rect, u64)>(button_id(label)))?;
    (now.saturating_sub(frame) <= 2).then_some(rect)
}

fn button_id(label: &str) -> Id {
    Id::unique(("smoke-button", label))
}

/// `Escape`, `cmd+W`, `shift+F7`: modifiers joined by `+`, then a key as egui names it.
fn parse_keys(text: &str) -> Result<(Key, Modifiers), String> {
    let mut parts: Vec<&str> = text.split('+').collect();
    let name = parts.pop().unwrap_or_default();
    let key = Key::from_name(name).ok_or_else(|| format!("no key named {name}"))?;
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        modifiers |= match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" => Modifiers::COMMAND,
            "ctrl" => Modifiers::CTRL,
            "shift" => Modifiers::SHIFT,
            "alt" => Modifiers::ALT,
            other => return Err(format!("no modifier named {other}")),
        };
    }
    Ok((key, modifiers))
}

impl Smoke {
    /// Queues the input of an action: `close-window`, `click:<label>` or `key:<keys>`.
    /// Returns what went wrong, or `None` when the action is not one of these.
    pub fn queue_input(&mut self, ctx: &Context, action: &str) -> Option<Result<(), String>> {
        let (name, argument) = action.split_once(':').unwrap_or((action, ""));
        Some(match name {
            "close-window" => {
                self.input.push_back(Input::CloseRequest);
                Ok(())
            }
            "click" => match button_rect(ctx, argument) {
                Some(rect) => {
                    self.click(rect.center());
                    Ok(())
                }
                None => Err(format!("no button {argument} on show to click")),
            },
            "click-at" => argument
                .split_once(',')
                .and_then(|(x, y)| Some(Pos2::new(x.trim().parse().ok()?, y.trim().parse().ok()?)))
                .map(|pos| self.click(pos))
                .ok_or_else(|| format!("click-at takes x,y in points, not {argument}")),
            "key" => parse_keys(argument).map(|(key, modifiers)| {
                let event = |pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                };
                self.input.extend([
                    Input::Events(vec![event(true)]),
                    Input::Events(vec![event(false)]),
                ]);
            }),
            // Typed into the widget with the keyboard, one character per frame.
            "text" => {
                self.input.extend(
                    argument
                        .chars()
                        .map(|c| Input::Events(vec![Event::Text(c.to_string())])),
                );
                Ok(())
            }
            _ => return None,
        })
    }

    /// Moves the pointer to `pos`, presses and releases the primary button, a frame each.
    fn click(&mut self, pos: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.input.extend([
            Input::Events(vec![Event::PointerMoved(pos)]),
            Input::Events(vec![button(true)]),
            Input::Events(vec![button(false)]),
        ]);
    }

    /// Gives this frame's queued input to the window, before egui reads it.
    pub fn inject(&mut self, raw_input: &mut RawInput) {
        match self.input.pop_front() {
            Some(Input::Events(events)) => raw_input.events.extend(events),
            Some(Input::CloseRequest) => raw_input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .events
                .push(ViewportEvent::Close),
            None => {}
        }
    }
}
