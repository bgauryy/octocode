//! One hierarchy request: roots prepared at the anchor, the walk per direction,
//! and the page row with its disclosures.

use super::Expansion;
use super::bfs::Walk;
use super::caller_names::{FileFacts, name_module_callers};
use super::compact::{CALLER_PATH, call_items_page, compact_calls, state_call_end_lines};
use super::importer_recovery::{ImporterRecovery, IncomingRecovery};
use super::nodes::NodeKeys;
use super::outcome::{
    builtin_lib_names, expansion_outcome, mark_partial_expansion, mark_truncation, withheld_names,
};
use super::own_calls::OwnCalls;
use super::public::public_edge;
use super::reference_uses::{ListedCalls, ReferenceRead, ReferenceUses, disclose_values};
use crate::lsp_search::anchor::Position;
use crate::lsp_search::failure::{IMPORTER_REQUEST_FAILED, LspFailure, RequestFailures};
use crate::lsp_search::importers::Importers;
use crate::lsp_search::locations::snapshot_changed;
use crate::lsp_search::render::{items, symbol_kind_name, uri_to_path};
use crate::lsp_search::scope::Scope;
use crate::lsp_search::source::{PathGate, SourceCache};
use crate::lsp_search::test_scope::{self, ScopeLeft};
use crate::lsp_search::{LspSearchQuery, Op, cancellable, lsp_search_query};
use octocode_engine::symbol_kind;
use octocode_lsp::client::{NativeLspClient, SnippetReadPolicy};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use serde_json::{Value, json};
use std::collections::HashSet;

/// LSP `SymbolKind`s of a type: class, enum, interface, struct.
const TYPE_KINDS: [u64; 4] = [
    symbol_kind::CLASS as u64,
    symbol_kind::ENUM as u64,
    symbol_kind::INTERFACE as u64,
    symbol_kind::STRUCT as u64,
];

/// The label of `callers` on a type: a call hierarchy has no calls into a
/// type, so a server answers with the symbols that use it (construct it,
/// hold or extend it). `None` for any other operation or anchor.
pub(in crate::lsp_search) fn class_uses_warning(
    operation: &str,
    roots: &[Value],
) -> Option<String> {
    if operation != "callers" {
        return None;
    }
    let kind = roots.iter().find_map(|root| {
        let code = root.get("kind")?.as_u64()?;
        TYPE_KINDS
            .contains(&code)
            .then(|| symbol_kind_name(root.get("kind")))
    })?;
    Some(format!(
        "The anchor is {}: callers lists its uses (symbols that construct, hold or extend it), not calls; each row's `kind` and `detail` name the user.",
        crate::lsp_search::render::with_article(&kind)
    ))
}

