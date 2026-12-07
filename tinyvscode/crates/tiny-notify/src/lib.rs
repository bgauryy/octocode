//! Notifications of tinyeditor: the model and its rules, with no UI and no dependency.
//!
//! A [`Notification`] has a title, an optional body, a level, buttons and optional progress.
//! The app posts it to a [`Center`], draws what [`Center::visible`] returns as toasts and the
//! history from [`Center::history`], and hands clicks back. The rules:
//!
//! - A notification whose key is shown or waiting replaces the old one in place: same position,
//!   new content, its timer restarted. Progress updates never stack.
//! - At most [`Limits::visible`] show at once (the app takes it from `design.rs`); the rest wait in
//!   the order they came and move up when one above them goes.
//! - A shown notification expires [`Limits::expire_after`] after it first showed, unless it is
//!   sticky or an error: those stay until dismissed or replaced. One with progress is sticky.
//! - A notification with a `never_key` offers "Don't ask again" ([`NEVER_BUTTON`]). Clicking it
//!   records the key in the app's [`NeverStore`]; a later notification with that key is not shown.
//! - Any button click dismisses the notification and returns the button to the app, which maps it
//!   to an action, or to the plugin or agent that posted it.
//! - The history keeps every notification posted, the latest content per key, newest first, up to
//!   [`Limits::history`] entries, and counts the unread ones.
//!
//! The crate never reads the clock: [`Center::tick`] takes the time, so tests use a fake one.
//!
//! Modules:
//! - `notification`: [`Notification`] and its parts, and the builder;
//! - `notice`: the app's one-line notices ([`Notification::from_notice`]);
//! - `center`: [`Center`] (posting, queue, clicks, history), with its timers and progress.

mod center;
mod notice;
mod notification;

#[cfg(test)]
mod test_support;

pub use center::{Center, Clicked, Limits, NeverStore, Record};
pub use notice::NOTICE_KEY_PREFIX;
pub use notification::{Button, Level, NEVER_BUTTON, NEVER_LABEL, Notification, Progress, Source};
