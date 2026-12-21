//! The dialect oxc reads a file as, the worker its jobs run on, and the parse
//! they read.

use oxc_parser::Parser;
use oxc_span::SourceType;
use std::sync::Arc;

use super::with_thread_allocator;
use octocode_engine::deep_stack::{
    job_cancelled, on_deep_stack, run_here_on_deep_stack, run_on_deep_stack,
};
use octocode_engine::text::JS_TS_EXTENSIONS;

/// The first Oxc failure diagnostic `(message, 1-based line)`.
pub(crate) type OxcFailure = (String, Option<u32>);

/// Outcome of attempting an Oxc parse/extraction for a source file.
pub(crate) enum OxcAttempt<T> {
    /// Not a JS/TS dialect handled by Oxc.
    NotJs,
    /// Oxc succeeded and produced a result.
    Ok(T),
    /// Oxc attempted to parse and failed (carrying its first diagnostic, if any).
    Failed(Option<OxcFailure>),
}

impl<T> OxcAttempt<T> {
    pub(crate) fn ok(self) -> Option<T> {
        match self {
            Self::Ok(value) => Some(value),
            Self::NotJs | Self::Failed(_) => None,
        }
    }
}

#[cfg(test)]
static OXC_PARSE_COUNTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(u64, usize), usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[cfg(test)]
fn content_test_key(content: &str) -> (u64, usize) {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    (hasher.finish(), content.len())
}

#[cfg(test)]
pub(crate) fn oxc_parse_count_of(content: &str) -> usize {
    let key = content_test_key(content);
    OXC_PARSE_COUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
pub(super) fn record_oxc_parse(content: &str) {
    let key = content_test_key(content);
    *OXC_PARSE_COUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(key)
        .or_insert(0) += 1;
}

/// Compact cache key for an Oxc [`SourceType`].
pub(super) fn source_type_key(source_type: SourceType) -> u8 {
    let mut key = 0u8;
    if source_type.is_typescript() {
        key |= 1 << 0;
    }
    if source_type.is_typescript_definition() {
        key |= 1 << 1;
    }
    if source_type.is_jsx() {
        key |= 1 << 2;
    }
    if source_type.is_module() {
        key |= 1 << 3;
    }
    if source_type.is_commonjs() {
        key |= 1 << 4;
    }
    if source_type.is_unambiguous() {
        key |= 1 << 5;
    }
    key
}

/// Extracts the first Oxc parse diagnostic's message and 1-based line number.
pub(super) fn first_diagnostic(
    content: &str,
    parser_ret: &oxc_parser::ParserReturn<'_>,
) -> Option<OxcFailure> {
    let error = parser_ret.diagnostics.first()?;
    let line = error
        .labels
        .first()
        .and_then(|label| content.get(..usize::try_from(label.offset()).ok()?))
        .map(|before| octocode_engine::num::saturating_u32(before.matches('\n').count()) + 1);
    Some((error.message.to_string(), line))
}

pub(super) fn source_type_for(ext: &str, file_path: &str, content: &str) -> SourceType {
    // oxc has no Flow parser. Flow annotations are close enough to TypeScript
    // that a TSX parse usually succeeds; when it cannot, the hard failure
    // routes the caller to the tree-sitter TSX grammar (see `grammar_extension`).
    if crate::grammar::is_flow_source(content, ext) {
        return SourceType::tsx();
    }
    // `from_path` owns the extension policy: `.cjs`/`.cts` are CommonJS (top-level
    // `return` allowed), `.mjs`/`.mts` are ES modules, `.js`/`.ts` are
    // unambiguous (module only with import/export), and `.d.ts`/`.d.mts`/`.d.cts`
    // are ambient declarations. Paths without a JS/TS extension fall back to the
    // caller's defaulted extension (`extension_of(.., "ts")`).
    // A parser override (`ext` other than the path's own) decides the dialect.
    let own_dialect = octocode_engine::text::extension_of(file_path, true, "ts") == ext;
    let source_type = own_dialect
        .then(|| SourceType::from_path(file_path).ok())
        .flatten()
        .or_else(|| SourceType::from_extension(ext).ok())
        .unwrap_or_else(SourceType::ts);
    // React components commonly live in plain `.js`/`.mjs`/`.cjs`; JSX there must
    // not be a parse error. TypeScript stays JSX-free so `<T>x` assertions parse.
    if source_type.is_javascript() {
        source_type.with_jsx(true)
    } else {
        source_type
    }
}

/// The extension naming the dialect of a file: its parser override, else its
/// own. An override selects a grammar and leaves the extraction to that
/// grammar's owner, so `typescript` on a `.ts` file reads as a plain `.ts`.
pub(super) fn dialect_extension(file_path: &str, parser: Option<&str>) -> String {
    parser.map_or_else(
        || octocode_engine::text::extension_of(file_path, true, "ts"),
        str::to_ascii_lowercase,
    )
}

/// Cheap pre-check so non-JS/TS files never pay for the content copy and the
/// big-stack worker thread; graph scans call this for every file in a repo.
pub(super) fn is_oxc_dialect(file_path: &str, parser: Option<&str>) -> bool {
    JS_TS_EXTENSIONS.contains(&dialect_extension(file_path, parser).as_str())
}

/// Run an oxc `job` on the deep-stack pool to completion: one file cannot be
/// paged (see `extractor::whole_file_deadline`); the caller's cancel stops
/// it. `None` for a non-JS/TS path. oxc can ICE on pathological input; the
/// unwind is contained by the deep-stack runner, which answers `None`, so it
/// never aborts the process. On a deep-stack worker already (a graph scan's)
/// the job runs here on the caller's text; elsewhere the text is copied to
/// go with the job to the pool.
pub(super) fn on_oxc_worker<T: Send + 'static>(
    content: &str,
    file_path: &str,
    parser: Option<&str>,
    job: impl FnOnce(&str, &str) -> Option<T> + Send + 'static,
) -> Option<T> {
    if !is_oxc_dialect(file_path, parser) {
        return None;
    }
    if on_deep_stack() {
        return run_here_on_deep_stack(|| job(content, file_path)).flatten();
    }
    let content = content.to_owned();
    let file_path = file_path.to_owned();
    run_on_deep_stack(move || job(&content, &file_path))
}