/// The walk's authorized, deduplicated roots, prepared at the anchor, and
/// the directions to expand.
async fn hierarchy_roots(
    client: &NativeLspClient,
    query: &LspSearchQuery,
    paths: &PathPolicy,
    Position {
        path,
        line,
        character,
    }: Position<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<(Vec<Value>, &'static [Expansion]), LspFailure> {
    let (prepared, expansions): (std::sync::Arc<Value>, &[Expansion]) =
        match lsp_search_query::op(query) {
            Op::Callers | Op::Callees => (
                cancellable(
                    cancel,
                    client.prepare_call_hierarchy(path.to_owned(), line, character),
                )
                .await??,
                if lsp_search_query::op(query) == Op::Callers {
                    &[Expansion::IncomingCalls]
                } else {
                    &[Expansion::OutgoingCalls]
                },
            ),
            _ => (
                cancellable(
                    cancel,
                    client.prepare_type_hierarchy(path.to_owned(), line, character),
                )
                .await??,
                if lsp_search_query::op(query) == Op::Supertypes {
                    &[Expansion::Supertypes]
                } else {
                    &[Expansion::Subtypes]
                },
            ),
        };
    let mut keys = NodeKeys::new(paths);
    let mut root_keys = HashSet::new();
    let mut gate = PathGate::new(paths);
    let roots = items(&prepared)
        .iter()
        .filter(|root| gate.item(root))
        .filter(|root| root_keys.insert(keys.key(root)))
        .cloned()
        .collect::<Vec<_>>();
    Ok((roots, expansions))
}

/// The call hierarchy items of the members the anchor implements or
/// overrides ([`crate::lsp_search::through::implemented_members`]): their
/// callers can reach it, and a server that answers for one declaration
/// lists them as theirs. Also the members the server could not prepare, for
/// the row's disclosure.
async fn dispatch_roots(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    (cancel, snippet_policy): (&dyn CancellationCheck, &SnippetReadPolicy),
    anchor: Position<'_>,
) -> Result<(Vec<Value>, Vec<crate::lsp_search::through::Site>), LspFailure> {
    let site = crate::lsp_search::through::Site {
        path: crate::lsp_search::scope::canonical(anchor.path),
        line: anchor.line,
        character: anchor.character,
    };
    if crate::lsp_search::through::answers_for_family(&site.path) {
        return Ok((Vec::new(), Vec::new()));
    }
    let members = crate::lsp_search::through::implemented_members(
        (client, snippet_policy, cancel),
        sources,
        &site,
    )
    .await?;
    let mut gate = PathGate::new(sources.policy());
    let (mut roots, mut failed) = (Vec::new(), Vec::new());
    for member in members {
        let Some(source) = sources.get(&member.path).await else {
            failed.push(member);
            continue;
        };
        let opened = cancellable(
            cancel,
            client.open_document(member.path.clone(), &source.content),
        )
        .await?;
        let prepared = match opened {
            Ok(_) => {
                cancellable(
                    cancel,
                    client.prepare_call_hierarchy(
                        member.path.clone(),
                        member.line,
                        member.character,
                    ),
                )
                .await?
            }
            Err(error) => Err(error),
        };
        match prepared {
            Ok(prepared) => roots.extend(
                items(&prepared)
                    .iter()
                    .filter(|root| gate.item(root))
                    .cloned(),
            ),
            Err(_) => failed.push(member),
        }
    }
    Ok((roots, failed))
}

/// One hierarchy request: the query, the scope its lexical scans search
/// (and where the answer's files are recorded), the anchor, importer
/// recovery for an incoming walk, the characters a page may spend, and the
/// read policy of the locations a `callers` page asks about its call sites
/// ([`crate::lsp_search::through`]).
pub(in crate::lsp_search) struct HierarchyRequest<'a> {
    pub(in crate::lsp_search) query: &'a LspSearchQuery,
    pub(in crate::lsp_search) scope: &'a Scope,
    pub(in crate::lsp_search) anchor: Position<'a>,
    pub(in crate::lsp_search) recovery: Option<ImporterRecovery<'a>>,
    pub(in crate::lsp_search) budget: usize,
    pub(in crate::lsp_search) snippet_policy: &'a SnippetReadPolicy,
}

