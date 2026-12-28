//! The members a method implements or overrides.
//!
//! A method of `impl Trait for Type` is reached by every call of `Trait`'s
//! same-named member through `dyn Trait` or a generic bound, and a method
//! of a Python class by every call of the same-named method of its bases on
//! a value typed as the base. A server that answers for one declaration
//! (rust-analyzer, pyright) lists those calls as the trait or base member's
//! callers and references, not the method's. The members are found from the
//! anchor's declarations parse (the type that declares it, and the bases
//! its header names) and the server's definition of each base's name in
//! that header; a member is a base's own declaration of the method's name.
//! The bases of a base are followed too, each once; a Rust `impl` implements
//! its own trait alone. A method whose type names no base implements
//! nothing here.
use super::*;
use octocode_engine::graph::GraphFactsDocument;

/// The declarations parse of `path`, off the async workers; `None` when the
/// file cannot be read or has no parse.
async fn parsed(
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    path: &str,
) -> Result<Option<(Arc<super::super::source::Source>, Arc<GraphFactsDocument>)>, LspFailure> {
    let Some(source) = sources.get(path).await else {
        return Ok(None);
    };
    let (file, text) = (path.to_owned(), Arc::clone(&source));
    let document = super::super::blocking_cancellable(cancel, move |_| {
        octocode_tools_shared::declarations::file_document(&text.content, &file)
    })
    .await?
    .flatten();
    Ok(document.map(|document| (source, document)))
}

/// The UTF-16 column where `word` starts as a whole word on zero-based
/// `line` of `content`, at column `from` or after.
fn column_of(content: &str, line: u32, word: &str, from: u32) -> Option<u32> {
    let text = content.lines().nth(usize::try_from(line).ok()?)?;
    octocode_engine::text::whole_word_starts(text, word)
        .filter_map(|at| u32::try_from(text.get(..at)?.encode_utf16().count()).ok())
        .find(|column| *column >= from)
}

/// Whether `path`'s server answers a method with the calls of every member
/// it implements or overrides: asking at those members again adds nothing.
pub(in crate::lsp_search) fn answers_for_family(path: &str) -> bool {
    octocode_lsp::family::is_typescript_family(
        octocode_lsp::config::detect_language_id(path).as_deref(),
    )
}

/// Relations of a type to a base its header names.
const HERITAGE: [&str; 2] = ["implements", "extends"];

