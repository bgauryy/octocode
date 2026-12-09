//! The thread that watches the working tree.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use eframe::egui::Context;
use tiny_core::git::{FileDiff, Repo, Status};

use crate::app::{Msg, Selected};

/// The longest pause between two reads, for repositories where one read takes long.
const REFRESH_MAX: Duration = Duration::from_secs(15);
/// The pause is this many times the duration of the last read, so that watching a large
/// repository costs at most this fraction of one core. The settings give the shortest pause.
const REFRESH_COST: u32 = 20;

/// A message to the watching thread.
pub enum Poke {
    /// Read now and report, changed or not: the UI just changed something.
    Now,
    /// The diff to keep up to date from now on.
    Watch(Option<Selected>),
}

/// The change of `status` that `selected` points at: the same path in the same group.
pub fn current(status: &Status, selected: &Selected) -> Option<Selected> {
    let change = status.find(&selected.change.path, selected.kind)?;
    Some(Selected {
        change: change.clone(),
        kind: selected.kind,
    })
}

/// Watches the working tree on its own thread: reads the status, and the open diff, and
/// reports them only when they differ from the last report. An idle window with an
/// unchanged repository therefore draws nothing. Ends when the window closes.
pub fn watch_repo(
    repo: &Repo,
    pokes: &Receiver<Poke>,
    focused: &AtomicBool,
    refresh_min_secs: &AtomicU64,
    tx: &Sender<Msg>,
    ctx: &Context,
) {
    let mut watched: Option<Selected> = None;
    let mut reported: Option<(Status, Option<FileDiff>)> = None;
    let mut next = Instant::now();
    loop {
        let mut asked = false;
        let sleep_until_poke = !focused.load(Ordering::Relaxed) && reported.is_some();
        let waited = if sleep_until_poke {
            // Another program has the user's attention: sleep until regaining focus (or an
            // edit) sends a poke, instead of waking on a timer in the background.
            pokes.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            pokes.recv_timeout(next.saturating_duration_since(Instant::now()))
        };
        match waited {
            Ok(poke) => {
                for poke in std::iter::once(poke).chain(pokes.try_iter()) {
                    match poke {
                        Poke::Now => asked = true,
                        Poke::Watch(selected) => watched = selected,
                    }
                }
                if !asked {
                    // The UI loads a newly selected diff itself; the next read keeps it fresh.
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if !focused.load(Ordering::Relaxed) && reported.is_some() {
                    continue;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }

        let started = Instant::now();
        let status = repo.status();
        let diff = match (&status, &watched) {
            (Ok(status), Some(selected)) => current(status, selected).map(|selected| {
                let diff = repo.diff(&selected.change, selected.kind);
                (selected, diff)
            }),
            _ => None,
        };
        let shortest = Duration::from_secs(refresh_min_secs.load(Ordering::Relaxed));
        let pause = (started.elapsed() * REFRESH_COST).clamp(shortest, REFRESH_MAX.max(shortest));
        next = Instant::now() + pause;

        // Compare by reference before cloning `Status` / `FileDiff` on unchanged focused polls.
        // An error is always reported: it has no "same as last time".
        let unchanged = !asked
            && match (&status, &diff, &reported) {
                (Ok(s), None, Some((prev_s, None))) => s == prev_s,
                (Ok(s), Some((_, Ok(d))), Some((prev_s, Some(prev_d)))) => {
                    s == prev_s && d == prev_d
                }
                _ => false,
            };
        if unchanged {
            continue;
        }
        reported = match (&status, &diff) {
            (Ok(status), None) => Some((status.clone(), None)),
            (Ok(status), Some((_, Ok(diff)))) => Some((status.clone(), Some(diff.clone()))),
            _ => None,
        };
        if tx.send(Msg::Status(status)).is_err() {
            return;
        }
        if let Some((selected, diff)) = diff {
            let _ = tx.send(Msg::Diff(selected, diff));
        }
        ctx.request_repaint();
    }
}
