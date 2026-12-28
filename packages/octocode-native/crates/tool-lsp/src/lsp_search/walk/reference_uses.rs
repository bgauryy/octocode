//! What the symbol's references add to its callers. A call hierarchy leaves
//! out calls a server answers under another name (a renaming import, see
//! [`recover_aliases`]) or outside any function, and every use that is no
//! call: a callback passed by name, a table entry. The calls join the walk;
//! the other uses are named on the row, with the `references` request that
//! lists them.

use super::own_calls::OwnCalls;
use crate::lsp_search::anchor::Position;
use crate::lsp_search::call_sites::callers_in_file;
use crate::lsp_search::failure::{LspFailure, quoted_paths};
use crate::lsp_search::locations::RECOVERED_ALIAS;
use crate::lsp_search::recovery::{
    AliasRecovery, AliasSearch, BuildRecovery, get_locations, recover_aliases, recover_other_builds,
};
use crate::lsp_search::render::uri_to_path;
use crate::lsp_search::roles::assign_roles;
use crate::lsp_search::scope::Scope;
use crate::lsp_search::source::SourceCache;
use crate::lsp_search::through::{Site, raw_site};
use crate::lsp_search::{LspSearchQuery, cancellable, lsp_search_query, test_scope};
use octocode_lsp::client::{LocationRequest, NativeLspClient, SnippetReadPolicy};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// The files a row names of the uses that are no call; the related request
/// lists every one.
const NAMED_FILES: usize = 5;

/// The call sites an answer lists, by file. A server may give a call's
/// whole extent: a reference inside one is that call's name.
#[derive(Default)]
pub(super) struct ListedCalls(HashMap<String, Vec<CallRange>>);

/// The zero-based `(line, character)` start and end of a call site.
type CallRange = ((u32, u32), (u32, u32));

impl ListedCalls {
    /// Add the raw LSP `range` of a call in the file `uri` names.
    pub(super) fn add(&mut self, uri: &str, range: &Value) {
        let Some(site) = raw_site(uri, range) else {
            return;
        };
        let end = |field: &str| {
            range
                .pointer(&format!("/end/{field}"))
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
        };
        let start = (site.line, site.character);
        let end = end("line").zip(end("character")).unwrap_or(start);
        self.0.entry(site.path).or_default().push((start, end));
    }

    /// Add a site known by its start alone.
    pub(super) fn add_start(&mut self, site: Site) {
        let start = (site.line, site.character);
        self.0.entry(site.path).or_default().push((start, start));
    }

    fn holds(&self, site: &Site) -> bool {
        let at = (site.line, site.character);
        self.0.get(&site.path).is_some_and(|calls| {
            calls
                .iter()
                .any(|(start, end)| *start == at || (*start < at && at < *end))
        })
    }
}

/// What the references of one anchor add to its callers.
#[derive(Default)]
pub(super) struct ReferenceUses {
    /// Incoming calls (`{from, fromRanges}`) the call hierarchy left out.
    pub(super) calls: Vec<Value>,
    /// The sites of `calls`, each with its label.
    pub(super) recovered: Vec<(Site, &'static str)>,
    /// The uses that are no call.
    pub(super) values: Vec<Site>,
    /// What alias recovery left unchecked.
    aliases: AliasRecovery,
    /// What the files outside the server's build left unchecked.
    other_builds: BuildRecovery,
}

/// The request whose references are read.
pub(super) struct ReferenceRead<'a> {
    pub(super) query: &'a LspSearchQuery,
    pub(super) scope: &'a Scope,
    pub(super) anchor: Position<'a>,
    pub(super) snippet_policy: &'a SnippetReadPolicy,
    /// Whether a call the hierarchy left out is this walk's to add: not
    /// where importer recovery lists each importer's calls in its own
    /// window.
    pub(super) adds_calls: bool,
}