/// The bases `holder`'s header names, each with the zero-based place of its
/// name there. A Rust `impl` names its trait before its type; any other
/// type names its bases after itself, before its first member.
fn named_bases(
    content: &str,
    document: &GraphFactsDocument,
    holder: &GraphFactDeclaration,
) -> Vec<(String, u32, u32)> {
    let own = &holder.selection_range;
    let (first, last, after) = if holder.kind == "impl" {
        (holder.range.start.line, own.start.line, None)
    } else {
        let body = document
            .declarations
            .iter()
            .filter(|member| member.parent.as_ref() == Some(&holder.id))
            .map(|member| member.range.start.line)
            .min()
            .unwrap_or(holder.range.end.line);
        (
            own.start.line,
            body,
            Some((own.end.line, own.end.character)),
        )
    };
    document
        .edges
        .iter()
        .filter(|edge| edge.from == holder.id && HERITAGE.contains(&edge.relation.as_str()))
        .filter_map(|edge| {
            let named = edge.to.split(['<', '[', '(']).next()?;
            let name = named.rsplit([':', '.']).next()?.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .filter_map(|name| {
            let (line, character) = (first..=last).find_map(|line| {
                let from = after
                    .filter(|(at, _)| *at == line)
                    .map_or(0, |(_, character)| character);
                column_of(content, line, &name, from).map(|column| (line, column))
            })?;
            Some((name, line, character))
        })
        .collect()
}

/// The members the method declared at `anchor` (zero-based, its name)
/// implements or overrides, each the site of its name, nearest base first; empty for anything else
/// (see the module docs). Only cancellation fails; a failed request
/// implements nothing.
pub(in crate::lsp_search) async fn implemented_members(
    (client, snippet_policy, cancel): (
        &NativeLspClient,
        &SnippetReadPolicy,
        &dyn CancellationCheck,
    ),
    sources: &mut SourceCache<'_>,
    anchor: &Site,
) -> Result<Vec<Site>, LspFailure> {
    let Some((source, document)) = parsed(sources, cancel, &anchor.path).await? else {
        return Ok(Vec::new());
    };
    let Some(method) = document.declarations.iter().find(|declaration| {
        matches!(declaration.kind.as_str(), "method" | "function")
            && declaration.selection_range.start.line == anchor.line
    }) else {
        return Ok(Vec::new());
    };
    let Some(holder) = method.parent.as_ref().and_then(|parent| {
        document
            .declarations
            .iter()
            .find(|declaration| &declaration.id == parent)
    }) else {
        return Ok(Vec::new());
    };
    let bases_of_bases = holder.kind != "impl";
    // Each type whose header is still to be read: its file and the bases
    // the header names.
    let mut pending = std::collections::VecDeque::from([(
        anchor.path.clone(),
        named_bases(&source.content, &document, holder),
    )]);
    let mut seen = HashSet::from([holder.id.clone()]);
    let mut members = Vec::new();
    while let Some((file, bases)) = pending.pop_front() {
        if bases.is_empty() {
            continue;
        }
        // The server answers at a position of a document it has open; the
        // anchor's own is.
        if file != anchor.path {
            let Some(source) = sources.get(&file).await else {
                continue;
            };
            let opened = super::super::cancellable(
                cancel,
                client.open_document(file.clone(), &source.content),
            )
            .await?;
            if opened.is_err() {
                continue;
            }
        }
        for (name, line, character) in bases {
            let found = match get_locations(
                client,
                snippet_policy,
                cancel,
                LocationRequest::Definition,
                &file,
                line,
                character,
            )
            .await
            {
                Ok(found) => found,
                Err(failure) if failure.is_cancelled() => return Err(failure),
                Err(_) => continue,
            };
            for target in found {
                let path = canonical(&uri_to_path(&target.uri));
                let Some((text, document)) = parsed(sources, cancel, &path).await? else {
                    continue;
                };
                let Some(base) = document.declarations.iter().find(|declaration| {
                    declaration.selection_range.start.line == target.range.start.line
                        && declaration.name == name
                }) else {
                    continue;
                };
                if !seen.insert(base.id.clone()) {
                    continue;
                }
                let declared = document.declarations.iter().find(|declaration| {
                    declaration.parent.as_ref() == Some(&base.id) && declaration.name == method.name
                });
                if let Some(member) = declared {
                    let line = member.selection_range.start.line;
                    if let Some(character) = column_of(&text.content, line, &member.name, 0) {
                        members.push(Site {
                            path: path.clone(),
                            line,
                            character,
                        });
                    }
                }
                if bases_of_bases {
                    pending.push_back((path.clone(), named_bases(&text.content, &document, base)));
                }
            }
        }
    }
    Ok(members)
}

/// Whether the zero-based `site` starts a declaration's name in its file's
/// declarations parse: a member's own declaration, which no call reaches
/// the anchor through.
pub(in crate::lsp_search) async fn declares(
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    site: &Site,
) -> Result<bool, LspFailure> {
    let Some((text, document)) = parsed(sources, cancel, &site.path).await? else {
        return Ok(false);
    };
    Ok(document.declarations.iter().any(|declaration| {
        declaration.selection_range.start.line == site.line
            && column_of(&text.content, site.line, &declaration.name, 0) == Some(site.character)
    }))
}

/// Mark `row` partial for each implemented or overridden member whose calls
/// the server did not list (`undispatched`): they may reach the anchor, so
/// the row says so and leads to the same request at the member.
pub(in crate::lsp_search) fn disclose_undispatched(
    row: &mut Value,
    query: &crate::lsp_search::LspSearchQuery,
    undispatched: &[Site],
) {
    if undispatched.is_empty() {
        return;
    }
    let operation = crate::lsp_search::lsp_search_query::operation(query);
    let places = undispatched
        .iter()
        .map(|member| format!("{}:{}", member.path, member.line + 1))
        .collect::<Vec<_>>();
    octocode_runtime_base::response::paging::mark_partial(
        row,
        octocode_runtime_base::response::paging::PartialReason::DynamicDispatch,
        &[format!(
            "Calls of the trait, interface or base member this method implements or overrides ({}) may reach it, but the server did not list them; the related {operation} at the member lists them.",
            places.join(", ")
        )],
    );
    for member in undispatched {
        lead_to_member(row, query, member);
    }
}

/// Offer the same request at `member` as a related call of `row`.
pub(super) fn lead_to_member(
    row: &mut Value,
    query: &crate::lsp_search::LspSearchQuery,
    member: &Site,
) {
    if let Ok(related) = crate::lsp_search::lsp_search_query::edited(
        query,
        &json!({
            "path": member.path,
            "line": member.line + 1,
            "occurrence": null,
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
