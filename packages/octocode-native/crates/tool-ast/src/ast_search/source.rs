//! The source astSearch parses: read bounded, admitted as text, and the
//! terminal row (with its text-search reach) of a source past the limit.

use octocode_contract_types::ErrorCode;
use octocode_engine::text::ReadError;
use serde_json::Value;

use super::errors::{io_error, policy_error};
use octocode_runtime_base::policy::PolicyError;
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::display_name;

/// The source astSearch parses, read bounded at the whole-read limit
/// ([`octocode_runtime_base::security::SourceLimits::whole_source`]): every parse is
/// bounded by its work and the request, not by size. `None` when the file
/// is larger, or when its parse is estimated to need more memory than the
/// budget ([`octocode_syntax::structural::parse_cost`]): a dense one-line
/// file within the byte limit holds as many nodes as a far longer file.
pub(super) fn read_parse_source(path: &std::path::Path) -> Result<Option<Vec<u8>>, ToolError> {
    use octocode_tools_shared::source::read_bounded;
    match read_bounded(
        path,
        octocode_runtime_base::security::SourceLimits::REAL.whole_source,
    ) {
        Ok(bytes)
            if octocode_syntax::structural::parse_cost(&bytes)
                > octocode_syntax::structural::parse_budget() =>
        {
            Ok(None)
        }
        Ok(bytes) => Ok(Some(bytes)),
        Err(ReadError::TooLarge(_)) => Ok(None),
        Err(ReadError::NotRegular) => Err(io_error(
            &display_name(path),
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file"),
        )),
        Err(ReadError::Io(error)) => Err(io_error(&display_name(path), error)),
    }
}

/// The text astSearch parses from a source's bytes ([`read_parse_source`]):
/// the engine's one source admission as its directory scan applies it
/// (`Decoding::Lenient`: binary refused, UTF-8, BOM-marked UTF-16, else
/// Latin-1 or lossy UTF-8 with a warning), so a file parses the same named
/// alone or in a directory. Coordinates count the text a read shows of it
/// ([`admitted_for_match`]).
pub(super) fn parse_text<'b>(
    path: &std::path::Path,
    bytes: &'b [u8],
) -> Result<std::borrow::Cow<'b, str>, ToolError> {
    use octocode_engine::text::{Decoding, admit};
    admit(bytes, Decoding::Lenient)
        .map(|decoded| decoded.text)
        .map_err(|refusal| refusal_error(path, refusal))
}

/// [`parse_text`] as a match reads it ([`judge`]): the text a read shows,
/// each placeholder written over in place, so a match, or a line a hint
/// names for one, never depends on a hidden byte.
pub(super) fn matched_text<'b>(
    path: &std::path::Path,
    bytes: &'b [u8],
) -> Result<std::borrow::Cow<'b, str>, ToolError> {
    let text = parse_text(path, bytes)?;
    let hidden = hidden(path, &text);
    if hidden.is_empty() {
        return Ok(text);
    }
    let (matched, _) =
        octocode_engine::text::analysis::AdmittedSource::from_text(&text).judged(&hidden);
    Ok(std::borrow::Cow::Owned(matched.text().to_owned()))
}

/// The first line of `text` (the text a match reads of the source at `path`,
/// parsed with the grammar of extension `parser`, else its own) that holds a
/// syntax error, an `ERROR` node of its grammar; `None` when none is found.
pub(super) fn first_error_line(
    text: &str,
    path: &std::path::Path,
    parser: Option<&str>,
) -> Option<u32> {
    octocode_syntax::structural::search_detailed(
        text,
        &path.to_string_lossy(),
        parser,
        None,
        Some(&serde_json::json!({"kind": "ERROR"})),
    )
    .matches
    .iter()
    .map(|found| found.start_line)
    .min()
}

/// The first syntax error line of the file at `path` ([`first_error_line`]),
/// read as a match reads it.
pub(super) fn first_error_line_of(path: &std::path::Path) -> Option<u32> {
    let bytes = read_parse_source(path).ok().flatten()?;
    let text = matched_text(path, &bytes).ok()?;
    first_error_line(&text, path, None)
}

