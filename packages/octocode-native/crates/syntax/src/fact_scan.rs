//! The graph-facts scan: walks a tree for files of an outlined grammar,
//! reads and parses each one (reusing unchanged files' facts), and hands the
//! facts to the caller's map. The graph types it fills live in
//! [`octocode_engine::graph`]; the extraction lives in [`crate::signatures`].
use std::{fs, path::Path, sync::Arc};

use ignore::gitignore::Gitignore;

use octocode_engine::error::{ErrorKind, GraphScanError};
use octocode_engine::graph::{GraphFactsDocument, GraphFactsTypedEntry};
use octocode_engine::search::walk::Stop;
use octocode_engine::stamp::SourceStamp;
use octocode_engine::types::{
    FileSystemQueryOptions, GraphFactsScanDiagnostic, GraphFactsScanOptions,
};

mod evaluate;
use crate::signatures::languages::RegistryView;
pub use evaluate::{DECODED, PANICKED, SOURCE_BUDGET_EXCEEDED, over_budget_message, panicked};
pub use memory::{FileHold, Refusal, ScanMemory};
use octocode_engine::text::analysis::{AnalysisOperation, MapLimits};

mod memory;
/// One parsed file, borrowed during extraction: a caller reduces it to
/// what it keeps before the next file is read.
pub struct GraphFactsView<'a> {
    pub relative_path: &'a str,
    /// The source the facts were parsed from (the one read of the file).
    pub content: &'a str,
    pub content_digest: &'a str,
    pub source_stamp: Option<SourceStamp>,
    pub facts: &'a GraphFactsDocument,
    pub admitted: &'a octocode_engine::text::analysis::AdmittedSource<'a>,
    pub source: &'a octocode_engine::text::analysis::BoundSource<'a>,
    pub reference_counts: &'a [octocode_engine::graph::GraphReferenceCount],
    /// Full graph facts came from a caller-provided, validated checkpoint.
    pub reused: bool,
    /// What this file holds of the scan's shared memory, when the scan has
    /// one: the map draws its own allocations from it too.
    pub memory: Option<&'a memory::FileHold<'a>>,
}

impl GraphFactsView<'_> {
    /// The whole parsed file, owned.
    pub fn to_entry(&self) -> GraphFactsTypedEntry {
        GraphFactsTypedEntry {
            relative_path: self.relative_path.to_owned(),
            content_digest: self.content_digest.to_owned(),
            source_stamp: self.source_stamp,
            facts: self.facts.clone(),
            reference_counts: self.reference_counts.to_vec(),
        }
    }
}

/// The result of [`scan_walked_graph_facts`]: only what the map kept.
#[derive(Debug)]
pub struct GraphFactsMappedScan<T> {
    /// `(relative path, kept value)` per file the map kept, sorted by path.
    pub kept: Vec<(String, T)>,
    /// Files read and parsed (kept or not); skipped files are separate.
    pub parsed: usize,
    /// Files read that `keep` left unparsed.
    pub passed_over: usize,
    pub skipped: Vec<GraphFactsScanDiagnostic>,
    /// Files indexed from decoded text (code [`DECODED`], the shared
    /// decoding sentence), sorted by path: kept, never skipped.
    pub decoded: Vec<GraphFactsScanDiagnostic>,
    pub files_skipped: u32,
    pub truncated: bool,
    pub scan_resume: Option<u32>,
    /// The first candidate (absolute path, walk order) the walk cap left
    /// out: it and every later candidate are unread.
    pub scan_frontier: Option<String>,
    pub pruned_dirs: Vec<String>,
}

/// One `languageGlobs` rule: the parser extension it selects, and its glob
/// (see [`octocode_engine::search::glob`]).
pub type ParserOverride = (String, Gitignore);

/// Compiles `languageGlobs` rules against `root`; structureSearch `match` selects
/// its parsers with the same rules.
pub fn parser_overrides(
    root: &Path,
    rules: Option<&[octocode_engine::types::GraphLanguageGlob]>,
) -> Result<Vec<ParserOverride>, GraphScanError> {
    parser_overrides_with_registry(root, rules, RegistryView::installed())
}

