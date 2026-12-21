//! Alias-aware reference recovery, driven by the server's answer. A
//! reference that is the imported name of a renaming import (`import { x as
//! y }`, `use a::x as y`, `from a import x as y`) names an alias whose uses
//! the server may not have listed. The answer is the only input: its own
//! reference proves the import binds the symbol, so the work is bounded by
//! the renaming imports it reaches.
//!
//! - The answer lists the alias binding itself: the server followed the
//!   rename (typescript-language-server), and nothing is recovered.
//! - Otherwise the server is asked for references at the binding, and the
//!   sites beyond the answer are recovered (pyright).
//! - A server that answers the binding with the imported symbol's own
//!   references (rust-analyzer) adds nothing; then each spelling of the
//!   local name is verified by its definition chain, as importer recovery
//!   verifies candidates: in that file, and in every file of the scope that
//!   can name it (a re-export's importers, a renamed one's own renames).
//!
//! Checking ends halfway to the call's deadline. An alias not followed to
//! its end is named, with a text search of its name.
use super::*;
use crate::lsp_search::importers;
use crate::lsp_search::scope::Scope;
use octocode_runtime_base::response::paging::PartialReason;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::uses::{Checked, Checker, Spellings, lead};

/// The references request [`recover_aliases`] extends: the anchor's
/// `symbol`, whether declarations count, the references the server
/// (`provider`) already reported, and the `scope` an alias other files can
/// reach is looked for in.
pub(in super::super) struct AliasSearch<'a> {
    pub(in super::super) symbol: Option<&'a str>,
    pub(in super::super) include_declaration: bool,
    pub(in super::super) anchor: Position<'a>,
    pub(in super::super) provider: &'a [LspCodeSnippet],
    pub(in super::super) scope: &'a Scope,
}

/// One renaming import the answer reached: its file, the local name, and
/// the zero-based start of the local binding.
pub(super) struct Alias {
    pub(super) file: String,
    pub(super) local: String,
    pub(super) line: u32,
    pub(super) character: u32,
}