/// The spans of `text`, the admitted text of the source at `path`, a read
/// of it withholds, each with the placeholder the read shows there: the
/// source's whole-file judgment, by the pass kept of that text (which the
/// rows' own judging of the same text takes again).
fn hidden(path: &std::path::Path, text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    #[cfg(test)]
    READ.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(path.to_path_buf());
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let judged = octocode_tools_shared::judged_rows::judged_text_cached_at(text, path, &security);
    judged
        .redaction()
        .map(|(clean, edits)| {
            edits
                .runs(clean)
                .map(|(range, shown)| (range, shown.to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// Every source a match read as text (absolute), for the tests that count
/// the files a page reads.
#[cfg(test)]
static READ: std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// How many distinct files under `root` a match has read as text.
#[cfg(test)]
pub(super) fn files_read_under(root: &std::path::Path) -> usize {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    READ.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|path| path.starts_with(&root))
        .count()
}

/// What astSearch parses of every source: the text a read shows, each
/// placeholder written over in place ([`octocode_syntax::structural::JudgeText`]),
/// so a match, a count, a `regex` or `range` constraint, a
/// `follows`/`precedes` rule, a position or a digest never depends on a
/// hidden byte or its length: every position counts the text a read shows.
pub(super) fn judge() -> octocode_syntax::structural::TextJudge {
    octocode_syntax::structural::TextJudge(std::sync::Arc::new(hidden))
}

/// The one error of a source refused as text, whichever reader refused it:
/// binary content, or malformed declared UTF-16.
fn refusal_error(path: &std::path::Path, refusal: octocode_engine::text::Refusal) -> ToolError {
    use octocode_engine::text::Refusal;
    match refusal {
        Refusal::Binary => policy_error(PolicyError::new(
            octocode_runtime_base::policy::PolicyErrorCode::BinaryContent,
            format!("{} is binary content, not source text.", display_name(path)),
        )),
        Refusal::NotUnicode => ToolError::new(
            ErrorCode::Decode,
            format!(
                "Could not read {} as source text: {refusal}.",
                display_name(path)
            ),
        ),
    }
}

/// A source-map pass that ends with `cancel`'s request.
pub(super) fn mapping_budget<'a>(
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    cancelled: &'a (dyn Fn() -> bool + Sync),
) -> octocode_engine::text::analysis::MapBudget<'a> {
    octocode_engine::text::analysis::MapBudget::new(
        octocode_engine::text::analysis::MapLimits::default(),
        octocode_runtime_base::execution::cancel::deadline_of(cancel),
        cancelled,
    )
}

pub(super) fn admitted<'a>(
    path: &std::path::Path,
    bytes: &'a [u8],
    budget: &mut octocode_engine::text::analysis::MapBudget<'_>,
) -> Result<octocode_engine::text::analysis::AdmittedSource<'a>, ToolError> {
    use octocode_engine::text::analysis::{AdmittedSource, SourceError};
    AdmittedSource::from_bytes(bytes, &path.to_string_lossy(), budget).map_err(
        |error| match error {
            SourceError::Refused(refusal) => refusal_error(path, refusal),
            error => ToolError::source(error),
        },
    )
}

/// [`admitted`] as a match reads it ([`judge`]): the text a read shows, with
/// that shown text when a span was hidden, what the match's texts are
/// restated from ([`octocode_syntax::structural::restore_texts`]). Symbols
/// and syntax trees read it too, so every operation's positions, ranges and
/// digests count the shown text.
pub(super) fn admitted_for_match<'a>(
    path: &std::path::Path,
    bytes: &'a [u8],
    budget: &mut octocode_engine::text::analysis::MapBudget<'_>,
) -> Result<
    (
        octocode_engine::text::analysis::AdmittedSource<'a>,
        Option<String>,
    ),
    ToolError,
> {
    let admitted = admitted(path, bytes, budget)?;
    let hidden = hidden(path, admitted.text());
    if hidden.is_empty() {
        return Ok((admitted, None));
    }
    let (matched, shown) = admitted.judged(&hidden);
    Ok((matched, Some(shown)))
}

/// The path a `match` or `symbols` row walks when it names none and holds
/// no inline `content`: the workspace root, the default its contract states.
pub(super) const WALK_ROOT: &str = ".";

/// The name inline source (`content`) is parsed and judged under in place of a
/// file path: the input field that holds it. It names no file: nothing
/// reads it from disk, its rows are judged against the snippet itself
/// ([`super::judged_rows::Known::holding`]), and no row shows it
/// ([`drop_inline_name`]).
pub(super) const INLINE_NAME: &str = "content";

/// A snippet row's groups name no file: each group of `data.files` loses
/// the [`INLINE_NAME`] it was built under, and a group that held only that
/// name (a `files` view row) is not listed. `matchCount` counts the matches.
pub(super) fn drop_inline_name(data: &mut Value) {
    let Some(files) = data.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    files.retain_mut(|group| match group {
        Value::Object(fields) => {
            if fields.get("path").and_then(Value::as_str) == Some(INLINE_NAME) {
                fields.shift_remove("path");
            }
            !fields.is_empty()
        }
        Value::String(name) => name != INLINE_NAME,
        _ => true,
    });
}

/// The refusal of a `syntaxTree` row that names no source; the contract
/// refuses such a row first.
pub(super) fn no_source() -> ToolError {
    ToolError::new(
        ErrorCode::InvalidInput,
        "Set path to a file, or content with parser for a snippet.",
    )
}

