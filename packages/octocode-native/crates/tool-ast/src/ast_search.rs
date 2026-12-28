#[cfg(test)]
mod delivered_page_tests;
#[cfg(test)]
mod encoding_tests;
mod errors;
mod evidence;
#[cfg(test)]
mod execute_tests;
mod extension_filter;
#[cfg(test)]
mod fidelity_tests;
#[cfg(test)]
mod file_language_tests;
mod language;
#[cfg(test)]
mod lead_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod match_tests;
mod matches;
mod memo;
#[cfg(test)]
mod outline_tests;
pub mod output;
#[cfg(test)]
mod paging_tests;
mod placed_rows;
#[cfg(test)]
mod policy_tests;
mod region;
#[cfg(test)]
mod region_tests;
#[cfg(test)]
mod rule_tests;
mod scan_window;
mod shared_rows;
#[cfg(test)]
mod snippet_tests;
mod source;
mod symbols;
#[cfg(test)]
mod symbols_tests;
mod syntax;
#[cfg(test)]
mod test_code_tests;
#[cfg(test)]
mod test_rows;

use octocode_contract_types::ErrorCode;
use octocode_tools_shared::structure_rows::CodeShape;
use serde_json::Value;

use matches::MatchQuery;

/// What a structureSearch row holds besides its rows and the parts its page
/// measures itself (a census, diagnostics, warnings): remote and ref,
/// counts, pagination, progress and its continuation. Rows of hits measured
/// 230 to 663 such chars, a call repeating their query among them; this
/// bounds them with room to spare.
const ROW_BESIDE_ROWS_CHARS: usize = 1_000;

/// The calls a row can carry that repeat its query, each charged as the
/// call it is: a lead to another view, the lead into skipped files, and the
/// two calls that split a file past its source limit.
const QUERY_ECHOES: usize = 4;

/// Chars a page's rows may take: the response window less the row around
/// them, `measured` (what the page measured of it) and the rest bounded
/// ([`ROW_BESIDE_ROWS_CHARS`], and each call that repeats `query`, its path
/// spelled as a reply writes it, so either spelling of a path cuts the same
/// pages). A page with provenance also states its rows' source evidence,
/// which no row price holds: it keeps the shared fixed reserve
/// ([`octocode_runtime_base::response::page_windows::page_budget`]).
fn rows_budget(
    response_window: Option<usize>,
    (query, paths): (&Value, &octocode_runtime_base::policy::path::PathPolicy),
    measured: usize,
    provenance: bool,
) -> usize {
    use octocode_runtime_base::response::page_windows::{page_budget, page_chars};
    if provenance {
        return page_budget(response_window);
    }
    let mut query = query.clone();
    // A relative path is written as given; an absolute one inside the
    // workspace as rows name it.
    if let Some(path) = query
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| std::path::Path::new(path).is_absolute())
    {
        query["path"] = Value::from(paths.shown(path));
    }
    let call = octocode_runtime_base::response::result::restart_query(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &query,
    );
    let echo = octocode_engine::json_size::utf16_units(&call).unwrap_or(0);
    page_chars(
        response_window,
        ROW_BESIDE_ROWS_CHARS + QUERY_ECHOES * echo + measured,
    )
}
use syntax::{SyntaxQuery, execute_syntax};

use octocode_runtime_base::response::result::ToolError;

/// A source identity that remains resolvable without response rewriting.
pub(super) fn rooted_display(root: &std::path::Path, relative: &std::path::Path) -> String {
    root.join(relative).to_string_lossy().into_owned()
}

#[derive(Clone, Copy)]
pub(super) struct RowPaths<'a> {
    paths: &'a octocode_runtime_base::policy::path::PathPolicy,
    scope: &'a std::path::Path,
    is_file: bool,
}

impl<'a> RowPaths<'a> {
    pub(super) fn new(
        paths: &'a octocode_runtime_base::policy::path::PathPolicy,
        scope: &'a std::path::Path,
        is_file: bool,
    ) -> Self {
        Self {
            paths,
            scope,
            is_file,
        }
    }

    /// The file a row names as `shown`.
    pub(super) fn file(&self, shown: &str) -> std::path::PathBuf {
        if self.is_file {
            self.scope.to_path_buf()
        } else {
            self.scope.parent().unwrap_or(self.scope).join(shown)
        }
    }

    /// The path policy rows are delivered under.
    pub(super) fn policy(&self) -> &'a octocode_runtime_base::policy::path::PathPolicy {
        self.paths
    }

    /// `shown` as the response prints it. Warning text is not rewritten by
    /// the response stage, so a path it names is spelled here, the same way,
    /// to be passed on verbatim.
    pub(super) fn delivered(&self, shown: &str) -> String {
        let file = self.file(shown);
        self.paths
            .workspace_relative(&file)
            .unwrap_or_else(|| file.to_string_lossy().into_owned())
    }

    /// The characters `shown` takes in a row as delivered: its JSON string
    /// body in UTF-16 units, as the response window counts them.
    pub(super) fn chars(&self, shown: &str) -> usize {
        octocode_engine::json_size::string_body_units(&self.delivered(shown))
    }
}