/// A call or type hierarchy walk from the anchor. With `recovery`, an
/// incoming walk first takes the server's level-1 answer, then verifies
/// only the importer files that answer does not cover (the same contract as
/// `references`), roots the walk at their call sites too, and derives
/// callers from their references where the call hierarchy cannot cross the
/// importer's binding. The files the answer covers are recorded on `scope`.
///
/// Importer page 1 lists the anchor's walk and the first importer window; a
/// later page (`importerPage` > 1) walks from its window's importer roots
/// only. Level-1 callers in a candidate file belong to that file's window;
/// deeper levels are not windowed, so with `depth` > 1 subtrees reached from
/// different windows may repeat.
pub(in crate::lsp_search) async fn hierarchy(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    request: HierarchyRequest<'_>,
) -> Result<(Value, Option<Importers>), LspFailure> {
    let HierarchyRequest {
        query,
        scope,
        anchor,
        recovery,
        budget,
        snippet_policy,
    } = request;
    let paths = sources.policy();
    let (roots, expansions) = hierarchy_roots(client, query, paths, anchor, cancel).await?;
    // The callers of the members the anchor implements or overrides can
    // reach it: they are walked beside the anchor's own, less the calls
    // that only reach another method.
    let (dispatched, undispatched) = if lsp_search_query::op(query) == Op::Callers {
        dispatch_roots(client, sources, (cancel, snippet_policy), anchor).await?
    } else {
        (Vec::new(), Vec::new())
    };
    let paths = sources.policy();
    let walked = roots.iter().cloned().chain(dispatched).collect::<Vec<_>>();
    let depth = lsp_search_query::depth(query).unwrap_or(1);
    let mut items = Vec::new();
    let mut failures = Vec::new();
    let mut walks = Vec::new();
    let mut verified = None;
    let mut importer_failures = RequestFailures::default();
    let mut anchor_answered = HashSet::new();
    let mut file_facts = FileFacts::default();
    let bounds = super::HierarchyBounds::for_window(budget);
    // A type's callers are its uses already.
    let reads_uses = lsp_search_query::op(query) == Op::Callers
        && class_uses_warning(lsp_search_query::operation(query), &roots).is_none();
    let mut uses = ReferenceUses::default();
    let source = OwnCalls::new(client, snippet_policy, cancel, paths, &roots);
    for &expansion in expansions {
        let mut walk = Walk::with_bounds(paths, &walked, expansion, depth, bounds);
        let sent_before = client.documents_sent();
        walk.step(&source, cancel).await?;
        let mut derived_items = Vec::new();
        if expansion == Expansion::IncomingCalls
            && let Some(recovery) = &recovery
        {
            let incoming = IncomingRecovery {
                anchor,
                roots: &roots,
                scope,
                recovery,
                depth,
                sent_before,
            };
            let Some(recovered) = incoming
                .run(client, &source, sources, cancel, &mut walk, &mut file_facts)
                .await?
            else {
                return Ok((snapshot_changed(query), None));
            };
            derived_items = recovered.items;
            uses.values = recovered.values;
            importer_failures.extend(recovered.failures);
            verified = Some(recovered.importers);
            anchor_answered = recovered.answered;
        }
        // What the anchor's references add belongs to its own answer, on
        // importer page 1.
        if reads_uses
            && recovery
                .as_ref()
                .is_none_or(|recovery| recovery.window.page <= 1)
        {
            let mut listed = ListedCalls::default();
            for (uri, range) in walk.first_level_sites() {
                listed.add(uri, range);
            }
            for site in public_sites(&derived_items).chain(source.left_out()) {
                listed.add_start(site);
            }
            let mut read = ReferenceUses::read(
                client,
                &source,
                sources,
                cancel,
                ReferenceRead {
                    query,
                    scope,
                    anchor,
                    snippet_policy,
                    adds_calls: recovery.is_none(),
                },
                &listed,
            )
            .await?;
            walk.join(std::mem::take(&mut read.calls));
            read.values.append(&mut uses.values);
            uses = read;
        }
        source.descend();
        let mut walk = walk.finish(&source, cancel).await?;
        if expansion == Expansion::IncomingCalls {
            walk.edges = name_module_callers(
                client,
                std::mem::take(&mut walk.edges),
                &mut file_facts,
                sources,
                cancel,
            )
            .await?;
        }
        for edge in &walk.edges {
            let narrowed = if expansion == Expansion::IncomingCalls {
                file_facts.narrow(edge, sources).await
            } else {
                None
            };
            items.push(public_edge(expansion, edge, narrowed.as_ref()));
        }
        uses.label(&mut items);
        items.extend(derived_items);
        walks.push((expansion, walk));
    }
    let judged = source.into_judged();
    let left_out = || judged.left_out.iter();
    scope.answer(
        answer_files(anchor.path, &items, verified.as_ref())
            .into_iter()
            .chain(anchor_answered)
            .chain(left_out().map(|site| site.path.clone())),
    );
    scope.cite_withheld(walks.iter().flat_map(|(_, walk)| &walk.withheld_files));
    if lsp_search_query::op(query) == Op::Callers {
        scope.answer_lines(
            true,
            std::iter::once((anchor.path.to_owned(), anchor.line))
                .chain(caller_sites(&items))
                .chain(left_out().map(|site| (site.path.clone(), site.line))),
        );
    }
    for (_, walk) in &mut walks {
        failures.append(&mut walk.failures);
    }
    let (mut items, failures) = expansion_outcome(items, failures)?;
    let excluded = scope_callers(query, paths, &mut items);
    let walks = walks
        .iter()
        .map(|(expansion, walk)| (*expansion, walk))
        .collect::<Vec<_>>();
    // Built-in callees, and bases named outside the read policy, are the
    // answer: a walk that listed only those resolved, it is not empty.
    let mut row = if items.is_empty()
        && !(builtin_lib_names(&walks).is_empty() && withheld_names(&walks).is_empty())
    {
        json!({
            "path": lsp_search_query::path(query),
            "lsp": {"serverAvailable": true},
            "operation": lsp_search_query::operation(query),
            "files": [],
            "pagination": octocode_runtime_base::response::pages::PageFacts::counted(0, 0, 0).to_value()
        })
    } else {
        let mut row = call_items_page(
            query,
            &items,
            verified.as_ref().and_then(Importers::digest),
            budget,
            paths,
        );
        // A caller's call sites that reach a method through the interface or
        // abstract method it implements say so.
        if let Some(targets) = &judged.targets {
            let unresolved = crate::lsp_search::through::mark_call_sites(&mut row, targets);
            octocode_runtime_base::response::paging::push_warnings(
                &mut row,
                crate::lsp_search::through::unresolved_warning(unresolved),
            );
        }
        state_call_end_lines(&mut row, sources, cancel).await;
        compact_calls(&mut row, &items, paths);
        row
    };
    if let Some(note) = class_uses_warning(lsp_search_query::operation(query), &roots) {
        octocode_runtime_base::response::paging::push_warnings(&mut row, [note]);
    }
    test_scope::disclose(&mut row, excluded);
    crate::lsp_search::through::disclose_undispatched(&mut row, query, &undispatched);
    // The walk's own facts are said on its first page.
    uses.disclose(&mut row, query, scope, paths);
    if lsp_search_query::page(query).unwrap_or(1) <= 1 {
        disclose_values(&mut row, query, &uses.values, paths);
        crate::lsp_search::through::disclose_overridden(&mut row, query, &judged.overridden, paths);
    }
    mark_partial_expansion(&mut row, query, &failures, paths);
    importer_failures.disclose(
        &mut row,
        query,
        IMPORTER_REQUEST_FAILED,
        "Importer recovery",
    );
    // Every walked direction is marked together: marking them one after
    // the other would let the second overwrite the first's
    // `unexpandedParents` and `continueWalk*`.
    mark_truncation(&mut row, query, &walks, paths);
    Ok((row, verified))
}

