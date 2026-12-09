//! The status bar's blame: who last changed the caret's line and how long ago. Asked on a
//! worker once the caret has rested on a line for [`REST`], for clean files in trusted folders.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tiny_core::git::LineBlame;

use super::App;
use super::msg::Msg;

/// How long the caret rests on a line before its blame is asked.
const REST: Duration = Duration::from_millis(300);

/// The file, line (1-based) and text revision a blame is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameKey {
    path: PathBuf,
    line: u32,
    revision: u64,
}

/// What the status bar shows and what is waiting.
#[derive(Debug, Default)]
pub(crate) struct BlameState {
    wanted: Option<BlameKey>,
    since: Option<Instant>,
    asked: Option<BlameKey>,
    shown: Option<(String, String)>,
}

impl App {
    /// The blame of `line` in `path` as text and tooltip, once known; asks for it when the
    /// caret has rested. Nothing for an edited file, an untrusted folder, or no repository.
    pub(crate) fn blame_status(
        &mut self,
        path: PathBuf,
        line: u32,
        revision: u64,
        dirty: bool,
    ) -> Option<(String, String)> {
        if dirty || self.restricted || self.repo.is_none() {
            return None;
        }
        let key = BlameKey {
            path,
            line,
            revision,
        };
        let state = &mut self.ui_state.blame;
        if state.wanted.as_ref() != Some(&key) {
            state.wanted = Some(key);
            state.since = Some(Instant::now());
            state.shown = None;
            self.ctx.request_repaint_after(REST);
            return None;
        }
        let rested = state.since.is_some_and(|since| since.elapsed() >= REST);
        if rested && state.asked.as_ref() != Some(&key) {
            state.asked = Some(key.clone());
            self.with_repo(move |repo| {
                let blame = repo.blame_line(&key.path, key.line).ok().flatten();
                Msg::Blame { key, blame }
            });
        } else if !rested {
            self.ctx.request_repaint_after(REST);
        }
        self.ui_state.blame.shown.clone()
    }

    pub(super) fn on_blame(&mut self, key: &BlameKey, blame: Option<LineBlame>) {
        let state = &mut self.ui_state.blame;
        if state.wanted.as_ref() == Some(key) {
            state.shown = blame.map(|b| describe(&b));
        }
    }
}

/// `"Ada, 3 days ago"` and the commit for the tooltip.
fn describe(blame: &LineBlame) -> (String, String) {
    if blame.uncommitted {
        return (
            "You, not committed yet".to_owned(),
            "This line has changes that are not committed".to_owned(),
        );
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let short = blame.hash.get(..8).unwrap_or(&blame.hash);
    (
        format!("{}, {}", blame.author, ago(now - blame.author_time)),
        format!("{short} {}", blame.summary),
    )
}

/// A rough age: `"just now"`, `"5 minutes ago"`, `"3 days ago"`, `"2 years ago"`.
fn ago(seconds: i64) -> String {
    const STEPS: [(i64, &str); 6] = [
        (60, "minute"),
        (3_600, "hour"),
        (86_400, "day"),
        (2_592_000, "month"),
        (31_536_000, "year"),
        (i64::MAX, ""),
    ];
    if seconds < 60 {
        return "just now".to_owned();
    }
    let mut unit = (60, "minute");
    for pair in STEPS.windows(2) {
        if seconds < pair[1].0 {
            unit = pair[0];
            break;
        }
    }
    let n = seconds / unit.0;
    format!("{n} {}{} ago", unit.1, if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_read_in_the_largest_whole_unit() {
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(120), "2 minutes ago");
        assert_eq!(ago(3_600), "1 hour ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
        assert_eq!(ago(2 * 31_536_000), "2 years ago");
    }
}
