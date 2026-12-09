//! Publishes the active workspace's declarative [`SnippetRegistry`] to `egui::Context` and merges
//! matching `[[snippet]]` completions into both LSP-backed and standalone editor suggestions.

use std::sync::Arc;

use eframe::egui::{Context, Id};
use tiny_core::grammar::SnippetRegistry;
use tiny_core::lsp::Completions;

use super::Drawn;
use super::completion::List;
use super::text::{is_word, word_before};

fn snippets_id() -> Id {
    Id::unique("tinyeditor-snippets")
}

/// Publishes the enabled plugins' `SnippetRegistry` for zero-lock UI completion lookups.
pub(crate) fn publish(ctx: &Context, registry: Arc<SnippetRegistry>) {
    ctx.data_mut(|d| d.insert_temp(snippets_id(), registry));
}

pub(crate) fn current(ctx: &Context) -> Option<Arc<SnippetRegistry>> {
    ctx.data(|d| d.get_temp::<Arc<SnippetRegistry>>(snippets_id()))
}

/// Appends non-duplicate `[[snippet]]` items for `drawn.path` once per opened LSP suggestion list.
pub(crate) fn merge_into_list(ctx: &Context, drawn: &Drawn<'_>, list: &mut Option<List>) {
    let Some(open) = list.as_mut() else {
        return;
    };
    if open.snippets_merged {
        return;
    }
    open.snippets_merged = true;
    let Some(reg) = current(ctx).filter(|r| !r.is_empty()) else {
        return;
    };
    let extra = reg.completions_for(drawn.path, drawn.fence);
    if extra.is_empty() {
        return;
    }
    let mut added = false;
    for item in extra {
        if !open
            .items
            .iter()
            .any(|existing| existing.label == item.label)
        {
            open.items.push(item);
            open.resolved.push(true);
            added = true;
        }
    }
    if added {
        let prefix = open.prefix.clone();
        open.filter(&prefix, true);
    }
}

/// Opens or updates local `[[snippet]]` suggestions when no LSP `completionProvider` is active.
pub(crate) fn suggest_without_server(
    ctx: &Context,
    drawn: &Drawn<'_>,
    explicit: bool,
    list: &mut Option<List>,
) {
    let Some(caret) = drawn.caret else {
        return;
    };
    let Some(reg) = current(ctx).filter(|r| !r.is_empty()) else {
        return;
    };
    let (start, prefix) = word_before(drawn.text, caret);
    if let Some(open) = list.as_mut()
        && start == open.start
        && caret >= open.start
        && !explicit
    {
        open.filter(&prefix, false);
        if open.shown.is_empty() {
            *list = None;
        }
        return;
    }
    let typed_word = drawn.changed
        && drawn.typed.chars().last().is_some_and(is_word)
        && prefix.chars().next().is_some_and(|c| !c.is_ascii_digit());
    if !explicit && !typed_word {
        return;
    }
    let items = reg.completions_for(drawn.path, drawn.fence);
    if items.is_empty() {
        return;
    }
    let mut candidate = List::new(
        Completions {
            incomplete: false,
            items,
        },
        start,
        caret,
        &prefix,
    );
    candidate.snippets_merged = true;
    candidate.resolved.fill(true);
    if !candidate.shown.is_empty() {
        *list = Some(candidate);
    }
}