impl ReferenceUses {
    /// Read the anchor's references less the call sites already `listed`.
    /// A server that has no references to give adds nothing; only
    /// cancellation fails.
    pub(super) async fn read(
        client: &NativeLspClient,
        own: &OwnCalls<'_>,
        sources: &mut SourceCache<'_>,
        cancel: &dyn CancellationCheck,
        request: ReferenceRead<'_>,
        listed: &ListedCalls,
    ) -> Result<Self, LspFailure> {
        let ReferenceRead {
            query,
            scope,
            anchor,
            snippet_policy,
            adds_calls,
        } = request;
        if !client.has_capability("referencesProvider".to_owned()) {
            return Ok(Self::default());
        }
        let mut found = match get_locations(
            client,
            snippet_policy,
            cancel,
            LocationRequest::References {
                include_declaration: false,
            },
            anchor.path,
            anchor.line,
            anchor.character,
        )
        .await
        {
            Ok(found) => found,
            Err(failure) if failure.is_cancelled() => return Err(failure),
            Err(_) => return Ok(Self::default()),
        };
        let mut other_builds = recover_other_builds(
            client,
            sources,
            snippet_policy,
            cancel,
            AliasSearch {
                symbol: lsp_search_query::symbol_name(query),
                include_declaration: false,
                anchor,
                provider: &found,
                scope,
            },
        )
        .await?;
        found.append(&mut other_builds.snippets);
        let aliases = recover_aliases(
            client,
            sources,
            snippet_policy,
            cancel,
            AliasSearch {
                symbol: lsp_search_query::symbol_name(query),
                include_declaration: false,
                anchor,
                provider: &found,
                scope,
            },
        )
        .await?;
        let under_alias = aliases
            .snippets
            .iter()
            .map(|snippet| Site {
                path: crate::lsp_search::scope::canonical_uri(&snippet.uri),
                line: snippet.range.start.line,
                character: snippet.range.start.character,
            })
            .collect::<HashSet<_>>();
        let site_of = |row: &Value| raw_site(row["uri"].as_str()?, &row["range"]);
        let mut rows = found
            .iter()
            .chain(&aliases.snippets)
            .filter_map(|snippet| serde_json::to_value(snippet).ok())
            .filter(|row| site_of(row).is_some_and(|site| !listed.holds(&site)))
            .collect::<Vec<_>>();
        test_scope::retain_locations(query, sources.policy(), &mut rows);
        assign_roles(&mut rows, sources, cancel, Some(client)).await?;
        let mut uses = Self {
            aliases,
            other_builds,
            ..Self::default()
        };
        let mut calls = BTreeMap::<String, Vec<Value>>::new();
        let mut values = Vec::new();
        for row in rows {
            let Some(uri) = row["uri"].as_str().map(str::to_owned) else {
                continue;
            };
            match row["role"].as_str() {
                Some("call") if adds_calls => calls.entry(uri).or_default().push(row),
                Some("reference") => values.push(row),
                _ => {}
            }
        }
        for (uri, sites) in calls {
            let path = uri_to_path(&uri);
            let Some(source) = sources.get(&path).await else {
                continue;
            };
            // Opening helps the server outline the file. Still ask for callers
            // if the server declined the open, but propagate cancellation.
            let _ =
                cancellable(cancel, client.open_document(path.clone(), &source.content)).await?;
            let ranges = sites.into_iter().map(|mut row| row["range"].take());
            let found = callers_in_file(client, cancel, &path, &uri, ranges.collect()).await?;
            uses.calls.extend(
                found
                    .into_iter()
                    .map(|(node, site)| json!({"from": node, "fromRanges": [site]})),
            );
        }
        uses.calls = own.own(&Value::Null, uses.calls).await?;
        for call in &uses.calls {
            let uri = call["from"]["uri"].as_str().unwrap_or_default();
            for site in call["fromRanges"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|range| raw_site(uri, range))
            {
                let label = if under_alias.contains(&site) {
                    RECOVERED_ALIAS
                } else {
                    super::importer_recovery::RECOVERED_FROM_REFERENCES
                };
                uses.recovered.push((site, label));
            }
        }
        // A value use of another method's is no more the anchor's than its
        // call is.
        let values = values
            .into_iter()
            .map(|row| json!({"from": {"uri": row["uri"]}, "fromRanges": [row["range"]]}))
            .collect();
        let values = own.own(&Value::Null, values).await?;
        uses.values = written_values(sources, cancel, &values).await?;
        Ok(uses)
    }

    /// Mark `row` partial for the uses that were not checked.
    pub(super) fn disclose(
        &self,
        row: &mut Value,
        query: &LspSearchQuery,
        scope: &Scope,
        paths: &PathPolicy,
    ) {
        self.aliases.disclose(row, query, scope, paths);
        let symbol = lsp_search_query::symbol_name(query);
        self.other_builds.disclose(row, symbol, scope, paths);
    }

    /// Label each caller `item` (a public `{from, fromRanges}` row) whose
    /// every site the call hierarchy left out.
    pub(super) fn label(&self, items: &mut [Value]) {
        for item in items.iter_mut().filter(|item| item["source"].is_null()) {
            let Some(path) = item.pointer("/from/path").and_then(Value::as_str) else {
                continue;
            };
            let path = crate::lsp_search::scope::canonical(path);
            let labels = item["fromRanges"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|range| {
                    let at = |field: &str| {
                        range[field]
                            .as_u64()
                            .and_then(|value| value.checked_sub(1))
                            .and_then(|value| u32::try_from(value).ok())
                    };
                    let (line, character) = (at("line")?, at("column")?);
                    self.recovered
                        .iter()
                        .find(|(site, _)| {
                            site.line == line && site.character == character && site.path == path
                        })
                        .map(|(_, label)| *label)
                })
                .collect::<Option<BTreeSet<_>>>();
            if let Some(label) = labels.and_then(|labels| labels.into_iter().next()) {
                item["source"] = json!(label);
            }
        }
    }
}