/// The step every rung's `callers` items take before their page (server,
/// editor and syntax alike): only the callers the query's `testCode` keeps
/// ([`test_scope::retain_callers`]), production before test code
/// ([`production_first`]). What the scope left out is returned for the row's
/// [`test_scope::disclose`]. Other operations have no `testCode` scope, so
/// their items stay as they are.
pub(in crate::lsp_search) fn scope_callers(
    query: &LspSearchQuery,
    paths: &PathPolicy,
    items: &mut Vec<Value>,
) -> ScopeLeft {
    if lsp_search_query::op(query) != Op::Callers {
        return ScopeLeft::default();
    }
    let left = test_scope::retain_callers(query, paths, items);
    production_first(items, paths);
    left
}

/// Order callers level by level, production before test code by the one
/// test-code rule ([`octocode_tools_shared::test_code::TestCodeIndex`]: path, test-only
/// mount, `#[cfg(test)]` item), keeping the walk's order within each: every
/// edge stays, and the first page leads with the callers that ship. The
/// verdicts are kept for the next request while what they read is unchanged.
fn production_first(items: &mut [Value], paths: &PathPolicy) {
    // The verdicts' proof reads through the request's observation.
    crate::lsp_search::observation::within(|| production_first_observed(items, paths));
}

fn production_first_observed(items: &mut [Value], paths: &PathPolicy) {
    let index = octocode_tools_shared::test_code::KeptTestCode::open(paths);
    items.sort_by_cached_key(|item| {
        let level = item.get("level").and_then(Value::as_u64).unwrap_or(1);
        let file = [
            &format!("/{CALLER_PATH}"),
            "/from/path",
            "/to/path",
            "/path",
        ]
        .into_iter()
        .find_map(|pointer| item.pointer(pointer).and_then(Value::as_str))
        .map(uri_to_path)
        .unwrap_or_default();
        let line = item
            .pointer("/from/line")
            .or_else(|| item.pointer("/fromRanges/0/line"))
            .and_then(Value::as_u64)
            .map(octocode_engine::num::saturating_u32);
        let file = std::path::Path::new(&file);
        let test = index.test_file(file) || line.is_some_and(|line| index.is_test_line(file, line));
        (level, test)
    });
    index.keep();
}

