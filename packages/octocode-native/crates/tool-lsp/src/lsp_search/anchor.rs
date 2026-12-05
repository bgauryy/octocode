//! Request anchor resolution: the zero-based LSP position the server is
//! asked about, resolved on exactly the text synchronized with `didOpen`,
//! plus the one-based `resolvedSymbol` receipt presented to the caller.

use crate::lsp_search::lsp_search_query;
use octocode_contract_types::LspSearchQuery;
use octocode_lsp::resolver::{DEFAULT_RADIUS, resolve_position_in_file_content};
use octocode_lsp::types::{LspFuzzyPosition, LspResolvedSymbol};
use serde_json::{Value, json};

/// A resolved anchor: zero-based LSP `line`/`character` for the server, and
/// the public receipt (one-based) when the operation is anchored.
#[derive(Debug, PartialEq)]
pub(super) struct Anchor {
    pub(super) line: u32,
    pub(super) character: u32,
    pub(super) resolved_symbol: Option<Value>,
    /// Why the answer is anchored off the request's `line`, for the row's
    /// warnings.
    pub(super) warning: Option<String>,
    /// With a warning: the calls that find the line the name is spelled or
    /// declared on, for the row's `related`.
    pub(super) related: Vec<Value>,
}

impl Anchor {
    /// States on `row` why the answer is anchored off the request's line
    /// (`warning`), with the calls that find the line meant (`related`):
    /// evidence the answer may lack, so they are required leads.
    pub(super) fn disclose(row: &mut Value, warning: Option<String>, related: Vec<Value>) {
        octocode_runtime_base::response::paging::push_warnings(row, warning);
        for lead in related {
            octocode_runtime_base::response::result::attach_related(
                row,
                octocode_runtime_base::response::result::required_call(lead),
            );
        }
    }
}

/// A zero-based LSP position in `path`: where a request, or one of its
/// recovery steps, asks the server.
#[derive(Clone, Copy, Debug)]
pub(super) struct Position<'a> {
    pub(super) path: &'a str,
    pub(super) line: u32,
    pub(super) character: u32,
}

pub(super) fn is_anchored(operation: &str) -> bool {
    !matches!(
        operation,
        "documentSymbols" | "workspaceSymbol" | "diagnostic"
    )
}

/// Why an `lspSearch` request anchor could not be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AnchorError {
    MissingSource,
    MissingAnchor,
    NoDeclarationOutline {
        name: String,
    },
    UndeclaredSymbol {
        name: String,
        path: String,
    },
    AmbiguousDeclarations {
        name: String,
        count: usize,
        candidates: String,
        /// Each candidate's name line, in file order: the `line` a corrected
        /// request sends.
        lines: Vec<u32>,
    },
    /// A name path (`Class/method`) with an empty segment.
    MalformedNamePath {
        name: String,
    },
    /// A name path no declaration of the file's outline ends with.
    UndeclaredNamePath {
        name: String,
        /// Where the file declares the path's last name, as name paths with
        /// their lines; empty when it declares none.
        declared: String,
    },
    LineOutOfRange {
        asked: u32,
        length: usize,
        spelled: String,
    },
    SymbolResolution(String),
    QueryEdit(String),
}

