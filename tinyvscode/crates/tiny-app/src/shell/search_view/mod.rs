//! The Search view: text search across the folder, as you type.
//!
//! The search itself is [`tiny_search`], ripgrep's engine linked into the app. This module
//! owns the box, the options, the results as they stream in and the list, grouped by file.
//! The state and the search thread are here; `draw` draws the view.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use tiny_search::{Match, Query, Summary};

use crate::app::Msg;

mod draw;

#[cfg(test)]
mod tests;

/// How long the box must be quiet before a search starts by itself.
const TYPING_PAUSE: Duration = Duration::from_millis(250);
/// The shortest text searched while typing. Enter searches any text.
const MIN_TYPED_CHARS: usize = 2;
/// The characters of context a result line keeps before its match, after an ellipsis,
/// when the match is more than twice as far into the line.
const CONTEXT_CHARS: usize = 24;

/// How a result line is shown: where the shown part starts and where the searched text
/// is in it, as byte offsets into the line. Worked out once, when the result arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    from: usize,
    hit: Option<(usize, usize)>,
}

impl Shown {
    /// Leading blanks are dropped; a match far into the line keeps only some context
    /// before it. `hit` is where the search found the match, an empty one shows none.
    fn of(text: &str, hit: Option<(usize, usize)>) -> Self {
        let hit = hit.filter(|(at, end)| at < end);
        let mut from = text.len() - text.trim_start().len();
        if let Some((at, _)) = hit
            && at > from
            && text[from..at].chars().count() > 2 * CONTEXT_CHARS
        {
            from = text[..at]
                .char_indices()
                .rev()
                .nth(CONTEXT_CHARS - 1)
                .map_or(from, |(index, _)| index);
        }
        Self { from, hit }
    }
}

/// One row of the result list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// A file with matches: its first match and how many it has.
    File { first: usize, count: usize },
    /// A match, by its index into the results.
    Match(usize),
}

enum Progress {
    Idle,
    Running,
    Done { summary: Summary, took: Duration },
    Failed(String),
}

/// What the view asks the app to do after a frame.
#[derive(Default)]
pub struct Asked {
    /// Start a search for what the box holds now.
    pub search: bool,
    /// Open this file at this line.
    pub open: Option<(PathBuf, u32)>,
}

pub struct SearchState {
    pub query: Query,
    /// Move keyboard focus to the box on the next frame.
    pub focus: bool,
    /// The number of the search whose results are wanted. A running search with another
    /// number stops, and its messages are dropped.
    generation: Arc<AtomicU64>,
    typed_at: Option<Instant>,
    /// The text the results are for.
    searched: String,
    results: Vec<Match>,
    /// How each result is shown, by the same index.
    shown: Vec<Shown>,
    /// The highest line number among the results, which sizes the line-number column.
    highest_line: u32,
    rows: Vec<Row>,
    files: usize,
    progress: Progress,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: Query::default(),
            focus: false,
            generation: Arc::new(AtomicU64::new(0)),
            typed_at: None,
            searched: String::new(),
            results: Vec::new(),
            shown: Vec::new(),
            highest_line: 0,
            rows: Vec::new(),
            files: 0,
            progress: Progress::Idle,
        }
    }
}

impl Drop for SearchState {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

impl SearchState {
    /// Total matches held for the active search.
    pub fn match_count(&self) -> usize {
        self.results.len()
    }

    /// Stops any in-flight background search walk immediately.
    pub fn cancel_running(&mut self) {
        if matches!(self.progress, Progress::Running) {
            self.generation.fetch_add(1, Ordering::AcqRel);
            self.progress = Progress::Idle;
        }
        self.typed_at = None;
    }

    /// Stops any in-flight search and releases retained match buffers.
    pub fn clear_and_shrink(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.typed_at = None;
        self.progress = Progress::Idle;
        self.searched.clear();
        self.searched.shrink_to_fit();
        self.results = Vec::new();
        self.shown = Vec::new();
        self.rows = Vec::new();
        self.highest_line = 0;
        self.files = 0;
    }

