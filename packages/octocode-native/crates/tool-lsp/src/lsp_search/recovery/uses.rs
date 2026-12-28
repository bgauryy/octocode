//! Checks what each spelling of a name in a file names: the symbol, when its
//! definition chain reaches the symbol's declaration. For the spellings a
//! server's answer leaves out, as an imported name it answers as the symbol
//! itself ([`super::aliases`]) or a file outside its build
//! ([`super::builds`]).
use super::aliases::{Alias, aliasing_imports, site};
use super::*;
use crate::lsp_search::importers::{self, Binding};
use octocode_engine::graph::GraphFactsDocument;
use octocode_lsp::types::{LspExactPosition, LspRange};
use octocode_runtime_base::response::paging::PartialReason;
use serde_json::Value;
use std::sync::Arc;

/// Which spellings of a name in a file are checked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Spellings {
    /// Every one in code: the file, which the server has open, binds the name.
    Bound,
    /// Every one in code: the file may use the declaration's own name.
    Declared,
    /// Those that can name an import of another file ([`reachable`]).
    Reachable,
}

/// What checks the spellings of a name.
pub(super) struct Checker<'a> {
    pub(super) client: &'a NativeLspClient,
    pub(super) snippet_policy: &'a SnippetReadPolicy,
    pub(super) cancel: &'a dyn CancellationCheck,
    /// The symbol's declaration, by its definition chain's identities.
    pub(super) declared: &'a HashSet<String>,
    /// When checking ends, for a call with a deadline.
    pub(super) until: Option<std::time::Instant>,
}

/// What one file's spellings of a name are.
#[derive(Default)]
pub(super) struct Checked {
    /// Uses of the symbol, in file order.
    pub(super) uses: Vec<LspCodeSnippet>,
    /// The imports among them that rename the name again.
    pub(super) renamed: Vec<Alias>,
    /// A spelling that can name the symbol was not placed by the server.
    pub(super) unplaced: bool,
}

impl Checker<'_> {
    /// Whether no time is left to check with.
    pub(super) fn spent(&self) -> bool {
        self.until
            .is_some_and(|until| std::time::Instant::now() >= until)
    }

    /// The uses of `name` in `file` ([`Checked`]), of its `spellings`. A file
    /// without one asks the server nothing. `None` when the time ran out
    /// first.
    pub(super) async fn uses(
        &self,
        sources: &mut SourceCache<'_>,
        (file, name): (&str, &str),
        spellings: Spellings,
    ) -> Result<Option<Checked>, LspFailure> {
        let Some(source) = sources.get(file).await else {
            return Ok(Some(Checked {
                unplaced: spellings != Spellings::Reachable,
                ..Checked::default()
            }));
        };
        let (text, path, word) = (Arc::clone(&source), file.to_owned(), name.to_owned());
        let Some((sites, document)) =
            crate::lsp_search::blocking_cancellable(self.cancel, move |_| {
                let document =
                    octocode_tools_shared::declarations::file_document(&text.content, &path);
                let sites = spelled(&path, &text.content, &word);
                let sites = match &document {
                    _ if spellings != Spellings::Reachable => {
                        sites.into_iter().map(|at| (at, true)).collect()
                    }
                    Some(document) => reachable(document, (&path, &text.content), &word, sites),
                    None => Vec::new(),
                };
                (sites, document)
            })
            .await?
        else {
            return Ok(None);
        };
        let mut checked = Checked::default();
        if sites.is_empty() {
            return Ok(Some(checked));
        }
        if spellings != Spellings::Bound {
            // The server answers at a position of a document it has open.
            let opened = crate::lsp_search::cancellable(
                self.cancel,
                self.client.open_document(file.to_owned(), &source.content),
            )
            .await?;
            if opened.is_err() {
                checked.unplaced = true;
                return Ok(Some(checked));
            }
        }
        let Ok(uri) = octocode_lsp::uri::path_to_uri(file) else {
            return Ok(Some(checked));
        };
        let missing = crate::lsp_search::import_stop::proven_missing(sources.policy());
        let width = u32::try_from(name.encode_utf16().count()).unwrap_or(u32::MAX);
        for ((line, character), names_it) in sites {
            if self.spent() {
                return Ok(None);
            }
            let resolved = importers::identities(
                self.client,
                sources,
                self.snippet_policy,
                self.cancel,
                file,
                line,
                character,
            )
            .await?;
            // The server can accept an open outside its active build yet
            // return no definitions. That leaves the spelling unverified.
            let binding =
                resolved
                    .filter(|ids| !ids.is_empty())
                    .map_or(Binding::Undecided, |resolved| {
                        importers::binding(
                            &resolved,
                            file,
                            self.declared,
                            &source.content,
                            &missing,
                        )
                    });
            match binding {
                Binding::Anchor => {}
                Binding::Other => continue,
                Binding::Undecided => {
                    checked.unplaced |= names_it;
                    continue;
                }
            }
            let at = |character| LspExactPosition { line, character };
            checked.uses.push(LspCodeSnippet {
                uri: uri.clone(),
                range: LspRange {
                    start: at(character),
                    end: at(character.saturating_add(width)),
                },
                content: source
                    .content
                    .lines()
                    .nth(line as usize)
                    .unwrap_or_default()
                    .to_owned(),
                symbol_kind: None,
                display_range: None,
            });
        }
        if let Some(document) = document {
            let starts = checked.uses.iter().map(site).collect::<Vec<_>>();
            let starts = starts
                .into_iter()
                .map(|(_, line, character)| (line, character))
                .collect::<Vec<_>>();
            checked.renamed = aliasing_imports(&document, name, &starts)
                .into_iter()
                .map(|(local, line, character)| Alias {
                    file: file.to_owned(),
                    local,
                    line,
                    character,
                })
                .collect();
        }
        Ok(Some(checked))
    }
}