pub fn parser_overrides_with_registry(
    root: &Path,
    rules: Option<&[octocode_engine::types::GraphLanguageGlob]>,
    registry: RegistryView<'_>,
) -> Result<Vec<ParserOverride>, GraphScanError> {
    if rules.unwrap_or_default().len() > 400 {
        return Err(GraphScanError::InvalidGlob(
            "parserGlobs exceeds 400 patterns".into(),
        ));
    }
    rules
        .unwrap_or_default()
        .iter()
        .map(|rule| {
            if rule.glob.len() > 256 || rule.glob.is_empty() {
                return Err(GraphScanError::InvalidGlob(
                    "glob must contain 1-256 characters".into(),
                ));
            }
            let extension = registry
                .select_one(&rule.language)
                .and_then(|entry| entry.extensions().first())
                .ok_or_else(|| {
                    GraphScanError::UnsupportedLanguage(format!(
                        "parserGlobs key {:?} must select one registered grammar",
                        rule.language
                    ))
                })?;
            let matcher = octocode_engine::search::glob::set(
                root,
                [rule.glob.as_str()].into_iter(),
                "parserGlobs",
            )
            .map_err(|error| GraphScanError::InvalidGlob(error.reason))?
            .unwrap_or_else(Gitignore::empty);
            Ok(((*extension).to_owned(), matcher))
        })
        .collect()
}

/// Where a scan takes each file's facts from.
#[derive(Clone, Copy)]
pub enum FactsSource<'a> {
    /// Full graph facts (declarations, calls, paths, references), freshly
    /// parsed from the selected source in this scan.
    Graph,
    /// Full facts may be reused from the caller's versioned persistent store,
    /// after the scan reads and fingerprints the current source.
    CachedGraph(&'a GraphFactsReuse<'a>),
    /// Declarations only, from the caller's [`DeclarationsExtraction`] and
    /// its cache. The scan keeps no copy, so one cache holds a file's
    /// declarations; the view's reference counts are empty.
    Declarations(&'a DeclarationsExtraction),
}

/// A caller's declarations extraction: `(admitted source, absolute path,
/// parser override)` to the file's declarations facts (`None`: no extractor,
/// a timeout). The source carries the digest its admission took, so the
/// extraction names the file without hashing it again.
pub type DeclarationsExtraction = dyn Fn(
        &octocode_engine::text::analysis::AdmittedSource<'_>,
        &Path,
        Option<&str>,
    ) -> Option<Arc<GraphFactsDocument>>
    + Sync;

/// The source identity a caller's persisted facts must satisfy.
pub struct GraphFactsReuseContext<'a> {
    pub relative_path: &'a str,
    pub content_digest: &'a str,
    pub source_digest: &'a str,
    pub parser: Option<&'a str>,
}

impl GraphFactsReuseContext<'_> {
    /// The scan and persistent-store accounting share this acceptance check.
    pub fn accepts(&self, entry: &GraphFactsTypedEntry) -> bool {
        entry.relative_path == self.relative_path
            && entry.content_digest == self.content_digest
            && entry.facts.file == self.relative_path
            && entry.facts.source_digest == self.source_digest
            && entry.facts.schema_version == crate::signatures::GRAPH_FACTS_SCHEMA_VERSION
    }
}

