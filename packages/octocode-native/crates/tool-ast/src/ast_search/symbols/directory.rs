use super::ast_search_query_symbols;
use super::outline::{Outline, OutlineFile, declarations, reduce_document};
use ignore::gitignore::Gitignore;
use octocode_contract_types::AstSearchQuerySymbols;
use octocode_engine::types::GraphFactsScanOptions;
use octocode_runtime_base::policy::prune::DefaultsFlag;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::{
    execution::cancel::CancellationCheck,
    policy::{path::PathPolicy, prune},
};
use serde_json::json;

/// The engine walk options a directory outline scans with.
fn directory_scan_options(
    q: &AstSearchQuerySymbols,
    canonical: &std::path::Path,
    global_ignore: octocode_engine::search::walk::GlobalIgnore,
) -> GraphFactsScanOptions {
    GraphFactsScanOptions {
        path: canonical.to_string_lossy().into_owned(),
        default_exclude_dir: Some(prune::walk_names(
            q.default_excludes.defaults(),
            &ast_search_query_symbols::include(q),
        )),
        exclude: ast_search_query_symbols::exclude(q),
        max_files: crate::ast_search::scan_window::window_files(
            ast_search_query_symbols::scan_offset(q),
        ),
        skip_files: Some(ast_search_query_symbols::scan_offset(q)),
        max_file_bytes: Some(
            octocode_runtime_base::security::SourceLimits::REAL.whole_source_bytes(),
        ),
        language_globs: ast_search_query_symbols::language_globs(q)
            .as_ref()
            .map(octocode_tools_shared::ast_rule::language_globs),
        // The ignore rules `match` and the text tools walk by, off only with
        // `includeIgnored`.
        ignore: octocode_engine::types::IgnorePolicy::new(q.include_ignored, q.include_hidden),
        global_ignore,
    }
}

/// Every file's declarations under a directory (see [`outline_walked`]).
#[cfg(test)]
pub(crate) fn outline_directory(
    q: &AstSearchQuerySymbols,
    canonical: &std::path::Path,
    paths: &PathPolicy,
    cancel: &dyn CancellationCheck,
) -> Result<Outline, ToolError> {
    let scoped = octocode_tools_shared::test_code::Scoped::of(q.test_code, paths);
    let walk = walk_directory(q, canonical, (paths, scoped.as_ref()), cancel)?;
    outline_walked(q, canonical, (walk, scoped.as_ref()), cancel)
}

/// The candidate files a directory outline scans, in walk order, and what
/// that walk left out.
pub(super) struct DirectoryWalk {
    pub(super) files: octocode_engine::types::FileSystemQueryResult,
    /// What the walk left out: the ignored, dot and default-excluded paths
    /// that could hold an outlinable file, what the path policy withheld,
    /// and Octocode's own store directories.
    pub(super) skipped: octocode_runtime_base::policy::discovery::WalkSkips,
    /// Entries the walk could not read, and how many for want of
    /// permission.
    pub(super) walk_errors: (u32, u32),
    /// The global ignore rules of the call that walked.
    global_ignore: octocode_engine::search::walk::GlobalIgnore,
    /// The directories the walk admitted, in no order: an entry added or
    /// removed in one changes its stamp ([`super::continuation::Continuation::proof`]).
    pub(super) dirs: Vec<std::path::PathBuf>,
}