/// The call sites of the anchor's direct callers, by caller file and
/// zero-based line: what a `callers` answer lists of each file it answers.
fn caller_sites(items: &[Value]) -> impl Iterator<Item = (String, u32)> + '_ {
    items
        .iter()
        .filter(|item| item["level"].as_u64().is_none_or(|level| level == 1))
        .filter_map(|item| {
            let path = item
                .pointer("/from/path")
                .or_else(|| item.get(CALLER_PATH))
                .and_then(Value::as_str)?;
            let ranges = item["fromRanges"].as_array()?;
            Some(ranges.iter().filter_map(move |range| {
                let line = range["line"].as_u64()?.checked_sub(1)?;
                Some((path.to_owned(), u32::try_from(line).ok()?))
            }))
        })
        .flatten()
}

/// The call sites of public caller `items`, by their starts.
fn public_sites(items: &[Value]) -> impl Iterator<Item = crate::lsp_search::through::Site> + '_ {
    items
        .iter()
        .filter_map(|item| {
            let path = crate::lsp_search::scope::canonical(item.pointer("/from/path")?.as_str()?);
            let ranges = item["fromRanges"].as_array()?;
            Some(ranges.iter().filter_map(move |range| {
                let zero_based =
                    |field: &str| u32::try_from(range[field].as_u64()?.checked_sub(1)?).ok();
                Some(crate::lsp_search::through::Site {
                    path: path.clone(),
                    line: zero_based("line")?,
                    character: zero_based("column")?,
                })
            }))
        })
        .flatten()
}

/// Every file a walk's answer covers: the anchor, each listed node and call
/// site file, the verified importers, and the candidates the server showed
/// to name another declaration.
fn answer_files(anchor: &str, items: &[Value], importers: Option<&Importers>) -> Vec<String> {
    let mut files = vec![anchor.to_owned()];
    for item in items {
        for pointer in [
            "/from/path",
            "/to/path",
            "/path",
            &format!("/{CALLER_PATH}"),
        ] {
            if let Some(path) = item.pointer(pointer).and_then(Value::as_str) {
                files.push(path.to_owned());
            }
        }
    }
    if let Some(importers) = importers {
        files.extend(importers.per_file().map(|anchor| anchor.path.clone()));
        files.extend(importers.rejected.iter().cloned());
        files.extend(importers.covered());
    }
    files
}

#[cfg(test)]
mod tests;