/// References through the renaming imports the answer reaches that the
/// server did not list (see the module notes). Failed requests are
/// recorded, each one an alias left unchecked; cancellation ends the
/// request.
pub(in super::super) async fn recover_aliases(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    snippet_policy: &SnippetReadPolicy,
    cancel: &dyn CancellationCheck,
    search: AliasSearch<'_>,
) -> Result<AliasRecovery, LspFailure> {
    let AliasSearch {
        symbol,
        include_declaration,
        anchor,
        provider,
        scope,
    } = search;
    let Some(symbol) = symbol else {
        return Ok(AliasRecovery::default());
    };
    let until = octocode_runtime_base::execution::cancel::halfway(cancel);
    let spent = || until.is_some_and(|until| std::time::Instant::now() >= until);
    let mut pending = VecDeque::from(renaming_imports(sources, cancel, provider, symbol).await?);
    let listed = provider.iter().map(site).collect::<HashSet<_>>();
    let mut seen = provider
        .iter()
        .map(snippet_identity)
        .collect::<HashSet<_>>();
    let mut recovery = AliasRecovery::default();
    // The anchor's declaration, asked once and only when a server leaves an
    // alias's uses out of both answers.
    let mut declaration = None;
    let mut followed = HashSet::new();
    // The names whose spellings in other files are checked.
    let mut searched = HashSet::new();
    while let Some(alias) = pending.pop_front() {
        let binding = (alias.file.clone(), alias.line, alias.character);
        if listed.contains(&binding) || !followed.insert(binding) {
            continue;
        }
        if spent() {
            recovery.unfollowed.insert(alias.local);
            continue;
        }
        let answer = match get_locations(
            client,
            snippet_policy,
            cancel,
            LocationRequest::References {
                include_declaration,
            },
            &alias.file,
            alias.line,
            alias.character,
        )
        .await
        {
            Ok(answer) => answer,
            Err(failure) => {
                recovery.failures.record(failure)?;
                continue;
            }
        };
        let extra = answer
            .into_iter()
            .filter(|snippet| seen.insert(snippet_identity(snippet)))
            .collect::<Vec<_>>();
        if !extra.is_empty() {
            recovery.snippets.extend(extra);
            continue;
        }
        if declaration.is_none() {
            declaration = Some(
                importers::identities(
                    client,
                    sources,
                    snippet_policy,
                    cancel,
                    anchor.path,
                    anchor.line,
                    anchor.character,
                )
                .await?
                .filter(|found| !found.is_empty()),
            );
        }
        let Some(Some(declared)) = &declaration else {
            recovery.failures.record(LspFailure::unestablished(format!(
                "the anchor's declaration did not resolve, so the uses of alias {} in {} are unverified",
                alias.local, alias.file
            )))?;
            continue;
        };
        let checker = Checker {
            client,
            snippet_policy,
            cancel,
            declared,
            until,
        };
        let own = super::super::scope::canonical(&alias.file);
        // The importing file first, then, once per name, every other file
        // that spells it.
        let mut asked = vec![(alias.file.clone(), Spellings::Bound)];
        if searched.insert(alias.local.clone()) {
            match scope
                .files_spelling(&alias.local, sources.policy(), cancel)
                .await?
            {
                Some(spelling) => asked.extend(
                    spelling
                        .into_iter()
                        .filter(|file| *file != own)
                        .map(|file| (file, Spellings::Reachable)),
                ),
                None => {
                    recovery.unfollowed.insert(alias.local.clone());
                }
            }
        }
        for (file, spellings) in asked {
            let Some(Checked {
                uses,
                renamed,
                unplaced,
            }) = checker
                .uses(sources, (&file, &alias.local), spellings)
                .await?
            else {
                recovery.unfollowed.insert(alias.local.clone());
                break;
            };
            if unplaced {
                recovery
                    .unplaced
                    .entry(alias.local.clone())
                    .or_default()
                    .insert(file);
            }
            recovery.snippets.extend(
                uses.into_iter()
                    .filter(|snippet| seen.insert(snippet_identity(snippet))),
            );
            pending.extend(renamed);
        }
    }
    Ok(recovery)
}

/// What alias recovery found, and what it left unchecked.
#[derive(Debug, Default)]
pub(in super::super) struct AliasRecovery {
    pub(in super::super) snippets: Vec<LspCodeSnippet>,
    /// The server requests that failed, each one an alias left unchecked.
    failures: RequestFailures,
    /// Aliases not followed to their end: the time ran out, or the text
    /// scan for their files failed.
    unfollowed: BTreeSet<String>,
    /// Files with a spelling of the alias the server could not place.
    unplaced: BTreeMap<String, BTreeSet<String>>,
}

impl AliasRecovery {
    /// Mark `row` partial for what was left unchecked, each alias led to by
    /// a text search of its own name: the files where the server could not
    /// place it, or the scope.
    pub(in super::super) fn disclose(
        &self,
        row: &mut Value,
        query: &crate::lsp_search::LspSearchQuery,
        scope: &Scope,
        paths: &octocode_runtime_base::policy::path::PathPolicy,
    ) {
        use super::super::failure::{ALIAS_RECOVERY_FAILED, quoted_paths, text_search_lead};
        self.failures
            .disclose(row, query, ALIAS_RECOVERY_FAILED, "Alias recovery");
        for alias in &self.unfollowed {
            lead(
                row,
                ALIAS_RECOVERY_FAILED,
                format!(
                    "Uses of this symbol under the imported name `{alias}` were not all checked; the related text search of `{alias}` finds them."
                ),
                text_search_lead(alias, &scope.root, &scope.include, None),
            );
        }
        for (alias, files) in &self.unplaced {
            if self.unfollowed.contains(alias) {
                continue;
            }
            let files = files.iter().cloned().collect::<Vec<_>>();
            lead(
                row,
                PartialReason::ServerUnanswered,
                format!(
                    "The server did not say what `{alias}`, an imported name of this symbol, is at each spelling in {}: a use there may be missing. The related text search of `{alias}` reads them.",
                    quoted_paths(paths, &files).join(", ")
                ),
                text_search_lead(alias, &scope.root, &scope.include, Some(&files)),
            );
        }
    }
}

