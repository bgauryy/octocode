//! Input a scripted run gives the window as a person would: keys, typed text, clicks and
//! the close button.

use eframe::egui::{
    Context, Event, Id, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    RawInput, Rect, TouchPhase, Vec2, ViewportEvent, ViewportId,
};

/// The lines one notch of a mouse wheel scrolls, and the frames a scripted run leaves
/// between two notches, as a hand turning a wheel does.
const NOTCH_LINES: f32 = 3.0;
const NOTCH_GAP_FRAMES: usize = 2;

use super::Smoke;

/// One frame's worth of input a scripted run gives the window.
pub(super) enum Input {
    Events(Vec<Event>),
    Text(char, Option<Id>),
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
        *ACTIVE.get_or_init(|| tiny_core::app_env("SMOKE").is_some())
    }
}

/// Whether this run shows the design gallery in place of the editor
/// (`TINYEDITOR_SMOKE_GALLERY`).
pub fn gallery_requested() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| tiny_core::app_env("SMOKE_GALLERY").is_some())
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

/// `x,y,notches`: a point of the window in points, and a count of wheel notches.
fn parse_scroll(text: &str) -> Option<(Pos2, i32)> {
    let mut parts = text.split(',').map(str::trim);
    let pos = Pos2::new(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    Some((pos, parts.next()?.parse().ok()?))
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
    /// Queues the input of an action: `close-window`, `click:<label>`, `right-click:<label>`,
    /// `key:<keys>`, …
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
            "right-click" => match button_rect(ctx, argument) {
                Some(rect) => {
                    self.press(rect.center(), PointerButton::Secondary);
                    Ok(())
                }
                None => Err(format!("no button {argument} on show to right-click")),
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
            // `scroll:<x>,<y>,<notches>`: the wheel turned over that point, down for a
            // positive count and up for a negative one.
            "scroll" => parse_scroll(argument)
                .map(|(pos, notches)| self.scroll(pos, notches))
                .ok_or_else(|| format!("scroll takes x,y,notches, not {argument}")),
            // Typed into the widget with the keyboard, one character per frame.
            "text" => {
                let target = ctx.memory(egui::Memory::focused);
                self.input
                    .extend(argument.chars().map(|c| Input::Text(c, target)));
                Ok(())
            }
            _ => return None,
        })
    }

    /// Moves the pointer to `pos`, presses and releases the primary button, a frame each.
    fn click(&mut self, pos: Pos2) {
        self.press(pos, PointerButton::Primary);
    }

    /// Moves the pointer to `pos`, presses and releases `button`, a frame each.
    fn press(&mut self, pos: Pos2, button: PointerButton) {
        let event = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.input.extend([
            Input::Events(vec![Event::PointerMoved(pos)]),
            Input::Events(vec![event(true)]),
            Input::Events(vec![event(false)]),
        ]);
    }

    /// Moves the pointer to `pos` and turns the wheel `notches` times, a few frames apart.
    fn scroll(&mut self, pos: Pos2, notches: i32) {
        // A positive wheel delta moves the content down, which shows what is above.
        let lines = if notches > 0 {
            -NOTCH_LINES
        } else {
            NOTCH_LINES
        };
        let notch = Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: Vec2::new(0.0, lines),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        };
        self.input
            .push_back(Input::Events(vec![Event::PointerMoved(pos)]));
        for _ in 0..notches.unsigned_abs() {
            self.input.push_back(Input::Events(vec![notch.clone()]));
            self.input
                .extend((0..NOTCH_GAP_FRAMES).map(|_| Input::Events(Vec::new())));
        }
    }

    /// Whether input queued by an action is still to be given to the window.
    pub fn input_pending(&self) -> bool {
        !self.input.is_empty()
    }

    /// Gives this frame's queued input to the window, before egui reads it.
    pub fn inject(&mut self, ctx: &Context, raw_input: &mut RawInput) {
        // A pointer-isolated audit deliberately never activates the native window.
        // Retain synthetic focus between steps; ordinary background windows still wait.
        if self.isolated_input
            && raw_input.viewport_id == ViewportId::ROOT
            && raw_input.viewport().visible() != Some(false)
        {
            // Native hover can still arrive at a click-through window. Keep it from
            // opening a tooltip or changing a motion measurement during a scripted run.
            raw_input.events.retain(|event| {
                !matches!(
                    event,
                    Event::PointerMoved(_)
                        | Event::MouseMoved(_)
                        | Event::PointerButton { .. }
                        | Event::PointerGone
                        | Event::MouseWheel { .. }
                        | Event::Touch { .. }
                        | Event::Zoom(_)
                        | Event::Rotate(_)
                )
            });
            raw_input.focused = true;
            raw_input
                .viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .focused = Some(true);
        }
        let Some(next) = self.input.front() else {
            return;
        };
        let frame = ctx.cumulative_frame_nr_for(ViewportId::ROOT);
        // eframe also calls raw_input_hook for child viewports and logic-only ticks.
        // Neither has rendered the root widget that must receive the next batch.
        if raw_input.viewport_id != ViewportId::ROOT || self.last_input_frame == Some(frame) {
            return;
        }
        if !matches!(next, Input::CloseRequest)
            && ((!raw_input.focused && !self.isolated_input)
                || raw_input.viewport().visible() == Some(false))
        {
            return;
        }
        if let Input::Text(_, target) = next {
            let focused = ctx.memory(egui::Memory::focused);
            if focused.is_none() || target.is_some_and(|id| Some(id) != focused) {
                return;
            }
        }
        self.last_input_frame = Some(frame);
        self.acted_at = Some(std::time::Instant::now());
        match self.input.pop_front() {
            Some(Input::Text(c, _)) => raw_input.events.push(Event::Text(c.to_string())),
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

#[cfg(test)]
mod tests;