/// The zero-based `(line, character)` of each spelling of `name` in code,
/// or anywhere in a file no grammar reads.
fn spelled(file: &str, content: &str, name: &str) -> Vec<(u32, u32)> {
    octocode_lsp::resolver::code_occurrences(file, content, name).map_or_else(
        || {
            importers::occurrences(content, name)
                .into_iter()
                .map(|(line, character, _)| (line, character))
                .collect()
        },
        |found| {
            found
                .ranges()
                .iter()
                .map(|range| (range.start.line, range.start.character))
                .collect()
        },
    )
}

/// Of the `sites` of `name` in a file that does not bind the alias, those
/// that can name it: every one when the file imports the name or every name
/// of a module, else the ones written behind a path (`module::name`,
/// `module.name`), each with whether it names an import rather than maybe
/// a member of a value (`value.name`). In a language whose paths are
/// written `::`, a name behind a dot is always such a member.
fn reachable(
    document: &GraphFactsDocument,
    (file, content): (&str, &str),
    name: &str,
    sites: Vec<(u32, u32)>,
) -> Vec<((u32, u32), bool)> {
    let imported = document.imports.iter().any(|import| {
        let named = |found: &Option<String>| found.as_deref() == Some(name);
        named(&import.imported_name)
            || named(&import.local_name)
            || (import.imported_name.as_deref() == Some("*")
                && import.local_name.as_deref() == Some("*"))
    });
    let colon_paths = octocode_lsp::config::detect_language_id(file)
        .is_some_and(|id| id == "rust" || octocode_lsp::family::is_c_family(Some(&id)));
    let lines = content.lines().collect::<Vec<_>>();
    sites
        .into_iter()
        .filter_map(|(line, character)| {
            let before = lines
                .get(line as usize)
                .unwrap_or(&"")
                .encode_utf16()
                .take(character as usize)
                .collect::<Vec<_>>();
            let before = String::from_utf16_lossy(&before);
            let before = before.trim_end();
            let member = before.ends_with('.') && !before.ends_with("..");
            let reached = if member {
                !colon_paths
            } else {
                imported || before.ends_with("::")
            };
            reached.then_some(((line, character), !member))
        })
        .collect()
}

/// Mark `row` partial with `warning` and the text search that covers it.
pub(super) fn lead(
    row: &mut Value,
    reason: PartialReason,
    warning: String,
    search: Option<octocode_runtime_base::response::result::Continuation>,
) {
    octocode_runtime_base::response::paging::mark_partial(row, reason, &[warning]);
    if let Some(search) = search {
        octocode_runtime_base::response::result::attach_related(row, search.required().build());
    }
}