/// Walk a directory outline's candidates once; the page scans that walk
/// and a continuation reads it to key the set its first page stored.
pub(super) fn walk_directory(
    q: &AstSearchQuerySymbols,
    canonical: &std::path::Path,
    (paths, scoped): (
        &PathPolicy,
        Option<&octocode_tools_shared::test_code::Scoped>,
    ),
    cancel: &dyn CancellationCheck,
) -> Result<DirectoryWalk, ToolError> {
    #[cfg(test)]
    WALKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(canonical.to_path_buf());
    let outlined = octocode_engine::signatures::languages::RegistryView::installed()
        .extensions(octocode_engine::text::analysis::AnalysisOperation::Declarations);
    let mapped = mapped_files(q, canonical)?;
    // `include` keeps the files `match` keeps by it: the engine's outline
    // walk takes no include globs, so this walk's admission applies the
    // same compiled set, before the path policy is asked (a file the globs
    // leave out is no gap of this outline, withheld or not).
    let include = ast_search_query_symbols::include(q);
    let globs = octocode_engine::search::glob::compile(canonical, &include, &[])
        .map_err(crate::ast_search::errors::native_error)?;
    let admission = octocode_runtime_base::policy::discovery::WalkAdmission::new(
        paths.discovery_walk(),
        canonical,
        octocode_runtime_base::policy::discovery::WalkRules {
            defaults: q.default_excludes.defaults(),
            include: &include,
            generated: true,
            engine_prunes: true,
        },
    );
    let dirs = std::sync::Mutex::new(Vec::new());
    let files = octocode_engine::fact_scan::walk_graph_fact_files(
        &directory_scan_options(q, canonical, paths.global_ignore()),
        &|path, file_type| {
            // The entry's extension is read once, however many checks ask.
            let verdict = std::cell::OnceCell::new();
            if file_type.is_some_and(|kind| !kind.is_dir()) && !globs.includes(path, false) {
                return false;
            }
            let is_outlinable =
                || *verdict.get_or_init(|| outlinable(&outlined, mapped.as_ref(), path));
            // Only a directory or an outlinable file leaves absence unproven
            // when the policy withholds it or it is a link (the walk follows
            // none). The outline walk hides dot entries unless
            // `includeHidden`: one out of view is not disclosed.
            let admitted = admission.admit(path, file_type, |is_dir| {
                (q.include_hidden == Some(true)
                    || !path
                        .file_name()
                        .is_some_and(octocode_engine::search::walk::is_hidden_name))
                    && (is_dir || is_outlinable())
            }) && scoped.is_none_or(|scoped| {
                // Only an outlinable file is one the scope leaves unread.
                let is_dir = file_type.map_or_else(|| path.is_dir(), |kind| kind.is_dir());
                (!is_dir && !is_outlinable()) || scoped.reads(path, is_dir)
            });
            if admitted && file_type.is_some_and(|kind| kind.is_dir()) {
                dirs.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(path.to_path_buf());
            }
            admitted
        },
        &|| cancel.check().is_err(),
    )
    .map_err(|error| ToolError::graph_scan(&error, cancel))?;
    // What the walk's own rules left out joins the admission's ledger: a
    // file only when it is outlinable.
    admission.record_left_out(
        (&files.ignored, &files.hidden, &files.pruned_dirs),
        |path| globs.includes(path, false) && outlinable(&outlined, mapped.as_ref(), path),
    );
    Ok(DirectoryWalk {
        walk_errors: (files.skipped, files.permission_denied),
        global_ignore: paths.global_ignore(),
        files,
        skipped: admission.skipped(),
        dirs: dirs
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    })
}

/// Every directory outline walk's root, for the tests that count walks.
#[cfg(test)]
pub(crate) static WALKS: std::sync::Mutex<Vec<std::path::PathBuf>> =
    std::sync::Mutex::new(Vec::new());