/// A location's file (as the answer names it) and zero-based start.
pub(super) fn site(snippet: &LspCodeSnippet) -> (String, u32, u32) {
    (
        uri_to_path(&snippet.uri),
        snippet.range.start.line,
        snippet.range.start.character,
    )
}

/// The renaming imports whose imported name is one of the answer's sites,
/// from each answered file's digest-cached declarations parse; only a site
/// whose text spells a rename ([`may_rename`]) has its file parsed.
async fn renaming_imports(
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    provider: &[LspCodeSnippet],
    symbol: &str,
) -> Result<Vec<Alias>, LspFailure> {
    let mut by_file = BTreeMap::<String, Vec<(u32, u32)>>::new();
    for snippet in provider
        .iter()
        .filter(|snippet| may_rename(&snippet.content, symbol))
    {
        let (file, line, character) = site(snippet);
        by_file.entry(file).or_default().push((line, character));
    }
    let mut aliases = Vec::new();
    for (file, sites) in by_file {
        cancel.check().map_err(LspFailure::cancelled)?;
        let Some(source) = sources.get(&file).await else {
            continue;
        };
        let (path, symbol) = (file.clone(), symbol.to_owned());
        let found = super::super::blocking_cancellable(cancel, move |_| {
            octocode_tools_shared::declarations::file_document(&source.content, &path)
                .map(|document| aliasing_imports(&document, &symbol, &sites))
                .unwrap_or_default()
        })
        .await?
        .unwrap_or_default();
        aliases.extend(found.into_iter().map(|(local, line, character)| Alias {
            file: file.clone(),
            local,
            line,
            character,
        }));
    }
    Ok(aliases)
}

/// Whether `source` spells a rename of `symbol`: the word followed by `as`
/// (`import { f as g }`, `use a::f as g`) or by one `:` (`const { f: g }`).
/// Files without one cannot hold an aliasing import, so they are not parsed.
pub(in super::super) fn may_rename(source: &str, symbol: &str) -> bool {
    if symbol.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(offset) = source.get(from..).and_then(|tail| tail.find(symbol)) {
        let start = from + offset;
        let end = start + symbol.len();
        from = end;
        if !octocode_engine::text::is_whole_word(source.as_bytes(), start, end) {
            continue;
        }
        let rest = source.get(end..).unwrap_or_default().trim_start();
        let renamed = rest
            .strip_prefix("as")
            .is_some_and(|after| after.starts_with(char::is_whitespace))
            || (rest.starts_with(':') && !rest.starts_with("::"));
        if renamed {
            return true;
        }
    }
    false
}

/// The renaming imports of `symbol` in `document` (a file's digest-cached
/// declarations parse) whose imported name starts at one of `sites` (the
/// answer's zero-based starts in that file): each local name with the
/// zero-based start of its binding.
pub(super) fn aliasing_imports(
    document: &octocode_engine::graph::GraphFactsDocument,
    symbol: &str,
    sites: &[(u32, u32)],
) -> Vec<(String, u32, u32)> {
    document
        .imports
        .iter()
        .filter_map(|import| {
            let local = import.local_name.as_deref()?;
            if import.imported_name.as_deref() != Some(symbol) || local == symbol {
                return None;
            }
            // A parse without the imported name's range names its line.
            let reported = match &import.imported_range {
                Some(range) => sites.contains(&(range.start.line, range.start.character)),
                None => sites
                    .iter()
                    .any(|(line, _)| line.saturating_add(1) == import.line),
            };
            let start = &import.local_range.as_ref()?.start;
            reported.then(|| (local.to_owned(), start.line, start.character))
        })
        .collect()
}

#[cfg(test)]
mod tests;