/// Execute one typed row. The runtime parses the validated row with its
/// shared `parse_query`, so a shape mismatch has one code across tools.
/// Its rows show their sources as written: the path policy decides which
/// files it reads, and no text of a file it reads is withheld.
pub fn execute_ast(
    build: &'static str,
    query: &CodeShape,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
) -> Result<Value, ToolError> {
    execute_ast_with_index(build, query, paths, cancellation, response_window, None)
}

pub fn execute_ast_with_index(
    build: &'static str,
    query: &CodeShape,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Value, ToolError> {
    let requested = match query {
        CodeShape::Symbols(query) => query.path.as_ref().map(|path| path.as_str()),
        CodeShape::Match(query) => query.path.as_ref().map(|path| path.as_str()),
        CodeShape::MatchPaths(query) => query.path.as_ref().map(|path| path.as_str()),
        CodeShape::SyntaxTreeFile(query) => Some(query.path.as_str()),
        CodeShape::SyntaxTreeSnippet(_) => None,
    };
    // Inline source in place of a file: its rows name no file.
    let inline = match query {
        CodeShape::Symbols(_) | CodeShape::SyntaxTreeFile(_) => None,
        CodeShape::Match(query) => query.content.as_ref(),
        CodeShape::MatchPaths(query) => query.content.as_ref(),
        CodeShape::SyntaxTreeSnippet(query) => Some(&query.content),
    }
    .map(|content| content.as_str());
    // A walk that names no path walks the workspace root, as the contract
    // states its default.
    let requested = requested.or_else(|| inline.is_none().then_some(source::WALK_ROOT));
    let page = match query {
        // Identical rows asked at once share one page ([`shared_rows`]).
        CodeShape::Symbols(query) => {
            shared_rows::symbols_page(query, paths, cancellation, response_window)
        }
        _ => run_ast(
            build,
            query,
            paths,
            cancellation,
            response_window,
            index_store,
        )
        .map(|mut data| {
            placed_rows::drop_placing_positions(&mut data);
            if inline.is_some() {
                source::drop_inline_name(&mut data);
            }
            data
        }),
    };
    page.map_err(|mut error| {
        // Inline source names no path to read or to look for.
        let Some(requested) = requested else {
            return error;
        };
        if matches!(
            error.code,
            ErrorCode::LanguageUnsupported
                | ErrorCode::SymbolsUnsupported
                | ErrorCode::CapabilityUnavailable
        ) && error.calls.is_none()
            && let Ok(path) = paths.validate_read(requested)
            && path.canonical.is_file()
        {
            error.calls = Some(Box::new(serde_json::json!({
                "read": output::unsupported_read(&path.canonical.to_string_lossy())
            })));
        }
        missing_path_recovery(error, requested, paths)
    })
}

/// A `notFound` for the query's path leads to the tree of its nearest
/// existing parent ([`missing_path_lead`]), the recovery every local tool
/// gives a missing path; its message names no absolute filesystem path.
///
/// [`missing_path_lead`]: octocode_runtime_base::response::result::missing_path_lead
fn missing_path_recovery(
    mut error: ToolError,
    requested: &str,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
) -> ToolError {
    if error.code != ErrorCode::NotFound || error.calls.is_some() {
        return error;
    }
    error.calls =
        octocode_runtime_base::response::result::missing_path_lead(paths, requested).map(Box::new);
    error
}

fn run_ast(
    build: &'static str,
    query: &CodeShape,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Value, ToolError> {
    match query {
        CodeShape::Symbols(query) => execute_symbols(query, paths, cancellation, response_window),
        CodeShape::Match(query) => matches::execute_match_with_index(
            build,
            MatchQuery::Content(query),
            paths,
            cancellation,
            response_window,
            index_store,
        ),
        CodeShape::MatchPaths(query) => matches::execute_match_with_index(
            build,
            MatchQuery::Summary(query),
            paths,
            cancellation,
            response_window,
            index_store,
        ),
        CodeShape::SyntaxTreeFile(query) => execute_syntax(
            SyntaxQuery::File(query),
            paths,
            cancellation,
            response_window,
        ),
        CodeShape::SyntaxTreeSnippet(query) => execute_syntax(
            SyntaxQuery::Snippet(query),
            paths,
            cancellation,
            response_window,
        ),
    }
}

pub use matches::execute_match;
pub use output::Output;
pub(crate) use symbols::execute_symbols;