/// The bytes inline source parses from, checked as a file's are: `parser`
/// names its grammar (no file name does), and its parse fits the memory
/// budget ([`read_parse_source`]). Provenance states the bytes of a file on
/// disk, which a snippet is not: normalization drops `includeProvenance` from
/// a snippet row, with a warning, before the row runs.
pub(super) fn inline_source<'a>(
    content: &'a str,
    parser: Option<&str>,
) -> Result<&'a [u8], ToolError> {
    if parser.is_none() {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            "content needs parser: name the snippet's grammar.",
        ));
    }
    let bytes = content.as_bytes();
    if octocode_syntax::structural::parse_cost(bytes) > octocode_syntax::structural::parse_budget()
    {
        return Err(ToolError::new(ErrorCode::FileTooLarge, TOO_LARGE));
    }
    Ok(bytes)
}

const TOO_LARGE: &str =
    "Source exceeds the byte limit of a whole read, or the memory its parse is estimated to need.";

/// The terminal row of a source larger than a whole read admits, with its
/// recovery ([`too_large_recovery`]).
pub(super) fn source_limit(
    canonical: &std::path::Path,
    path: &str,
    literal: Option<&str>,
) -> Value {
    let mut row = serde_json::json!({"status":"error","path":path,"errorCode":ErrorCode::FileTooLarge,"error":TOO_LARGE});
    octocode_runtime_base::response::paging::terminal_limit(
        &mut row,
        octocode_runtime_base::response::paging::PartialReason::FileTooLarge,
        &[],
    );
    let (hints, calls) = too_large_recovery(canonical, path, literal);
    octocode_runtime_base::response::result::set_hints(&mut row, hints);
    if let Some(calls) = calls {
        row["calls"] = calls;
    }
    row
}

/// The error of a source larger than a whole read admits, with its
/// recovery ([`too_large_recovery`]).
pub(super) fn too_large_error(
    canonical: &std::path::Path,
    path: &str,
    literal: Option<&str>,
) -> ToolError {
    let mut error = ToolError::new(ErrorCode::FileTooLarge, TOO_LARGE);
    let (hints, calls) = too_large_recovery(canonical, path, literal);
    error.hints = hints;
    error.calls = calls.map(Box::new);
    error
}

/// What recovers a source past the whole-read limit, offered only where the
/// next tool serves the file at its length: within the text-search line
/// ceiling, the shared large-source hint and a search of a searched literal
/// (a symbol name, a pattern without metavariables) in the same file;
/// otherwise, within the streaming ceiling, a windowed read of it. Past both,
/// nothing: every local reader would refuse it too.
fn too_large_recovery(
    canonical: &std::path::Path,
    path: &str,
    literal: Option<&str>,
) -> (Vec<String>, Option<Value>) {
    let len = std::fs::metadata(canonical).map_or(u64::MAX, |meta| meta.len());
    let searchable =
        len <= octocode_engine::search::text_search::DEFAULT_MAX_LINE_SEARCH_FILE_BYTES;
    let readable = len <= octocode_tools_shared::source_view::prepare::MAX_STREAM_SOURCE_BYTES;
    let hints = if searchable {
        vec![octocode_runtime_base::response::rows::LARGE_SOURCE_HINT.to_owned()]
    } else {
        Vec::new()
    };
    let lead = literal
        .filter(|_| searchable)
        .and_then(|literal| text_search(path, literal))
        .map(|lead| ("findText", lead))
        .or_else(|| {
            readable
                .then(|| window_read(path))
                .flatten()
                .map(|lead| ("read", lead))
        });
    let calls = lead.map(|(name, lead)| serde_json::json!({ name: lead }));
    (hints, calls)
}

/// A localFetch read of `path` from its first window.
fn window_read(path: &str) -> Option<Value> {
    let query: octocode_contract_types::LocalFetchQuery =
        serde_json::from_value(serde_json::json!({ "path": path })).ok()?;
    Some(octocode_runtime_base::response::result::Continuation::related_query(query).build())
}

pub(super) fn text_search(path: &str, literal: &str) -> Option<Value> {
    let literal = literal.trim();
    if literal.is_empty() || literal.contains('\n') {
        return None;
    }
    let query =
        octocode_tools_shared::source_view::extraction::text_search_query(path, &[literal])?;
    Some(octocode_runtime_base::response::result::Continuation::related_query(query).build())
}

/// A pattern's text when it names no metavariable: the literal a text
/// search can still find.
pub(super) fn pattern_literal(pattern: &str) -> Option<&str> {
    (!pattern.contains('$')).then_some(pattern)
}

#[cfg(test)]
mod tests;
