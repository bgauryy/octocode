//! The Search view: text search & replace across the folder, as you type.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use tiny_core::search::{Match, Query, Summary};

use crate::app::Msg;

mod draw;

#[cfg(test)]
mod tests;

const TYPING_PAUSE: Duration = Duration::from_millis(250);
const MIN_TYPED_CHARS: usize = 2;
const CONTEXT_CHARS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    from: usize,
    hit: Option<(usize, usize)>,
}

impl Shown {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    File { first: usize, count: usize },
    Match(usize),
}

enum Progress {
    Idle,
    Running,
    Done { summary: Summary, took: Duration },
    Failed(String),
}

#[derive(Default)]
pub struct Asked {
    pub search: bool,
    pub replace_all: bool,
    pub open: Option<(PathBuf, u32)>,
}

pub struct SearchState {
    pub query: Query,
    pub show_replace: bool,
    pub replace_text: String,
    pub include_files: String,
    pub exclude_files: String,
    pub focus: bool,
    pub cursor: usize,
    generation: Arc<AtomicU64>,
    typed_at: Option<Instant>,
    searched: String,
    results: Vec<Match>,
    shown: Vec<Shown>,
    highest_line: u32,
    rows: Vec<Row>,
    files: usize,
    progress: Progress,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            query: Query::default(),
            show_replace: false,
            replace_text: String::new(),
            include_files: String::new(),
            exclude_files: String::new(),
            focus: false,
            cursor: 0,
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
    pub(crate) fn excerpts(&self, root: &Path) -> Vec<crate::app::excerpts::Row> {
        self.results
            .iter()
            .map(|m| crate::app::excerpts::Row::new(root.join(&m.path), m.line))
            .collect()
    }

    #[cfg(any(test, feature = "scripted"))]
    pub fn match_count(&self) -> usize {
        self.results.len()
    }

    /// Unique relative file paths represented in the current search results.
    pub fn matched_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::with_capacity(self.files);
        for row in &self.rows {
            if let Row::File { first, .. } = *row
                && let Some(found) = self.results.get(first)
            {
                paths.push(found.path.clone());
            }
        }
        paths
    }

    pub fn effective_query(&self) -> Query {
        let mut q = self.query.clone();
        q.text = q.text.trim().to_owned();
        for inc in self
            .include_files
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.exclude_globs.push(format!("+{inc}"));
        }
        for exc in self
            .exclude_files
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            q.exclude_globs.push(exc.to_owned());
        }
        q
    }

    pub fn cancel_running(&mut self) {
        if matches!(self.progress, Progress::Running) {
            self.generation.fetch_add(1, Ordering::AcqRel);
            self.progress = Progress::Idle;
        }
        self.typed_at = None;
    }

    #[cfg(any(test, feature = "scripted"))]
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
        self.cursor = 0;
    }

    pub fn prepare_external_run(&mut self) -> (u64, Arc<AtomicU64>) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.typed_at = None;
        self.results.clear();
        self.shown.clear();
        self.highest_line = 0;
        self.rows.clear();
        self.files = 0;
        self.cursor = 0;
        self.query = self.effective_query();
        self.searched.clone_from(&self.query.text);
        self.progress = if self.query.text.is_empty() {
            Progress::Idle
        } else {
            Progress::Running
        };
        (generation, Arc::clone(&self.generation))
    }

    pub fn start(&mut self, root: &Path, tx: &Sender<Msg>, ctx: &Context) {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        self.typed_at = None;
        self.results.clear();
        self.shown.clear();
        self.highest_line = 0;
        self.rows.clear();
        self.files = 0;
        self.cursor = 0;
        let query = self.effective_query();
        self.searched.clone_from(&query.text);
        if query.text.is_empty() {
            self.progress = Progress::Idle;
            return;
        }
        self.progress = Progress::Running;

        let wanted = Arc::clone(&self.generation);
        let root = root.to_owned();
        let (tx, ctx) = (tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = tiny_core::search::search(
                &root,
                &query,
                &|| wanted.load(Ordering::Relaxed) != generation,
                &mut |batch| {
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

    pub fn add(&mut self, generation: u64, batch: Vec<Match>) {
        if !self.is_current(generation) {
            return;
        }
        for found in batch {
            let index = self.results.len();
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