/// Of `uses` (`{from, fromRanges}`, the file and one site), the sites that
/// use the symbol in code: not a mention in a comment, and not the file's
/// own export of the name, whose importers are the answer's to list.
async fn written_values(
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    uses: &[Value],
) -> Result<Vec<Site>, LspFailure> {
    let mut by_file = BTreeMap::<String, BTreeSet<(u32, u32)>>::new();
    for call in uses {
        let uri = call["from"]["uri"].as_str().unwrap_or_default();
        for site in call["fromRanges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|range| raw_site(uri, range))
        {
            by_file
                .entry(site.path)
                .or_default()
                .insert((site.line, site.character));
        }
    }
    let mut written = Vec::new();
    for (path, sites) in by_file {
        let Some(source) = sources.get(&path).await else {
            continue;
        };
        let (file, text) = (path.clone(), Arc::clone(&source));
        let kept = crate::lsp_search::blocking_cancellable(cancel, move |_| {
            uses_in_code(&file, &text.content, sites)
        })
        .await?
        .unwrap_or_default();
        written.extend(kept.into_iter().map(|(line, character)| Site {
            path: path.clone(),
            line,
            character,
        }));
    }
    Ok(written)
}

/// [`written_values`] of one file's `sites`.
fn uses_in_code(file: &str, content: &str, sites: BTreeSet<(u32, u32)>) -> Vec<(u32, u32)> {
    let document = octocode_tools_shared::declarations::file_document(content, file);
    let lines = content.lines().collect::<Vec<_>>();
    let mut in_code = HashMap::<String, Option<HashSet<(u32, u32)>>>::new();
    sites
        .into_iter()
        .filter(|(line, character)| {
            let units = lines
                .get(*line as usize)
                .unwrap_or(&"")
                .encode_utf16()
                .skip(*character as usize)
                .collect::<Vec<_>>();
            let name = String::from_utf16_lossy(&units)
                .chars()
                .take_while(|c| octocode_engine::text::is_ident_char(*c))
                .collect::<String>();
            let exported = document.as_ref().is_some_and(|document| {
                document.exports.iter().any(|export| {
                    export.line == line + 1
                        && export.local_name.as_ref().unwrap_or(&export.name) == &name
                })
            });
            let code = in_code.entry(name).or_insert_with_key(|name| {
                octocode_lsp::resolver::code_occurrences(file, content, name).map(|found| {
                    found
                        .ranges()
                        .iter()
                        .map(|range| (range.start.line, range.start.character))
                        .collect()
                })
            });
            !exported
                && code
                    .as_ref()
                    .is_none_or(|code| code.contains(&(*line, *character)))
        })
        .collect()
}

/// Name on `row` the uses that are no call (`values`), with the
/// `references` request that lists them.
pub(super) fn disclose_values(
    row: &mut Value,
    query: &LspSearchQuery,
    values: &[Site],
    paths: &PathPolicy,
) {
    let Some(name) = lsp_search_query::symbol_name(query) else {
        return;
    };
    let mut by_file = BTreeMap::<&str, BTreeSet<u32>>::new();
    for site in values {
        by_file.entry(&site.path).or_default().insert(site.line + 1);
    }
    if by_file.is_empty() {
        return;
    }
    let files = by_file
        .keys()
        .map(|file| (*file).to_owned())
        .collect::<Vec<_>>();
    let named = quoted_paths(paths, &files)
        .iter()
        .zip(by_file.values())
        .take(NAMED_FILES)
        .map(|(file, lines)| {
            let lines = lines.iter().map(u32::to_string).collect::<Vec<_>>();
            format!("{file}:{}", lines.join(","))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let more = files.len().saturating_sub(NAMED_FILES);
    let more = if more > 0 {
        format!(
            " and {}",
            octocode_engine::text::counted(more as u64, "more file", "more files")
        )
    } else {
        String::new()
    };
    octocode_runtime_base::response::paging::push_warnings(
        row,
        [format!(
            "`{name}` is also used without a call (passed, stored or re-bound) at {named}{more}: callers lists calls only; the related references call lists every use."
        )],
    );
    if let Ok(related) = lsp_search_query::edited(
        query,
        &json!({
            "operation": "references",
            "depth": null,
            "page": null,
            "snapshot": null,
            "importerPage": null,
        }),
    ) {
        octocode_runtime_base::response::result::attach_related(
            row,
            octocode_runtime_base::response::result::Continuation::related_query(related).build(),
        );
    }
}