/// Like [`on_oxc_worker`], preserving whether Oxc was attempted and carrying its
/// first failure diagnostic so callers falling back to Tree-sitter never re-parse.
pub(super) fn on_oxc_worker_attempt<T: Send + 'static>(
    content: &str,
    file_path: &str,
    parser: Option<&str>,
    job: impl FnOnce(&str, &str) -> OxcAttempt<T> + Send + 'static,
) -> OxcAttempt<T> {
    if !is_oxc_dialect(file_path, parser) {
        return OxcAttempt::NotJs;
    }
    if on_deep_stack() {
        return run_here_on_deep_stack(|| Some(job(content, file_path)))
            .flatten()
            .unwrap_or(OxcAttempt::Failed(None));
    }
    let content: Arc<str> = Arc::from(content);
    let file_path: Arc<str> = Arc::from(file_path);
    run_on_deep_stack(move || Some(job(&content, &file_path))).unwrap_or(OxcAttempt::Failed(None))
}

/// Parse JS/TS `content` on the thread arena (`TOKENS` keeps the token
/// stream) and hand `f` the extension and the parse. `None` for a non-JS/TS
/// extension, a file nested deeper than oxc's stack holds
/// ([`super::nesting`]), a cancelled job, or a hard parse failure with
/// nothing recovered: the caller then falls back to the more error-tolerant
/// tree-sitter path rather than emit a stub.
pub(super) fn with_js_program<const TOKENS: bool, R>(
    content: &str,
    file_path: &str,
    parser: Option<&str>,
    f: impl for<'a> FnOnce(String, oxc_parser::ParserReturn<'a>) -> Option<R>,
) -> Option<R> {
    with_js_program_attempt::<TOKENS, R>(content, file_path, parser, f).ok()
}

/// Like [`with_js_program`], returning [`OxcAttempt::Failed`] with the first
/// nesting or syntax diagnostic when Oxc cannot produce facts.
pub(super) fn with_js_program_attempt<const TOKENS: bool, R>(
    content: &str,
    file_path: &str,
    parser: Option<&str>,
    f: impl for<'a> FnOnce(String, oxc_parser::ParserReturn<'a>) -> Option<R>,
) -> OxcAttempt<R> {
    let ext = dialect_extension(file_path, parser);
    if !JS_TS_EXTENSIONS.contains(&ext.as_str()) {
        return OxcAttempt::NotJs;
    }
    if let Some(too_deep) = super::nesting::too_deep(content, &ext) {
        return OxcAttempt::Failed(Some((too_deep.reason(), too_deep.line)));
    }
    with_thread_allocator(|allocator| {
        #[cfg(test)]
        record_oxc_parse(content);
        let parser = Parser::new(
            allocator,
            content,
            source_type_for(&ext, file_path, content),
        );
        let parser_ret = if TOKENS {
            parser
                .with_config(oxc_parser::config::TokensParserConfig)
                .parse()
        } else {
            parser.parse()
        };
        if job_cancelled() {
            return OxcAttempt::Failed(None);
        }
        if parser_ret.program.body.is_empty() && !parser_ret.diagnostics.is_empty() {
            return OxcAttempt::Failed(first_diagnostic(content, &parser_ret));
        }
        let diag = first_diagnostic(content, &parser_ret);
        match f(ext, parser_ret) {
            Some(result) => OxcAttempt::Ok(result),
            None if job_cancelled() => OxcAttempt::Failed(None),
            None => OxcAttempt::Failed(diag),
        }
    })
}