/// The declarations of a walked directory's files. A name filter is a byte
/// prefilter first: a file that never spells any filter text cannot declare
/// a matching name, so it is read but not parsed.
pub(super) fn outline_walked(
    q: &AstSearchQuerySymbols,
    canonical: &std::path::Path,
    (walk, scoped): (
        DirectoryWalk,
        Option<&octocode_tools_shared::test_code::Scoped>,
    ),
    cancel: &dyn CancellationCheck,
) -> Result<Outline, ToolError> {
    let filter = ast_search_query_symbols::name_filter(q);
    let keep = |source: &str| {
        filter
            .as_ref()
            .is_none_or(|filter| filter.spelled_in(source))
    };
    let rooted = |relative: &str| {
        crate::ast_search::rooted_display(canonical, std::path::Path::new(relative))
    };
    let failure = std::sync::Mutex::new(None);
    let map = |view: &octocode_engine::fact_scan::GraphFactsView<'_>| {
        let project = || -> Result<Option<OutlineFile>, ToolError> {
            let cancelled = || cancel.check().is_err();
            let mut maps = super::super::source::mapping_budget(cancel, &cancelled);
            let mut evidence =
                super::super::evidence::FileEvidence::new(view.source, &mut maps, cancel);
            let file = canonical.join(view.relative_path);
            let (rows, name_columns, off_kind, notes) = reduce_document(
                q,
                (
                    filter.as_ref(),
                    scoped.map(|scoped| (scoped, file.as_path())),
                ),
                view.facts,
                || Some(view.content.to_owned()),
                &mut evidence,
            )?;
            let source_descriptors = evidence.finish()?;
            Ok(
                (!rows.is_empty() || !off_kind.is_empty() || !notes.is_empty()).then(|| {
                    OutlineFile {
                        path: rooted(view.relative_path),
                        rows,
                        name_columns,
                        off_kind,
                        notes,
                        source_descriptors,
                    }
                }),
            )
        };
        match project() {
            Ok(file) => file,
            Err(error) => {
                failure
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get_or_insert(error);
                None
            }
        }
    };
    let scan = octocode_engine::fact_scan::scan_walked_graph_facts_within(
        directory_scan_options(q, canonical, walk.global_ignore),
        walk.files,
        octocode_engine::fact_scan::FactsSource::Declarations(&|source, path, parser| {
            declarations(source, &path.to_string_lossy(), parser)
        }),
        &keep,
        &map,
        &|| {
            cancel.check().is_err()
                || failure
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_some()
        },
        // The time budget alone does not bound what is kept: a file can hold
        // millions of rows.
        &octocode_engine::fact_scan::ScanHold {
            limit: crate::ast_search::scan_window::memory_limit(),
            weigh: &OutlineFile::heap_bytes,
        },
    );
    if let Some(error) = failure
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        return Err(error);
    }
    let scan = scan.map_err(|error| ToolError::graph_scan(&error, cancel))?;
    let diagnostics = scan
        .skipped
        .iter()
        .map(|d| json!({"path":rooted(&d.relative_path),"message":format!("{}: {}",d.code,d.message)}))
        .collect();
    let files = scan
        .kept
        .into_iter()
        .map(|(_, file)| file)
        .collect::<Vec<_>>();
    Ok(Outline {
        scanned: scan.parsed + scan.passed_over,
        files,
        truncated: scan.truncated,
        scan_resume: scan.scan_resume,
        skipped: scan.files_skipped,
        diagnostics,
        walk_skips: walk.skipped,
        walk_errors: walk.walk_errors,
        test_code_excluded: scoped
            .map(octocode_tools_shared::test_code::Scoped::excluded)
            .unwrap_or_default(),
        test_code_unread: scoped
            .map(octocode_tools_shared::test_code::Scoped::unread)
            .unwrap_or_default(),
    })
}

/// The files a directory query's `parserGlobs` map to a grammar, compiled
/// against the scanned root in the one local glob dialect the outline scan
/// uses; `None` without globs. A glob that does not compile is `invalidGlob`.
fn mapped_files(
    q: &AstSearchQuerySymbols,
    root: &std::path::Path,
) -> Result<Option<Gitignore>, ToolError> {
    let Some(globs) = ast_search_query_symbols::language_globs(q) else {
        return Ok(None);
    };
    octocode_engine::search::glob::set(
        root,
        globs.values().flatten().map(String::as_str),
        "parserGlobs",
    )
    .map_err(crate::ast_search::errors::native_error)
}

/// Whether the outline scan parses `path`: an outlined extension, or a
/// `parserGlobs` match.
pub(super) fn outlinable(
    outlined: &[String],
    mapped: Option<&Gitignore>,
    path: &std::path::Path,
) -> bool {
    outlined.contains(&octocode_engine::text::extension_of(
        &path.to_string_lossy(),
        true,
        "",
    )) || mapped.is_some_and(|set| octocode_engine::search::glob::matches(set, path, false))
}
