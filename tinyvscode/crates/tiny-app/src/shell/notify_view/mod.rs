//! Notifications on screen: the toasts of a [`tiny_core::notify::Center`] at the bottom right above
//! the status bar, the bell in the status bar with the unread count, and the history it opens.
//!
//! The center keeps the rules (replace by key, expiry, the queue, "Don't ask again"); this module
//! only draws and collects what the user clicked. The app applies the clicks after the frame
//! ([`Notifications::apply`]) and routes each answer by its [`Source`].
//!
//! Nothing here is rebuilt per frame from data alone: the bell's label is rebuilt when the unread
//! count changes, and the toast buttons are split into shown and "More" by position, without a
//! list.

use std::time::Instant;

use eframe::egui::{
    self, Align2, Context, Id, Order, Popup, RectAlign, Response, RichText, ScrollArea, Vec2,
};
use tiny_core::config::Store;
use tiny_core::notify::{Center, Limits, NeverStore, Source};

use tiny_ui::design;
use tiny_ui::icons;
use tiny_ui::theme::Theme;

mod draw;

#[cfg(test)]
use draw::{fit_count, on_toast};
use draw::{history_row, toast};

/// On short windows a project setup card can cover the editor and terminal together.
fn offer_in_bell(ctx: &Context, notice: &tiny_core::notify::Notification) -> bool {
    const COMPACT_HEIGHT: f32 = 480.0;
    ctx.content_rect().height() <= COMPACT_HEIGHT
        && notice.key == crate::lsp::offer::PROJECT_OFFER_KEY
}

/// The most toasts on screen at once; the rest wait.
const TOASTS: usize = 3;
/// The most notifications the history keeps.
const HISTORY: usize = 200;
/// The most buttons drawn on a toast; the rest go under "More".
const MAX_PRIMARY: usize = 3;

/// "Don't ask again", remembered in the state store ([`Store::never`]). Without a store nothing
/// is remembered and everything is shown.
pub(crate) struct NeverChoices<'a>(pub(crate) Option<&'a Store>);

impl NeverStore for NeverChoices<'_> {
    fn get(&self, never_key: &str) -> bool {
        self.0.is_some_and(|store| store.never(never_key))
    }

    fn set(&mut self, never_key: &str) {
        if let Some(store) = self.0 {
            // A failed write only means the question comes back after a restart.
            let _ = store.set_never(never_key);
        }
    }
}

/// Non-blocking [`NeverStore`] adapter for `App::answer_notifications` so clicking "Don't ask
/// again" persists in `state.redb` on a background thread instead of stalling `App::ui`.
pub(crate) struct AsyncNeverChoices(pub(crate) Option<std::sync::Arc<Store>>);

impl NeverStore for AsyncNeverChoices {
    fn get(&self, never_key: &str) -> bool {
        self.0
            .as_deref()
            .is_some_and(|store| store.never(never_key))
    }

    fn set(&mut self, never_key: &str) {
        if let Some(store) = self.0.clone() {
            let key = never_key.to_owned();
            std::thread::spawn(move || {
                let _ = store.set_never(&key);
            });
        }
    }
}

/// What the user did to a toast this frame.
enum Event {
    Click { key: String, button: String },
    Dismiss { key: String },
}

/// A notification the user answered: the button's id, or `None` when it was closed.
pub(crate) struct Answer {
    pub(crate) key: String,
    pub(crate) button: Option<String>,
    pub(crate) source: Source,
}

/// The center and what its drawing keeps between frames.
pub(crate) struct Notifications {
    pub(crate) center: Center,
    /// Clicks of this frame, applied by [`Self::apply`].
    events: Vec<Event>,
    /// The unread count the bell's label was built for, and the label.
    bell: (usize, String),
    /// The history pop-up was open last frame.
    history_open: bool,
    /// Bounding box of visible toasts last frame, used to avoid hiding non-intersecting `WebTab`s.
    last_toast_rect: Option<egui::Rect>,
}

impl Notifications {
    pub(crate) fn new() -> Self {
        Self {
            center: Center::new(Limits {
                visible: TOASTS,
                expire_after: crate::app::NOTICE_FOR,
                history: HISTORY,
            }),
            events: Vec::new(),
            bell: (0, icons::BELL.to_owned()),
            history_open: false,
            last_toast_rect: None,
        }
    }

