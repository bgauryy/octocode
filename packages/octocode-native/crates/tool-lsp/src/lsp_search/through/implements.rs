//! The trait members a Rust impl method implements.
//!
//! A method of `impl Trait for Type` is reached by every call of `Trait`'s
//! same-named member through `dyn Trait` or a generic bound, yet
//! rust-analyzer lists those calls as the trait member's callers and
//! references, not the impl method's. The member is found from the anchor's
//! declarations parse (its `impl` block and the trait that block implements)
//! and the server's definition of the trait's name in the block's header;
//! the member is the trait's own declaration of the method's name. A method
//! of an inherent `impl`, or any other declaration, implements nothing here.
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
/// `line` of `content`, from byte `from` of that line on.
fn column_of(content: &str, line: u32, word: &str, from: usize) -> Option<u32> {
    let text = content.lines().nth(usize::try_from(line).ok()?)?;
    let at = octocode_engine::text::whole_word_starts(text.get(from..)?, word).next()? + from;
    u32::try_from(text.get(..at)?.encode_utf16().count()).ok()
}

/// The trait members the method declared at `anchor` (zero-based, its name)
/// implements, each the site of its name; empty for anything else (see the
/// module docs). Only cancellation fails; a failed request implements
/// nothing.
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
    let Some(block) = method.parent.as_ref().and_then(|parent| {
        document
            .declarations
            .iter()
            .find(|declaration| &declaration.id == parent && declaration.kind == "impl")
    }) else {
        return Ok(Vec::new());
    };
    let traits = document
        .edges
        .iter()
        .filter(|edge| edge.from == block.id && edge.relation == "implements")
        .filter_map(|edge| {
            let path = edge.to.split('<').next()?;
            let name = path.rsplit("::").next()?.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .collect::<Vec<_>>();
    let mut members = Vec::new();
    for name in traits {
        // The trait's name in the block's header (`impl a::Trait for T`).
        let header = (block.range.start.line..=block.selection_range.start.line).find_map(|line| {
            column_of(&source.content, line, &name, 0).map(|column| (line, column))
        });
        let Some((line, character)) = header else {
            continue;
        };
        let found = match get_locations(
            client,
            snippet_policy,
            cancel,
            LocationRequest::Definition,
            &anchor.path,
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
            let Some(holder) = document.declarations.iter().find(|declaration| {
                declaration.selection_range.start.line == target.range.start.line
                    && declaration.name == name
            }) else {
                continue;
            };
            let declared = document.declarations.iter().find(|declaration| {
                declaration.parent.as_ref() == Some(&holder.id) && declaration.name == method.name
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

/// Mark `row` partial for each trait member whose dispatched calls the
/// server did not list (`undispatched`): its calls through `dyn Trait` or a
/// generic bound may reach the anchor, so the row says so and leads to the
/// same request at the member.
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
            "Calls through `dyn Trait` or a generic bound of the trait member this method implements ({}) may reach it, but the server did not list them; the related {operation} at the member lists them.",
            places.join(", ")
        )],
    );
    for member in undispatched {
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
                octocode_runtime_base::response::result::Continuation::related_query(related)
                    .build(),
            );
        }
    }
}