/// The current source's identity and parser override to previous facts.
/// The caller namespaces its store by extractor version and parser policy.
/// The scan rejects mismatched path/digest records and supplies current stamps.
pub type GraphFactsReuse<'a> =
    dyn Fn(&GraphFactsReuseContext<'_>) -> Option<GraphFactsTypedEntry> + Sync + 'a;

/// The candidate files a graph-facts scan of `options` reads, in walk order:
/// files of an outlined grammar (or mapped by `languageGlobs`) that `admit`
/// passes, up to `max_files` (unset: every one). A caller that needs
/// the file list first (to count or fingerprint a scope) walks once with
/// this and hands the walk to [`scan_walked_graph_facts`].
pub fn walk_graph_fact_files(
    options: &GraphFactsScanOptions,
    admit: &(dyn Fn(&Path, Option<fs::FileType>) -> bool + Sync),
    stop: &Stop<'_>,
) -> Result<octocode_engine::types::FileSystemQueryResult, GraphScanError> {
    walk_graph_fact_files_with_registry(options, admit, stop, RegistryView::installed())
}

pub fn walk_graph_fact_files_with_registry(
    options: &GraphFactsScanOptions,
    admit: &(dyn Fn(&Path, Option<fs::FileType>) -> bool + Sync),
    stop: &Stop<'_>,
    registry: RegistryView<'_>,
) -> Result<octocode_engine::types::FileSystemQueryResult, GraphScanError> {
    let root = std::path::PathBuf::from(&options.path);
    let overrides =
        parser_overrides_with_registry(&root, options.language_globs.as_deref(), registry)?;
    let extensions = registry.extensions(AnalysisOperation::GraphFacts);
    // A file only `languageGlobs` map to a grammar has an extension no grammar
    // claims, so with overrides the walk admits it by glob as well.
    let admitted = octocode_engine::search::fs_query::normalize_extensions(extensions.clone());
    let walk_filter = |path: &Path, file_type: Option<fs::FileType>, _| -> bool {
        if !admit(path, file_type) {
            return false;
        }
        let is_file = file_type.map_or_else(|| path.is_file(), |kind| kind.is_file());
        if overrides.is_empty() || !is_file {
            return true;
        }
        let name = path.file_name().map(|name| name.to_string_lossy());
        name.is_some_and(|name| octocode_engine::search::fs_query::has_extension(&name, &admitted))
            || overrides
                .iter()
                .any(|(_, matcher)| octocode_engine::search::glob::matches(matcher, path, false))
    };
    octocode_engine::search::fs_query::query_file_system(
        FileSystemQueryOptions {
            path: options.path.clone(),
            recursive: Some(true),
            ignore: options.ignore,
            global_ignore: options.global_ignore.clone(),
            entry_type: Some(octocode_engine::types::EntryType::File),
            extensions: overrides.is_empty().then_some(extensions),
            default_exclude_dir: options.default_exclude_dir.clone(),
            exclude: options.exclude.clone(),
            stop_at_limit: Some(true),
            limit: options.max_files,
            ..Default::default()
        },
        &walk_filter,
        stop,
    )
    .map_err(|error| match error.kind() {
        ErrorKind::InvalidGlob => GraphScanError::InvalidGlob(error.reason),
        _ => GraphScanError::Failed(error.reason),
    })
}

/// The markup files (Vue, Svelte, Astro, MDX, HTML) a graph-facts scan of
/// `options` leaves out: they have no grammar, so its walk does not list them.
pub fn walk_script_markup_files(
    options: &GraphFactsScanOptions,
    admit: &(dyn Fn(&Path, Option<fs::FileType>) -> bool + Sync),
    stop: &Stop<'_>,
) -> Result<octocode_engine::types::FileSystemQueryResult, GraphScanError> {
    octocode_engine::search::fs_query::query_file_system(
        FileSystemQueryOptions {
            path: options.path.clone(),
            recursive: Some(true),
            ignore: options.ignore,
            global_ignore: options.global_ignore.clone(),
            entry_type: Some(octocode_engine::types::EntryType::File),
            extensions: Some(
                crate::signatures::languages::SCRIPT_BEARING_MARKUP
                    .iter()
                    .map(|extension| (*extension).to_owned())
                    .collect(),
            ),
            default_exclude_dir: options.default_exclude_dir.clone(),
            exclude: options.exclude.clone(),
            stop_at_limit: Some(true),
            limit: options.max_files,
            ..Default::default()
        },
        &|path: &Path, file_type: Option<fs::FileType>, _| admit(path, file_type),
        stop,
    )
    .map_err(|error| match error.kind() {
        ErrorKind::InvalidGlob => GraphScanError::InvalidGlob(error.reason),
        _ => GraphScanError::Failed(error.reason),
    })
}

/// Scans the graph facts of `walked`, a [`walk_graph_fact_files`] walk of
/// these same `options` (so `max_files` and the filters agree), handing each
/// parsed file to `map` as soon as it is parsed and keeping only what `map`
/// returns, so the scan holds what the caller needs rather than every file's
/// facts at once. A file whose source `keep` rejects (a byte prefilter, e.g.
/// a name the caller looks for) is read once and neither parsed nor mapped.
/// `stop` cancels the scan.
///
/// An unset `max_files` caps nothing but the time (see
/// [`octocode_engine::scan_budget`]): files are read in chunks and the scan stops at the
/// first chunk boundary past the budget, reporting `scan_resume`.
pub fn scan_walked_graph_facts<T: Send>(
    options: GraphFactsScanOptions,
    walked: octocode_engine::types::FileSystemQueryResult,
    source: FactsSource<'_>,
    keep: &(dyn Fn(&str) -> bool + Sync),
    map: &(dyn Fn(&GraphFactsView<'_>) -> Option<T> + Sync),
    stop: &Stop<'_>,
) -> Result<GraphFactsMappedScan<T>, GraphScanError> {
    scan_walked_graph_facts_with_registry(
        options,
        walked,
        source,
        keep,
        map,
        stop,
        RegistryView::installed(),
        MapLimits::default(),
        None,
    )
}

/// What a scan's caller may hold: past `limit` by `weigh` the scan stops.
pub struct ScanHold<'a, T> {
    pub limit: usize,
    pub weigh: &'a (dyn Fn(&T) -> usize + Sync),
}

/// [`scan_walked_graph_facts`] that stops after the first file, in walk order, that
/// takes what `map` kept past `hold`, reporting `scan_resume`. The same files stop
/// at the same one, whatever the workers did; the first file always runs.
pub fn scan_walked_graph_facts_within<T: Send>(
    options: GraphFactsScanOptions,
    walked: octocode_engine::types::FileSystemQueryResult,
    source: FactsSource<'_>,
    keep: &(dyn Fn(&str) -> bool + Sync),
    map: &(dyn Fn(&GraphFactsView<'_>) -> Option<T> + Sync),
    stop: &Stop<'_>,
    hold: &ScanHold<'_, T>,
) -> Result<GraphFactsMappedScan<T>, GraphScanError> {
    scan_contained(|| {
        evaluate::evaluate_walk_with_registry(
            options,
            walked,
            source,
            keep,
            map,
            stop,
            (
                Some(octocode_engine::scan_budget::SCAN_TIME_BUDGET),
                Some(hold),
            ),
            RegistryView::installed(),
            (MapLimits::default(), None),
        )
    })
}

/// A scan whose panic no file's own work contained (each file's is its
/// named skip): the scan fails, naming where it panicked.
fn scan_contained<T>(
    scan: impl FnOnce() -> Result<GraphFactsMappedScan<T>, GraphScanError>,
) -> Result<GraphFactsMappedScan<T>, GraphScanError> {
    octocode_engine::contain::catch(octocode_engine::contain::Phase::Extract, scan).unwrap_or_else(
        |contained| {
            Err(GraphScanError::Failed(format!(
                "graph-facts scan failed: {contained}"
            )))
        },
    )
}

pub fn scan_walked_graph_facts_with_registry<T: Send>(
    options: GraphFactsScanOptions,
    walked: octocode_engine::types::FileSystemQueryResult,
    source: FactsSource<'_>,
    keep: &(dyn Fn(&str) -> bool + Sync),
    map: &(dyn Fn(&GraphFactsView<'_>) -> Option<T> + Sync),
    stop: &Stop<'_>,
    registry: RegistryView<'_>,
    map_limits: MapLimits,
    memory: Option<&ScanMemory<'_>>,
) -> Result<GraphFactsMappedScan<T>, GraphScanError> {
    scan_contained(|| {
        evaluate::evaluate_walk_with_registry(
            options,
            walked,
            source,
            keep,
            map,
            stop,
            (Some(octocode_engine::scan_budget::SCAN_TIME_BUDGET), None),
            registry,
            (map_limits, memory),
        )
    })
}

#[cfg(test)]
mod tests;
