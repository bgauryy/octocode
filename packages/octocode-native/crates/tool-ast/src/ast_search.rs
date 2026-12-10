#[cfg(test)]
mod delivered_page_tests;
#[cfg(test)]
mod encoding_tests;
mod errors;
mod evidence;
#[cfg(test)]
mod execute_tests;
#[cfg(test)]
mod fidelity_tests;
#[cfg(test)]
mod file_language_tests;
mod judged_rows;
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

use octocode_contract_types::{AstSearchQuery, ErrorCode};
use serde_json::Value;

use matches::MatchQuery;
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
/// Its rows show their sources as `security` judges them whole
/// ([`judged_rows`]).
pub fn execute_ast(
    build: &'static str,
    query: &AstSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    security: &octocode_runtime_base::security::ContentSecurity,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
) -> Result<Value, ToolError> {
    execute_ast_with_index(
        build,
        query,
        paths,
        security,
        cancellation,
        response_window,
        None,
    )
}

pub fn execute_ast_with_index(
    build: &'static str,
    query: &AstSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    security: &octocode_runtime_base::security::ContentSecurity,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<Value, ToolError> {
    let requested = match query {
        AstSearchQuery::Symbols(query) => query.path.as_ref().map(|path| path.as_str()),
        AstSearchQuery::Match0(query) => query.path.as_ref().map(|path| path.as_str()),
        AstSearchQuery::MatchView(query) => query.path.as_ref().map(|path| path.as_str()),
        AstSearchQuery::SyntaxTreePath(query) => Some(query.path.as_str()),
        AstSearchQuery::SyntaxTreeContent(_) => None,
    };
    // Inline source in place of a file: its rows are cut from the snippet
    // judged whole, as a file's are from the file.
    let inline = match query {
        AstSearchQuery::Symbols(_) | AstSearchQuery::SyntaxTreePath(_) => None,
        AstSearchQuery::Match0(query) => query.content.as_ref(),
        AstSearchQuery::MatchView(query) => query.content.as_ref(),
        AstSearchQuery::SyntaxTreeContent(query) => Some(&query.content),
    }
    .map(|content| content.as_str());
    // A walk that names no path walks the workspace root, as the contract
    // states its default.
    let requested = requested.or_else(|| inline.is_none().then_some(source::WALK_ROOT));
    let page = match query {
        // Identical rows asked at once share one page ([`shared_rows`]).
        AstSearchQuery::Symbols(query) => {
            shared_rows::symbols_page(query, paths, security, cancellation, response_window)
        }
        _ => run_ast(
            build,
            query,
            paths,
            cancellation,
            response_window,
            index_store,
        )
        .map(|(mut data, places)| {
            let sources = octocode_tools_shared::judged_rows::RowSources::as_shown(paths, security);
            let known = match inline {
                Some(code) => judged_rows::Known::holding(
                    source::INLINE_NAME,
                    octocode_tools_shared::judged_rows::judged_text(
                        code,
                        std::path::Path::new(source::INLINE_NAME),
                        security,
                    )
                    .as_shown(),
                ),
                None => judged_rows::Known::default(),
            };
            judged_rows::judge_rows_with(&mut data, &sources, places, &known);
            judged_rows::drop_judging_positions(&mut data);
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
    query: &AstSearchQuery,
    paths: &octocode_runtime_base::policy::path::PathPolicy,
    cancellation: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    response_window: Option<usize>,
    index_store: Option<
        &std::sync::Arc<dyn octocode_engine::search::trigram_index::IndexPersistence>,
    >,
) -> Result<(Value, judged_rows::NamePlaces), ToolError> {
    let unplaced = |data| (data, judged_rows::NamePlaces::default());
    match query {
        AstSearchQuery::Symbols(query) => {
            execute_symbols(query, paths, cancellation, response_window)
        }
        AstSearchQuery::Match0(query) => matches::execute_match_with_index(
            build,
            MatchQuery::Content(query),
            paths,
            cancellation,
            response_window,
            index_store,
        )
        .map(unplaced),
        AstSearchQuery::MatchView(query) => matches::execute_match_with_index(
            build,
            MatchQuery::Summary(query),
            paths,
            cancellation,
            response_window,
            index_store,
        )
        .map(unplaced),
        AstSearchQuery::SyntaxTreePath(query) => execute_syntax(
            SyntaxQuery::File(query),
            paths,
            cancellation,
            response_window,
        )
        .map(unplaced),
        AstSearchQuery::SyntaxTreeContent(query) => execute_syntax(
            SyntaxQuery::Snippet(query),
            paths,
            cancellation,
            response_window,
        )
        .map(unplaced),
    }
}

pub use matches::execute_match;
pub use output::Output;
pub(crate) use symbols::execute_symbols;