impl std::fmt::Display for AnchorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSource => {
                f.write_str("symbolName anchors require a readable source file in path")
            }
            Self::MissingAnchor => f.write_str("lspSearch requires symbolName and line"),
            Self::NoDeclarationOutline { name } => write!(
                f,
                "No declaration outline for this file type, so `{name}` cannot anchor by name: send the line that spells it (find it with localSearch)."
            ),
            Self::UndeclaredSymbol { name, path } => write!(
                f,
                "`{name}` was not found in {path}: the file declares no such name. Without line, symbolName anchors at its one declaration; to anchor on a use, send its line (find it with localSearch)."
            ),
            Self::AmbiguousDeclarations {
                name,
                count,
                candidates,
                ..
            } => write!(
                f,
                "path declares `{name}` {count} times: {candidates}. Send the line of the one meant (each related call does)."
            ),
            Self::MalformedNamePath { name } => write!(
                f,
                "`{name}` has an empty name in its path: a member's path names each declaration around it, Class/method or Outer/Inner/method."
            ),
            Self::UndeclaredNamePath { name, declared } => {
                if declared.is_empty() {
                    write!(
                        f,
                        "`{name}` names no declaration of this file's outline, and the file declares no `{}`.",
                        name.rsplit('/').next().unwrap_or(name)
                    )
                } else {
                    write!(
                        f,
                        "`{name}` names no declaration of this file's outline; `{}` is declared as {declared}.",
                        name.rsplit('/').next().unwrap_or(name)
                    )
                }
            }
            Self::LineOutOfRange {
                asked,
                length,
                spelled,
            } => write!(
                f,
                "Line {asked} is out of range (file has {}); {spelled}",
                octocode_engine::text::counted(*length, "line", "lines")
            ),
            Self::SymbolResolution(reason) | Self::QueryEdit(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for AnchorError {}

impl From<AnchorError> for String {
    fn from(error: AnchorError) -> Self {
        error.to_string()
    }
}

/// Resolve the request anchor once. Document-wide operations need no anchor.
/// `source` is the document text sent in `didOpen` (`None` when no file was
/// synchronized); `symbolName` resolution runs on it, so the column is
/// computed on the text the server holds.
///
/// `resolvedSymbol` uses the public coordinate convention: `foundAtLine` and
/// `foundAtColumn` are one-based (LSP line/UTF-16 character + 1).
pub(super) fn resolve_anchor(
    query: &LspSearchQuery,
    path: &str,
    canonical_uri: &str,
    source: Option<&str>,
) -> Result<Anchor, AnchorError> {
    if !is_anchored(lsp_search_query::operation(query)) {
        return Ok(Anchor {
            line: 0,
            character: 0,
            resolved_symbol: None,
            related: Vec::new(),
            warning: None,
        });
    }
    if let Some(written) = lsp_search_query::symbol_name(query) {
        let source = source.ok_or(AnchorError::MissingSource)?;
        // No `line`: the one declaration of the name in the file is the
        // line, and the answer is the one a request sending it gets. A name
        // path anchors on its last name, at the declaration it names.
        let (asked, name) =
            declared_anchor(path, source, written, lsp_search_query::anchor_line(query))?;
        past_the_end(source, name, asked)?;
        let resolved = resolve_symbol(
            path,
            source,
            name,
            Some(asked),
            lsp_search_query::occurrence(query),
        )?;
        // The receipt adds what the request did not say: the column, and the
        // line only when the symbol sat off its `line`. The name is the
        // request's own `symbolName`.
        let mut symbol = json!({
            "path": super::render::uri_to_path(canonical_uri),
            "foundAtColumn": resolved.position.character + 1
        });
        if let Some(occurrence) = lsp_search_query::occurrence(query) {
            symbol["occurrence"] = json!(occurrence);
        }
        if resolved.line_offset != 0 || asked != resolved.found_at_line {
            symbol["foundAtLine"] = json!(resolved.found_at_line);
        }
        if resolved.line_offset != 0 {
            symbol["lineDeviation"] = json!(resolved.line_offset.unsigned_abs());
        }
        if last_member_start(name).is_none() {
            disclose_same_line(&mut symbol, &resolved, name);
        }
        if resolved.line_offset != 0 {
            disclose_rival_lines(&mut symbol, path, source, name, asked, &resolved);
        }
        let warning = (resolved.line_offset != 0)
            .then(|| moved_anchor(name, asked, source, &resolved, &symbol));
        let related = match (&warning, lsp_search_query::path(query)) {
            (Some(_), Some(asked)) => {
                super::failure::line_finders(name, &super::render::uri_to_path(asked))
            }
            _ => Vec::new(),
        };
        return Ok(Anchor {
            line: resolved.position.line,
            character: resolved.position.character,
            resolved_symbol: Some(symbol),
            warning,
            related,
        });
    }
    Err(AnchorError::MissingAnchor)
}

/// The one-based name line of the one declaration named `name` in `source`
/// (or, for a name the file only imports, of its one import binding): the
/// anchor of a request that sends no `line`. Several declarations of the
/// name are several identities, and none leaves only uses: both are refused
/// with the lines a corrected request sends, never chosen among. An `impl`
/// block names its type and declares nothing of that name.
fn declared_line(path: &str, source: &str, name: &str) -> Result<u32, AnchorError> {
    let Some(outline) = octocode_tools_shared::declarations::file_document(source, path) else {
        return Err(AnchorError::NoDeclarationOutline {
            name: name.to_owned(),
        });
    };
    let declared = outline
        .declarations
        .iter()
        .filter(|declaration| declaration.name == name && declaration.kind != "impl")
        .collect::<Vec<_>>();
    match declared.as_slice() {
        [one] => Ok(one.selection_range.start.line.saturating_add(1)),
        // A name the file imports, not declares, anchors on its one import
        // binding.
        [] => {
            let bound = outline
                .imports
                .iter()
                .filter(|import| import.local_name.as_deref() == Some(name))
                .map(|import| {
                    import
                        .local_range
                        .as_ref()
                        .map_or(import.line, |range| range.start.line.saturating_add(1))
                })
                .collect::<std::collections::BTreeSet<_>>();
            match bound.into_iter().collect::<Vec<_>>().as_slice() {
                [line] => Ok(*line),
                _ => Err(AnchorError::UndeclaredSymbol {
                    name: name.to_owned(),
                    path: path.to_owned(),
                }),
            }
        }
        several => {
            let candidates = several
                .iter()
                .map(|declaration| {
                    let line = declaration.selection_range.start.line.saturating_add(1);
                    // `parent` is a declaration id: its name is what a reader knows.
                    let parent = declaration.parent.as_ref().and_then(|id| {
                        outline
                            .declarations
                            .iter()
                            .find(|holder| holder.id == *id)
                            .map(|holder| &holder.name)
                    });
                    let holder = parent.or(declaration.owner.as_ref());
                    match holder {
                        Some(holder) => format!("line {line} ({} in {holder})", declaration.kind),
                        None => format!("line {line} ({})", declaration.kind),
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            Err(AnchorError::AmbiguousDeclarations {
                name: name.to_owned(),
                count: several.len(),
                candidates,
                lines: several
                    .iter()
                    .map(|declaration| declaration.selection_range.start.line.saturating_add(1))
                    .collect(),
            })
        }
    }
}

/// The one-based line a request anchors at, and the name it resolves there:
/// a `line` sent with a plain name is kept; a plain name without one is its
/// one declaration ([`declared_line`]); a name path is the declaration it
/// names ([`path_line`]), anchored on its last name.
fn declared_anchor<'a>(
    path: &str,
    source: &str,
    name: &'a str,
    line: Option<u32>,
) -> Result<(u32, &'a str), AnchorError> {
    match (NamePath::of(name)?, line) {
        (Some(named), line) => Ok((path_line(path, source, &named, line)?, named.leaf())),
        (None, Some(line)) => Ok((line, name)),
        (None, None) => Ok((declared_line(path, source, name)?, name)),
    }
}

/// A `symbolName` naming a member by its path in the file's outline
/// (`Class/method`, `Outer/Inner/method`): the names of the declarations
/// around it, outermost first, then its own. It matches every declaration
/// whose path ends with those names; a leading `/` matches only from the
/// file's top level.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct NamePath<'a> {
    written: &'a str,
    absolute: bool,
    names: Vec<&'a str>,
}

impl<'a> NamePath<'a> {
    /// `Ok(None)` for a plain name: one without `/`, or one spelling an
    /// operator (`operator/`, `operator/=`), whose `/` separates no names.
    /// A path with an empty name inside it (`A//m`) is refused.
    pub(super) fn of(written: &'a str) -> Result<Option<Self>, AnchorError> {
        let (absolute, rest) = match written.strip_prefix('/') {
            Some(rest) => (true, rest),
            None => (false, written),
        };
        let names_only = rest.chars().all(|ch| {
            ch == '/' || matches!(ch, '$' | '#' | '~') || octocode_engine::text::is_ident_char(ch)
        });
        if rest.is_empty()
            || !(absolute || rest.contains('/'))
            || !names_only
            || rest.ends_with('/')
        {
            return Ok(None);
        }
        let names = rest.split('/').collect::<Vec<_>>();
        if names.iter().any(|name| name.is_empty()) {
            return Err(AnchorError::MalformedNamePath {
                name: written.to_owned(),
            });
        }
        Ok(Some(Self {
            written,
            absolute,
            names,
        }))
    }

    /// The name the path ends with: the one the server is asked about.
    pub(super) fn leaf(&self) -> &'a str {
        self.names.last().copied().unwrap_or(self.written)
    }

    /// Whether `outline_path` (outermost first) is a declaration this path
    /// names.
    fn names_path(&self, outline_path: &[String]) -> bool {
        if self.absolute {
            outline_path.len() == self.names.len()
                && outline_path.iter().zip(&self.names).all(|(a, b)| a == b)
        } else {
            outline_path.len() >= self.names.len()
                && outline_path[outline_path.len() - self.names.len()..]
                    .iter()
                    .zip(&self.names)
                    .all(|(a, b)| a == b)
        }
    }
}

/// Each declaration of `outline` (impl blocks aside) with its name path,
/// outermost first: the names of the declarations holding it (an impl block
/// by its type), or, at the top, the type or scope it is written against
/// (a Go receiver, a C++ `A::B::` qualifier), then its own name.
fn outline_paths(
    outline: &octocode_engine::graph::GraphFactsDocument,
) -> Vec<(&octocode_engine::graph::GraphFactDeclaration, Vec<String>)> {
    let by_id = outline
        .declarations
        .iter()
        .map(|declaration| (declaration.id.as_str(), declaration))
        .collect::<std::collections::HashMap<_, _>>();
    let segment = |declaration: &octocode_engine::graph::GraphFactDeclaration| {
        if declaration.kind == "impl" {
            impl_self_type(&declaration.name)
                .unwrap_or(&declaration.name)
                .to_owned()
        } else {
            declaration.name.clone()
        }
    };
    outline
        .declarations
        .iter()
        .filter(|declaration| declaration.kind != "impl")
        .map(|declaration| {
            let mut names = vec![declaration.name.clone()];
            let mut top = declaration;
            // A parent chain is a tree's: bounded by the outline's size.
            for _ in 0..outline.declarations.len() {
                let Some(holder) = top.parent.as_deref().and_then(|id| by_id.get(id)) else {
                    break;
                };
                names.push(segment(holder));
                top = holder;
            }
            if let Some(owner) = &top.owner {
                let mut scopes = owner
                    .split("::")
                    .flat_map(|scope| scope.split('.'))
                    .filter(|scope| !scope.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                scopes.reverse();
                names.extend(scopes);
            }
            names.reverse();
            (declaration, names)
        })
        .collect()
}

/// The one-based name line of the declaration `named` addresses in
/// `source`. With `line`, the candidates are narrowed to the one declared
/// on it, else to those whose range holds it. None, or several left, are
/// refused naming each candidate with its line, never chosen among.
fn path_line(
    path: &str,
    source: &str,
    named: &NamePath<'_>,
    line: Option<u32>,
) -> Result<u32, AnchorError> {
    let Some(outline) = octocode_tools_shared::declarations::file_document(source, path) else {
        return Err(AnchorError::NoDeclarationOutline {
            name: named.written.to_owned(),
        });
    };
    let paths = outline_paths(&outline);
    let name_line = |declaration: &octocode_engine::graph::GraphFactDeclaration| {
        declaration.selection_range.start.line.saturating_add(1)
    };
    let mut matched = paths
        .iter()
        .filter(|(_, outline_path)| named.names_path(outline_path))
        .collect::<Vec<_>>();
    if let Some(line) = line {
        let on_line = matched
            .iter()
            .copied()
            .filter(|(declaration, _)| name_line(declaration) == line)
            .collect::<Vec<_>>();
        matched = if on_line.is_empty() {
            matched
                .into_iter()
                .filter(|(declaration, _)| {
                    let (start, end) = (
                        declaration.range.start.line.saturating_add(1),
                        declaration.range.end.line.saturating_add(1),
                    );
                    (start..=end).contains(&line)
                })
                .collect()
        } else {
            on_line
        };
    }
    let described = |found: &[&(&octocode_engine::graph::GraphFactDeclaration, Vec<String>)]| {
        found
            .iter()
            .map(|(declaration, outline_path)| {
                format!(
                    "line {} ({} {})",
                    name_line(declaration),
                    declaration.kind,
                    outline_path.join("/")
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    match matched.as_slice() {
        [(one, _)] => Ok(name_line(one)),
        [] => {
            let leaf = named.leaf();
            let declared = paths
                .iter()
                .filter(|(declaration, _)| declaration.name == leaf)
                .collect::<Vec<_>>();
            Err(AnchorError::UndeclaredNamePath {
                name: named.written.to_owned(),
                declared: described(&declared),
            })
        }
        several => Err(AnchorError::AmbiguousDeclarations {
            name: named.written.to_owned(),
            count: several.len(),
            candidates: described(several),
            lines: several
                .iter()
                .map(|(declaration, _)| name_line(declaration))
                .collect(),
        }),
    }
}

/// `query` with its `line` set to the one declaration of its `symbolName` in
/// the file at `path`, when it is anchored and sends none: every rung then
/// reads the request a caller sending that line makes. `Ok(None)` leaves the
/// request as sent (it has a line or no anchor, or the file cannot be read,
/// which the rung reading it reports); `Err` is the refusal of a name the
/// file declares several times or not at all.
pub(super) fn anchored_by_name(
    query: &LspSearchQuery,
    path: &str,
) -> Result<Option<LspSearchQuery>, AnchorError> {
    let Some(name) = lsp_search_query::symbol_name(query) else {
        return Ok(None);
    };
    let named = NamePath::of(name)?;
    let line = lsp_search_query::anchor_line(query);
    if named.is_none() && line.is_some() {
        return Ok(None);
    }
    let Ok(source) = super::source::read_bounded_source(std::path::Path::new(path)) else {
        return Ok(None);
    };
    // A name path becomes its last name at the line of the declaration it
    // names: the request every rung reads, and every call it offers, is
    // then one any server and text scan answers.
    let (line, leaf) = declared_anchor(path, &source.text, name, line)?;
    lsp_search_query::edited(query, &json!({ "line": line, "symbolName": leaf }))
        .map(Some)
        .map_err(|error| AnchorError::QueryEdit(error.to_string()))
}

/// The row of a request whose name the file declares several times: the
/// refusal naming each candidate, and per candidate the request sending its
/// line, which anchors on it. `None` for any other refusal.
pub(super) fn ambiguous_row(query: &LspSearchQuery, error: &AnchorError) -> Option<Value> {
    let AnchorError::AmbiguousDeclarations { lines, .. } = error else {
        return None;
    };
    let mut row = json!({
        "status": "error",
        "errorCode": octocode_contract_types::ErrorCode::InvalidInput,
        "error": error.to_string(),
    });
    for line in lines {
        let Ok(candidate) = lsp_search_query::edited(query, &json!({ "line": line })) else {
            continue;
        };
        octocode_runtime_base::response::result::attach_related(
            &mut row,
            octocode_runtime_base::response::result::Continuation::related_query(candidate).build(),
        );
    }
    Some(row)
}

/// A line that spells the name more than once was resolved to one
/// occurrence (`occurrence`, default the first): the receipt counts them and
/// names each other one by the `occurrence` that selects it, its column, and
/// the qualified spelling (`target.config`) that anchors on it without a
/// hint.
fn disclose_same_line(symbol: &mut Value, resolved: &LspResolvedSymbol, name: &str) {
    let columns = &resolved.occurrences_on_line;
    if columns.len() < 2 {
        return;
    }
    // One index of the line serves every occurrence on it.
    let line = &resolved.line_content;
    let index = octocode_engine::text::LineIndex::tree_sitter(line);
    let alternatives = columns
        .iter()
        .enumerate()
        .filter(|(_, column)| **column != resolved.position.character)
        .map(|(order, column)| {
            let mut alternative = json!({"occurrence": order, "foundAtColumn": column + 1});
            let byte = index.position_to_byte(line, 0, *column) as usize;
            if let Some(qualified) = qualified_at(line, byte, name) {
                alternative["symbolName"] = json!(qualified);
            }
            alternative
        })
        .collect::<Vec<_>>();
    symbol["occurrencesOnLine"] = json!(columns.len());
    symbol["alternatives"] = json!(alternatives);
}

/// Lines a refusal or a warning lists at most; the rest are counted.
const LISTED_LINES: usize = 8;

/// `lines` as text, the first [`LISTED_LINES`] named and the rest counted.
fn listed_lines(lines: &[u32]) -> String {
    let named = lines
        .iter()
        .take(LISTED_LINES)
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    match lines.len().saturating_sub(LISTED_LINES) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

/// A one-based `asked` line past the end of `source` names no line of the
/// file: anchoring on it would choose an identity by name alone, so the read
/// is refused, stating the file's length and the lines that spell the name.
fn past_the_end(source: &str, name: &str, asked: u32) -> Result<(), AnchorError> {
    let length = source.lines().count();
    if usize::try_from(asked).is_ok_and(|asked| asked <= length) {
        return Ok(());
    }
    let mut lines = super::importers::occurrences(source, name)
        .into_iter()
        .map(|(line, _, _)| line + 1)
        .collect::<Vec<_>>();
    lines.sort_unstable();
    lines.dedup();
    let spelled = if lines.is_empty() {
        format!("`{name}` is not spelled in it")
    } else {
        format!("`{name}` is spelled on line(s) {}", listed_lines(&lines))
    };
    Err(AnchorError::LineOutOfRange {
        asked,
        length,
        spelled,
    })
}

/// The warning of an anchor that moved: the name is not on the one-based
/// `asked` line, so the answer is for the spelling on the line `resolved`
/// names. When other lines spell the name too (the receipt's
/// `alternatives`, in `symbol`), the answer may be for another identity
/// than the one meant, and the warning lists them, every spelling of the
/// name in the file, not only the receipt's alternatives.
fn moved_anchor(
    name: &str,
    asked: u32,
    source: &str,
    resolved: &LspResolvedSymbol,
    symbol: &Value,
) -> String {
    let mut others = symbol
        .get("alternatives")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|alternative| alternative.get("foundAtLine").and_then(Value::as_u64))
        .filter_map(|line| u32::try_from(line).ok())
        .collect::<Vec<_>>();
    // Spellings the receipt does not name (it lists the nearest rivals only)
    // may be other symbols of that name too: the warning lists every line.
    let mut unnamed = super::importers::occurrences(source, name)
        .into_iter()
        .map(|(line, _, _)| line + 1)
        .filter(|line| *line != resolved.found_at_line && !others.contains(line))
        .collect::<Vec<_>>();
    unnamed.sort_unstable();
    unnamed.dedup();
    others.extend(unnamed);
    let rivals = if others.is_empty() {
        String::new()
    } else {
        format!(
            "; it is also spelled on line(s) {}, so this answer may be for another identity: send the line of the one meant",
            listed_lines(&others)
        )
    };
    let deviation = resolved.line_offset.unsigned_abs();
    let drift = if deviation as usize > DEFAULT_RADIUS {
        format!(" (lineDeviation: {deviation})")
    } else {
        String::new()
    };
    format!(
        "`{name}` is not on line {asked}: anchored on line {}{drift}{rivals}.",
        resolved.found_at_line
    )
}

/// A name that is not on its `line` resolved to the nearest line that
/// anchors it, which may hold another symbol of that spelling. Every other
/// line the resolver chose among (within its own reach of the one-based
/// `asked` line, [`DEFAULT_RADIUS`]) is a rival reading of a stale line
/// number, and so is the nearest line on the other side of `asked`, however
/// far: the resolver chose by nearness alone. A line out of that reach of
/// every spelling resolved to the file's one declaration, not by nearness:
/// the nearest line on its own side, when nearer than that declaration, is
/// a rival too. The receipt names each
/// as an alternative, nearest first, with the `line` that anchors on it and
/// its distance.
fn disclose_rival_lines(
    symbol: &mut Value,
    path: &str,
    source: &str,
    name: &str,
    asked: u32,
    resolved: &LspResolvedSymbol,
) {
    let below = resolved.found_at_line > asked;
    let by_nearness = resolved.found_at_line.abs_diff(asked) as usize <= DEFAULT_RADIUS;
    let other_side = |line: u32| if below { line < asked } else { line > asked };
    let mut lines = super::importers::occurrences(source, name)
        .into_iter()
        .map(|(line, _, _)| line + 1)
        .filter(|line| *line != resolved.found_at_line)
        .collect::<Vec<_>>();
    lines.sort_by_key(|line| (line.abs_diff(asked), *line));
    lines.dedup();
    // The resolver judges each spelling as it judged the anchor: a line it
    // anchors on exactly is one a request can name.
    let anchors = |line: u32| {
        resolve_symbol(path, source, name, Some(line), None)
            .ok()
            .filter(|rival| rival.line_offset == 0)
    };
    // The nearest anchoring line found on the other side, and on the
    // resolved line's own side: wanted only when nearness did not choose,
    // and only nearer to `asked` than the resolved line.
    let (mut crossed, mut beside) = (false, by_nearness);
    let resolved_distance = resolved.found_at_line.abs_diff(asked);
    let mut rivals = Vec::new();
    for line in lines {
        beside |= line.abs_diff(asked) >= resolved_distance;
        let chosen_among = line.abs_diff(asked) as usize <= DEFAULT_RADIUS;
        let crossing = !crossed && other_side(line);
        let nearest_beside = !beside && !other_side(line);
        if !chosen_among && crossed && beside {
            break;
        }
        if !chosen_among && !crossing && !nearest_beside {
            continue;
        }
        let Some(rival) = anchors(line) else {
            continue;
        };
        crossed |= crossing;
        beside |= nearest_beside;
        rivals.push(json!({
            "foundAtLine": rival.found_at_line,
            "foundAtColumn": rival.position.character + 1,
            "lineDeviation": rival.found_at_line.abs_diff(asked),
        }));
    }
    if rivals.is_empty() {
        return;
    }
    match symbol.get_mut("alternatives").and_then(Value::as_array_mut) {
        Some(listed) => listed.extend(rivals),
        None => symbol["alternatives"] = json!(rivals),
    }
}

/// `qualifier.name` (or `::`, `->`) when the occurrence at byte `at` of
/// `line` is a member access; `None` for a bare name.
fn qualified_at(line: &str, at: usize, name: &str) -> Option<String> {
    let before = line.get(..at)?;
    let (separator, rest) = ["::", "->", "."].iter().find_map(|separator| {
        before
            .strip_suffix(separator)
            .map(|rest| (*separator, rest))
    })?;
    let start = rest
        .char_indices()
        .rev()
        .take_while(|(_, ch)| octocode_engine::text::is_ident_char(*ch))
        .last()
        .map(|(byte, _)| byte)?;
    Some(format!("{}{separator}{name}", rest.get(start..)?))
}

/// Whether the request's anchor fails only by its `occurrence`: the name
/// stands on the requested line, which the same resolution without the
/// `occurrence` finds. The resolver's error then states the whole fix (how
/// many occurrences the line has), and nothing about the name or the line
/// is left to locate.
pub(super) fn misses_only_by_occurrence(
    query: &LspSearchQuery,
    path: &str,
    source: Option<&str>,
) -> bool {
    let (Some(name), Some(source), Some(line)) = (
        lsp_search_query::symbol_name(query),
        source,
        lsp_search_query::anchor_line(query),
    ) else {
        return false;
    };
    lsp_search_query::occurrence(query).is_some_and(|occurrence| occurrence > 0)
        && resolve_symbol(path, source, name, Some(line), None)
            .is_ok_and(|resolved| resolved.line_offset == 0 && resolved.found_at_line == line)
}

/// Resolve `name` near `line_hint`. A member-qualified name (`this.ns`,
/// `a.b.c`, `Type::method`, `node->next`) anchors on its last member: the
/// server answers for the identifier under the cursor, and the qualifier's
/// first token names a different symbol. The qualified spelling is located
/// first so a repeated member on the line resolves inside that expression;
/// when it is not spelled contiguously the bare member is resolved instead.
fn resolve_symbol(
    path: &str,
    source: &str,
    name: &str,
    line_hint: Option<u32>,
    occurrence: Option<u32>,
) -> Result<LspResolvedSymbol, AnchorError> {
    let resolve = |symbol_name: &str| {
        resolve_position_in_file_content(
            path,
            source,
            &LspFuzzyPosition {
                symbol_name: symbol_name.to_owned(),
                line_hint,
                order_hint: occurrence,
            },
        )
        .map_err(|error| AnchorError::SymbolResolution(error.to_string()))
    };
    let name = impl_self_type(name).unwrap_or(name);
    let Some(member_start) = last_member_start(name) else {
        return resolve(name);
    };
    if let Ok(mut resolved) = resolve(name)
        && let Some(shift) = qualifier_width(&resolved, name, member_start)
    {
        resolved.position.character += shift;
        return Ok(resolved);
    }
    resolve(name.get(member_start..).unwrap_or(name))
}

/// The implementing type of a Rust impl block's name: `Trait for Type`
/// (an astSearch impl row), `impl<…> Trait for Type<…>` or `impl Type`
/// (rust-analyzer's document symbols). Generic arguments are dropped so the
/// type's identifier is the anchor, the one an inherent impl row names.
/// `None` for any other name (an identifier never holds a space).
fn impl_self_type(name: &str) -> Option<&str> {
    let self_type = match name.rfind(" for ") {
        Some(at) => name.get(at + " for ".len()..)?,
        None => {
            let rest = name.strip_prefix("impl")?;
            if !rest.starts_with([' ', '<']) {
                return None;
            }
            skip_generics(rest)
        }
    };
    let self_type = self_type.trim();
    let self_type = self_type.split('<').next().unwrap_or(self_type).trim();
    (!self_type.is_empty() && !self_type.contains(char::is_whitespace)).then_some(self_type)
}

/// `text` after a leading `<…>` generic list (balanced), trimmed.
fn skip_generics(text: &str) -> &str {
    let text = text.trim_start();
    if !text.starts_with('<') {
        return text;
    }
    let mut depth = 0_usize;
    for (at, ch) in text.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return text.get(at + 1..).unwrap_or_default().trim_start();
                }
            }
            _ => {}
        }
    }
    text
}

/// Byte offset of the last member of a qualified name, when `name` has a
/// non-empty qualifier and ends in an identifier after `.`, `::`, or `->`.
fn last_member_start(name: &str) -> Option<usize> {
    let start = ["::", "->", "."]
        .iter()
        .filter_map(|separator| name.rfind(separator).map(|at| at + separator.len()))
        .max()?;
    let member = name.get(start..)?;
    let identifier = member.strip_prefix('#').unwrap_or(member);
    let is_identifier =
        !identifier.is_empty() && identifier.chars().all(octocode_engine::text::is_ident_char);
    let qualifier = name.get(..start)?.trim_end_matches(['.', ':', '-', '>']);
    (is_identifier && !qualifier.is_empty()).then_some(start)
}

/// UTF-16 width of the qualifier when the resolved line spells `name` at the
/// resolved column; `None` when the hit is not the qualified expression.
fn qualifier_width(resolved: &LspResolvedSymbol, name: &str, member_start: usize) -> Option<u32> {
    let column = resolved.position.character as usize;
    let line: Vec<u16> = resolved.line_content.encode_utf16().collect();
    let spelled: Vec<u16> = name.encode_utf16().collect();
    let prefix = name.get(..member_start)?;
    line.get(column..)?
        .starts_with(&spelled)
        .then(|| octocode_engine::num::saturating_u32(prefix.encode_utf16().count()))
}

#[cfg(test)]
mod tests;