    /// Resets results and increments the search generation for a multi-root workspace search.
    pub fn prepare_external_run(&mut self) -> (u64, Arc<AtomicU64>) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.typed_at = None;
        self.results.clear();
        self.shown.clear();
        self.highest_line = 0;
        self.rows.clear();
        self.files = 0;
        self.query.text = self.query.text.trim().to_owned();
        self.searched.clone_from(&self.query.text);
        if self.query.text.is_empty() {
            self.progress = Progress::Idle;
        } else {
            self.progress = Progress::Running;
        }
        (generation, Arc::clone(&self.generation))
    }
    /// Starts a search for the text in the box on a background thread, replacing any search
    /// in progress.
    pub fn start(&mut self, root: &Path, tx: &Sender<Msg>, ctx: &Context) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.typed_at = None;
        self.results.clear();
        self.shown.clear();
        self.highest_line = 0;
        self.rows.clear();
        self.files = 0;
        let mut query = self.query.clone();
        query.text = String::from(query.text.trim());
        self.searched.clone_from(&query.text);
        if query.text.is_empty() {
            self.progress = Progress::Idle;
            return;
        }
        self.progress = Progress::Running;

        let wanted = Arc::clone(&self.generation);
        let root = root.to_owned();
        let (tx, ctx) = (tx.clone(), ctx.clone());
        // Not `App::spawn`: a search sends many messages, its batches and then its end.
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = tiny_search::search(
                &root,
                &query,
                &|| wanted.load(Ordering::Relaxed) != generation,
                &mut |batch| {
                    // The receiver is gone only when the window has closed.
                    let _ = tx.send(Msg::SearchBatch(generation, batch));
                    ctx.request_repaint();
                },
            );
            let _ = tx.send(Msg::SearchDone {
                generation,
                result,
                took: started.elapsed(),
            });
            ctx.request_repaint();
        });
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::Relaxed) == generation
    }

    /// Takes matches a search found, unless they belong to a search that was replaced.
    pub fn add(&mut self, generation: u64, batch: Vec<Match>) {
        if !self.is_current(generation) {
            return;
        }
        for found in batch {
            let index = self.results.len();
            // The search sends the matches of one file together, so a new path starts a group.
            let same_file = self
                .results
                .last()
                .is_some_and(|last| last.path == found.path);
            if !same_file {
                self.files += 1;
                self.rows.push(Row::File {
                    first: index,
                    count: 0,
                });
            }
            if let Some(Row::File { count, .. }) = self
                .rows
                .iter_mut()
                .rev()
                .find(|row| matches!(row, Row::File { .. }))
            {
                *count += 1;
            }
            self.rows.push(Row::Match(index));
            self.shown.push(Shown::of(&found.text, found.hit));
            self.highest_line = self.highest_line.max(found.line);
            self.results.push(found);
        }
    }

    /// Records how a search ended, unless it was replaced.
    pub fn finish(&mut self, generation: u64, result: anyhow::Result<Summary>, took: Duration) {
        if !self.is_current(generation) {
            return;
        }
        self.progress = match result {
            Ok(summary) => Progress::Done { summary, took },
            Err(err) => Progress::Failed(format!("{err:#}")),
        };
    }

    fn summary_line(&self) -> Option<String> {
        let count = self.results.len();
        let files = match self.files {
            1 => "1 file".to_owned(),
            files => format!("{files} files"),
        };
        Some(match &self.progress {
            Progress::Idle | Progress::Failed(_) => return None,
            Progress::Running if count == 0 => "Searching…".to_owned(),
            Progress::Running => format!("Searching… {count} results in {files} so far"),
            Progress::Done { summary, took } => {
                let found = match (count, summary.more) {
                    (0, _) => format!("No results for “{}”", self.searched),
                    (_, true) => format!("The first {count} results, in {files}"),
                    (1, false) => format!("1 result in {files}"),
                    (_, false) => format!("{count} results in {files}"),
                };
                format!("{found} · {} ms", took.as_millis())
            }
        })
    }
}
