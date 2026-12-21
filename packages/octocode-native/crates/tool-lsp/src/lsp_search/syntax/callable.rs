//! `callers`/`callees` on a declaration no call can name (an enum, a trait,
//! an interface, a struct, a type alias, a module): the call hierarchy holds
//! nothing for it, so the page answers from the anchor file's own parse
//! before any server starts, and leads to the operations that list its uses
//! (`references`) and its implementors (`implementation`).
use super::super::*;
use super::File;
use crate::lsp_search::render::{wire_kind, with_article};

/// Declaration kinds of the graph facts that no call expression names.
const NON_CALLABLE: &[&str] = &[
    "enum",
    "interface",
    "module",
    "namespace",
    "struct",
    "trait",
    "type",
    "union",
];

/// Declaration kinds of a value: callable only when bound to a function.
const VALUES: [&str; 3] = ["constant", "variable", "property"];

/// Whether `declaration` (of `content`) is a value bound to a literal, which
/// no call can name: a number, string, array, object, regex, boolean, null
/// or `new` expression after its `=`. A value bound to anything else (a
/// call's result, another name) may hold a function and stays callable.
fn literal_value(
    content: &str,
    declaration: &octocode_engine::graph::GraphFactDeclaration,
) -> bool {
    if !VALUES.contains(&declaration.kind.as_str()) {
        return false;
    }
    let first = usize::try_from(declaration.selection_range.start.line).unwrap_or(usize::MAX);
    let Some(line) = content.lines().nth(first) else {
        return false;
    };
    let Some(after) = line
        .split_once(declaration.name.as_str())
        .map(|(_, after)| after)
    else {
        return false;
    };
    let Some((typed, value)) = after.split_once('=') else {
        return false;
    };
    // A written function type (`fn(…)`, `Fn`, `=>`) holds a callable.
    if typed.contains("fn")
        || typed.contains("Fn")
        || typed.contains("=>")
        || value.starts_with('>')
    {
        return false;
    }
    let value = value.trim_start();
    value.starts_with(['[', '{', '"', '\'', '`', '/'])
        || value.starts_with(|c: char| c.is_ascii_digit())
        || ["new ", "true", "false", "null", "-"]
            .iter()
            .any(|start| value.starts_with(start))
}

/// The reason of the row, naming the declaration's kind.
fn reason(operation: &str, kind: &str, value: bool) -> String {
    format!(
        "The anchor declares {}, which no call names, so {operation} has nothing to list; its uses come from references{}.",
        with_article(kind),
        if value {
            ""
        } else {
            ", its implementors from implementation"
        }
    )
}

/// The empty `notCallable` row of a `callers`/`callees` page anchored on the
/// declaration of a non-callable name in `path`, or `None` (any other
/// operation, a later page, an anchor at a use, a name the file declares as
/// a callable too, or a file without a grammar).
///
/// `server_available` is asked only once the anchor is known to be a
/// non-callable declaration: the row states whether a server would serve
/// the file, as every other row does.
pub(in super::super) fn non_callable(
    query: &LspSearchQuery,
    path: &str,
    server_available: impl FnOnce() -> bool,
) -> Option<Value> {
    let operation = lsp_search_query::operation(query);
    if !matches!(operation, "callers" | "callees")
        || lsp_search_query::page(query).is_some_and(|page| page > 1)
        || lsp_search_query::snapshot(query).is_some()
    {
        return None;
    }
    let symbol = lsp_search_query::symbol_name(query)?;
    let line = lsp_search_query::anchor_line(query)?;
    let file = File::read(path)?;
    let outline = file.outline()?;
    let named = outline
        .declarations
        .iter()
        .filter(|declaration| file.same_name(&declaration.name, symbol))
        .collect::<Vec<_>>();
    // Only an anchor on the declaration itself decides; a name the file also
    // declares as a callable (a same-named function, a tuple struct's
    // constructor in another declaration) leaves the server to decide.
    let anchored = named.iter().find(|declaration| {
        declaration.kind != "impl" && declaration.selection_range.start.line + 1 == line
    })?;
    // An `impl` block names its type but is no callable either; nor is a
    // value bound to a literal.
    if !named.iter().all(|declaration| {
        declaration.kind == "impl"
            || NON_CALLABLE.contains(&declaration.kind.as_str())
            || literal_value(&file.content, declaration)
    }) {
        return None;
    }
    let value = VALUES.contains(&anchored.kind.as_str());
    let mut row = failure::empty(
        query,
        "notCallable",
        Some(&reason(operation, wire_kind(&anchored.kind), value)),
        server_available(),
    );
    row["kind"] = json!(wire_kind(&anchored.kind));
    // A value has uses, never implementors.
    let leads: &[&str] = if value {
        &["references"]
    } else {
        &["references", "implementation"]
    };
    for &lead in leads {
        // A related request is fresh: it drops the cursors itself.
        if let Ok(related) =
            lsp_search_query::edited(query, &json!({"operation": lead, "depth": null}))
        {
            octocode_runtime_base::response::result::attach_related(
                &mut row,
                octocode_runtime_base::response::result::Continuation::related_query(related)
                    .build(),
            );
        }
    }
    Some(row)
}