    /// Starts the timers of new toasts, removes expired ones, and asks for a frame when the next
    /// one expires, so an idle window draws nothing in between.
    pub(crate) fn tick(&mut self, ctx: &Context) {
        let now = Instant::now();
        // A toast under the pointer is being read: it waits.
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        if let (Some(rect), Some(pos)) = (self.last_toast_rect, pointer)
            && rect.contains(pos)
        {
            self.center.hold(now);
        }
        if let Some(next) = self.center.tick(now) {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    /// Whether the notification history popup or an active toast intersects `target` (`WebTab`).
    pub(crate) fn covers_rect(&self, target: Option<egui::Rect>) -> bool {
        if self.history_open {
            return true;
        }
        match (self.last_toast_rect, target) {
            (Some(toast), Some(rect)) => toast.intersects(rect),
            _ => false,
        }
    }

    #[cfg(any(test, feature = "scripted"))]
    /// The text of the newest notice on screen, as given to `App::notify` (for scripted runs).
    pub(crate) fn latest_notice(&self) -> Option<&str> {
        self.center
            .visible()
            .rev()
            .find_map(|n| n.key.strip_prefix(tiny_core::notify::NOTICE_KEY_PREFIX))
    }

    /// The bell's label: the bell, with the unread count when there is one.
    pub(crate) fn bell_label(&mut self) -> &str {
        let unread = self.center.unread();
        if self.bell.0 != unread {
            self.bell = match unread {
                0 => (0, icons::BELL.to_owned()),
                n => (n, format!("{} {n}", icons::BELL)),
            };
        }
        &self.bell.1
    }

    pub(crate) fn bell_tip(&self) -> &'static str {
        if self.center.unread() == 0 {
            "Notifications. Click to see the history."
        } else {
            "Unread notifications. Click to see the history."
        }
    }

    /// The history, in a pop-up above the bell; opening it marks everything read.
    pub(crate) fn history(&mut self, bell: &Response, theme: &Theme) {
        crate::shell::smoke::publish_button(&bell.ctx, "Notifications", bell.rect);
        let mut clear_all = false;
        let center = &self.center;
        let shown = Popup::menu(bell).align(RectAlign::TOP_END).show(|ui| {
            ui.set_min_width(design::DIALOG_WIDTH);
            let total = center.history().len();
            if let Some(offer) = center.visible().find(|n| offer_in_bell(ui.ctx(), n)) {
                ScrollArea::vertical()
                    .id_salt("project-setup-notification")
                    .max_height(ui.ctx().content_rect().height() * 0.45)
                    .show(ui, |ui| toast(ui, theme, offer, &mut self.events));
            }
            if total == 0 && center.visible().next().is_none() {
                ui.label(
                    RichText::new("No notifications")
                        .size(design::SMALL)
                        .color(theme.weak_text),
                );
                return;
            }
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("NOTIFICATIONS ({total})"))
                        .size(design::SMALL)
                        .color(theme.weak_text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn = ui.add(design::IconButton::new(
                        icons::DISCARD,
                        "Clear all notifications",
                    ));
                    crate::shell::smoke::publish_button(ui.ctx(), "Clear notifications", btn.rect);
                    if btn.clicked() {
                        clear_all = true;
                    }
                });
            });
            ui.separator();
            tiny_ui::list::virtual_list(
                ui,
                Id::unique("notification-history"),
                design::ROW,
                total,
                None,
                Some(design::OVERLAY_ROWS * design::ROW),
                |ui, rows| {
                    design::tight(ui, |ui| {
                        for record in center.history().skip(rows.start).take(rows.len()) {
                            history_row(ui, theme, &record.notification);
                        }
                    });
                },
            );
        });
        self.history_open = shown.is_some();
        if clear_all {
            self.center.clear_history();
        } else if self.history_open && self.center.unread() > 0 {
            self.center.mark_read();
        }
    }

    /// The toasts, oldest at the top, above the status bar at the right of the central editor
    /// area (inset by `right_inset` when the Right Panel is open so toasts never cover it).
    pub(crate) fn toasts(
        &mut self,
        ctx: &Context,
        theme: &Theme,
        right_inset: f32,
        overlay_open: bool,
    ) {
        if overlay_open
            || ctx.memory(|m| m.top_modal_layer().is_some())
            || self.history_open
            || self.center.visible().all(|n| offer_in_bell(ctx, n))
        {
            self.last_toast_rect = None;
            return;
        }
        let Self {
            center,
            events,
            last_toast_rect,
            ..
        } = self;
        let pad = f32::from(design::PAD);
        let x_offset = -(pad + right_inset.max(0.0));
        let shown = egui::Area::new(Id::unique("toasts"))
            .order(Order::Foreground)
            .anchor(
                Align2::RIGHT_BOTTOM,
                Vec2::new(x_offset, -(design::ROW + pad)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0 * design::UNIT;
                for notification in center.visible().filter(|n| !offer_in_bell(ctx, n)) {
                    toast(ui, theme, notification, events);
                }
            });
        *last_toast_rect = Some(shown.response.rect);
    }

    /// Applies this frame's clicks (plus any overflow-evicted prompts) to the center and returns
    /// the answers, for the app to route by source. "Don't ask again" is recorded in `store` and
    /// answered like any button.
    pub(crate) fn apply(&mut self, store: &mut dyn NeverStore) -> Vec<Answer> {
        let mut answers: Vec<Answer> = self
            .center
            .take_evicted()
            .into_iter()
            .map(|(key, source)| Answer {
                key,
                button: None,
                source,
            })
            .collect();
        if self.events.is_empty() {
            return answers;
        }
        for event in std::mem::take(&mut self.events) {
            match event {
                Event::Click { key, button } => {
                    if let Some(clicked) = self.center.click(&key, &button, store) {
                        answers.push(Answer {
                            key: clicked.key,
                            button: Some(clicked.button),
                            source: clicked.source,
                        });
                    }
                }
                Event::Dismiss { key } => {
                    let source = self
                        .center
                        .visible()
                        .find(|n| n.key == key)
                        .map(|n| n.source.clone());
                    if let Some(source) = source
                        && self.center.dismiss(&key)
                    {
                        answers.push(Answer {
                            key,
                            button: None,
                            source,
                        });
                    }
                }
            }
        }
        answers
    }
}

#[cfg(test)]
mod tests;
