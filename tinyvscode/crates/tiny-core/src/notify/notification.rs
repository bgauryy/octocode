//! One notification: its level, source, buttons and progress, and the builder the app uses.

/// The id of the built-in "Don't ask again" button, offered when a notification has a
/// `never_key`.
pub const NEVER_BUTTON: &str = "tiny-notify.never";
/// The label of the built-in "Don't ask again" button.
pub(crate) const NEVER_LABEL: &str = "Don't ask again";

/// How serious a notification is. Errors never expire by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}

/// Who posted a notification, so a click goes back to the right place.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// The app itself.
    App,
    /// A language server, or the app on its behalf.
    Lsp,
    /// A plugin, by name.
    Plugin(String),
    /// An agent, by client name.
    Agent(String),
}

/// Work in progress shown under the title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Running, with no measure of how far.
    Indeterminate { line: String },
    /// `done` of `total` units finished.
    Fraction { done: u64, total: u64, line: String },
}

impl Progress {
    /// The line of text shown with the bar.
    pub fn line(&self) -> &str {
        match self {
            Progress::Indeterminate { line } | Progress::Fraction { line, .. } => line,
        }
    }

    /// How far it is, from 0 to 1; `None` while indeterminate. A zero total counts as done.
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "a ratio in 0..1 drawn as a bar: f32 precision is all it needs"
    )]
    pub fn fraction(&self) -> Option<f32> {
        match *self {
            Progress::Indeterminate { .. } => None,
            Progress::Fraction { done, total, .. } if total == 0 || done >= total => Some(1.0),
            Progress::Fraction { done, total, .. } => Some((done as f64 / total as f64) as f32),
        }
    }
}

/// A button on a notification. Its id comes back in [`Clicked`](super::Clicked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: String,
    pub label: String,
    /// Drawn as a button; the others go under "More".
    pub primary: bool,
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// A later notification with the same key replaces this one, e.g. `lsp.install.basedpyright`.
    pub key: String,
    pub title: String,
    /// Plain text; links are shown as text.
    pub body: Option<String>,
    pub level: Level,
    pub buttons: Vec<Button>,
    pub progress: Option<Progress>,
    /// Stays until dismissed or replaced. Set by the center while progress runs.
    pub sticky: bool,
    pub source: Source,
    /// Offers "Don't ask again"; once clicked, notifications with this key are not shown.
    pub never_key: Option<String>,
}

impl Notification {
    /// A notification with a title only: no body, buttons or progress, not sticky.
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        level: Level,
        source: Source,
    ) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            body: None,
            level,
            buttons: Vec::new(),
            progress: None,
            sticky: false,
            source,
            never_key: None,
        }
    }

    #[must_use]
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    #[must_use]
    pub fn button(
        mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        primary: bool,
    ) -> Self {
        self.buttons.push(Button {
            id: id.into(),
            label: label.into(),
            primary,
        });
        self
    }

    #[must_use]
    pub fn progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }

    #[must_use]
    pub fn sticky(mut self) -> Self {
        self.sticky = true;
        self
    }

    #[must_use]
    pub fn never(mut self, never_key: impl Into<String>) -> Self {
        self.never_key = Some(never_key.into());
        self
    }

    /// Whether it expires by itself once shown.
    pub fn is_timed(&self) -> bool {
        !self.sticky && self.progress.is_none() && self.level != Level::Error
    }

    /// The rules every posted notification follows: progress makes it sticky, and a never key
    /// adds the "Don't ask again" button once.
    pub(crate) fn normalize(&mut self) {
        if self.progress.is_some() {
            self.sticky = true;
        }
        if self.never_key.is_some() && !self.buttons.iter().any(|b| b.id == NEVER_BUTTON) {
            self.buttons.push(Button {
                id: NEVER_BUTTON.to_owned(),
                label: NEVER_LABEL.to_owned(),
                primary: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_fraction_is_bounded() {
        let fraction = |done, total| {
            Progress::Fraction {
                done,
                total,
                line: String::new(),
            }
            .fraction()
        };
        assert_eq!(fraction(0, 0), Some(1.0));
        assert_eq!(fraction(5, 4), Some(1.0));
        assert_eq!(fraction(0, 4), Some(0.0));
        assert!(fraction(1, 4).is_some_and(|f| f > 0.0 && f < 1.0));
        assert_eq!(
            Progress::Indeterminate {
                line: String::new()
            }
            .fraction(),
            None
        );
    }
}
