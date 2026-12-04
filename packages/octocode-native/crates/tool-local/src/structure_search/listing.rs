//! The one listing pipeline `tree` and `files` run: walk (or reuse the walk
//! a first page stored), bind the walk's rows to a snapshot, fit the page that
//! starts at the query's row offset to the row's share of the response, and
//! probe an empty listing. An operation contributes only its
//! query: the walk it asks the engine for ([`Listing`]).
use super::probe::{FilterProbe, broaden_empty, deepen_empty, note_empty, note_path_in_name_regex};
use super::walked::{PageForm, Walked, push_warnings};
use super::{listing_prefix, memo, restart_if_stale, rows, validated_root, walked, windows};
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::empty_walk::Walk;
use serde_json::{Value, json};

use octocode_contract_types::{StructureSearchSort, StructureSearchView};
use octocode_engine::types::FileSystemQueryOptions;
use octocode_runtime_base::contracts::listing_roles::structure_search;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::ContentSecurity;

mod walk;

#[cfg(test)]
pub(super) use walk::listing_walks;
use walk::walk_listing;

/// A listing operation's query: the fields both operations share
/// ([`listing_fields!`]) and what the operation decides itself.
pub(super) trait Listing:
    Clone
    + serde::Serialize
    + serde::de::DeserializeOwned
    + Into<octocode_contract_types::StructureSearchQuery>
{
    /// Page layout tag folded into the snapshot.
    const LAYOUT: &'static str;

    fn path(&self) -> &str;
    fn view(&self) -> StructureSearchView;
    /// Which paths the request's own walk takes.
    fn walk(&self) -> Walk;
    /// This query moved by `to`: a continuation's position.
    fn moved(&self, to: super::cut::Move) -> Self;
    /// Rows of this window the pages before this one listed (`rowOffset`):
    /// where this page starts.
    fn row_offset(&self) -> usize;
    fn snapshot(&self) -> Option<&str>;
    /// Listing rows (walk or sort order) earlier windows listed.
    fn scan_offset(&self) -> usize;
    /// Walk entries (walk order) an earlier, time-cut walk inspected.
    fn walk_offset(&self) -> u32;
    /// Rows one window lists after the earlier windows' (`scanOffset`):
    /// the internal walk window.
    fn requested(&self) -> usize {
        super::max_entries()
    }
    /// Rows per page (`limit`); `None` cuts pages by the budget alone.
    fn page_rows(&self) -> Option<usize>;
    fn show_hidden(&self) -> bool;
    /// The default prune applies (`defaultExcludes`).
    fn default_excludes(&self) -> bool;
    /// The caller's `include` and `exclude` globs, as written.
    fn globs(&self) -> (&[String], &[String]);

    /// A name or metadata filter (contract `x-listing`) narrows the
    /// listing, so what it skipped may hold the entries asked for.
    fn filtered(&self) -> bool {
        let row = serde_json::to_value(self).unwrap_or_default();
        structure_search::FIELDS.iter().any(|(field, role)| {
            role.selects() && octocode_runtime_base::response::output::has_value(&row, field)
        })
    }
    /// The order rows are listed in.
    fn sort(&self) -> StructureSearchSort;
    /// The walk stops at the first match past `limit`: in walk order
    /// the first matches are final once found.
    fn early_exit(&self) -> bool;
    /// Whether a filtered listing could list a path the policy withheld.
    fn filter_probe(&self, root: &std::path::Path) -> Result<FilterProbe, ToolError>;
    /// What decides the walk a listing runs and what it enters, whatever
    /// the window it cuts (the offsets, the rows and their layout): the
    /// walk a cursor continues. That is the root, the operation and every
    /// field the contract gives a listing role (`x-listing`), as the
    /// request spells them, a field at its contract default as its omission
    /// ([`octocode_runtime_base::response::result::canonical_row`]).
    fn walk_identity(&self, root: &std::path::Path) -> Value {
        let mut row = serde_json::to_value(self).unwrap_or_default();
        octocode_runtime_base::response::result::canonical_row(
            octocode_runtime_base::id::ToolId::StructureSearch,
            &mut row,
        );
        let fields = structure_search::FIELDS
            .iter()
            .filter_map(|(field, _)| Some(((*field).to_owned(), row.get(*field)?.clone())))
            .collect::<serde_json::Map<_, _>>();
        json!([root.to_string_lossy(), row["operation"], fields])
    }
    /// The engine walk of this query's filters over `root`; the pipeline
    /// sets its bounds and cursor.
    fn engine_options(&self, root: &std::path::Path) -> FileSystemQueryOptions;
    /// This query with every default a broadened listing must keep (the
    /// depth it walked).
    fn broadening(&self) -> Self;
    /// Which side of the test-code line the listing keeps; `None` both.
    fn test_code(&self) -> Option<octocode_contract_types::TestCode> {
        None
    }
    /// A root this operation cannot list fails the call.
    fn check_root(&self, root: &std::path::Path, paths: &PathPolicy) -> Result<(), ToolError>;
}

/// The [`Listing`] accessors of the fields both generated queries declare
/// under one name, followed by the operation's own items.
macro_rules! listing_fields {
    ($query:ty { $($own:tt)* }) => {
        impl super::listing::Listing for $query {
            fn path(&self) -> &str {
                self.path.as_str()
            }
            fn view(&self) -> octocode_contract_types::StructureSearchView {
                self.view
            }
            fn walk(&self) -> octocode_tools_shared::empty_walk::Walk {
                octocode_tools_shared::empty_walk::Walk {
                    ignored: self.include_ignored == Some(true),
                    hidden: self.include_hidden == Some(true),
                    default_excludes: octocode_runtime_base::policy::prune::DefaultsFlag::defaults(
                        &self.default_excludes,
                    ),
                    global: Default::default(),
                }
            }
            fn moved(&self, to: super::cut::Move) -> Self {
                use super::cut::Move;
                let token = |snapshot: String| {
                    snapshot
                        .parse()
                        .expect("a listing snapshot is a sha256 hex digest")
                };
                match to {
                    Move::Page { row_offset, snapshot } => Self {
                        row_offset: Some(row_offset),
                        snapshot: Some(token(snapshot)),
                        ..self.clone()
                    },
                    // A sorted listing's next window ranks the whole scope
                    // again from its first entry.
                    Move::Window { scan_offset, snapshot } => Self {
                        row_offset: None,
                        snapshot: snapshot.map(token),
                        scan_offset,
                        walk_offset: self
                            .walk_offset
                            .filter(|_| super::files::is_traversal(&super::listing::Listing::sort(self))),
                        ..self.clone()
                    },
                    Move::Resume { walk_offset, scan_offset, snapshot } => Self {
                        row_offset: None,
                        snapshot: snapshot.map(token),
                        scan_offset,
                        walk_offset: Some(walk_offset),
                        ..self.clone()
                    },
                }
            }
            fn row_offset(&self) -> usize {
                self.row_offset
                    .map_or(0, |offset| octocode_engine::num::saturating_usize(offset.get()))
            }
            fn snapshot(&self) -> Option<&str> {
                self.snapshot.as_deref().map(String::as_str)
            }
            fn scan_offset(&self) -> usize {
                self.scan_offset
                    .map_or(0, |offset| octocode_engine::num::saturating_usize(offset.get()))
            }
            fn walk_offset(&self) -> u32 {
                self.walk_offset
                    .map_or(0, |offset| octocode_engine::num::saturating_u32(offset.get()))
            }
            fn page_rows(&self) -> Option<usize> {
                self.limit.map(|limit| octocode_engine::num::saturating_usize(limit.get()))
            }
            fn show_hidden(&self) -> bool {
                self.include_hidden == Some(true)
            }
            fn default_excludes(&self) -> bool {
                octocode_runtime_base::policy::prune::DefaultsFlag::defaults(&self.default_excludes)
            }
            fn globs(&self) -> (&[String], &[String]) {
                (&self.include, &self.exclude)
            }
            $($own)*
        }
    };
}
pub(super) use listing_fields;

/// Execute one listing query.
pub(super) fn execute_listing<Q: Listing>(
    q: &Q,
    paths: &PathPolicy,
    security: &ContentSecurity,
    cancel: &dyn CancellationCheck,
    response_window: Option<usize>,
    budget: std::time::Duration,
    index_store: Option<&dyn octocode_engine::search::trigram_index::IndexPersistence>,
) -> Result<Value, ToolError> {
    let validated = validated_root(q.path(), paths, cancel)?;
    let root = validated.canonical.as_path();
    q.check_root(root, paths)?;
    let requested = q.requested();
    // Snapshot fingerprint over the query shape and the ordered result set,
    // so a continuation (`rowOffset` > 0) is rejected with `staleSnapshot`
    // when the corpus or query drifted between pages. Effective (not raw)
    // values: the nextPage continuation injects these defaults, so the
    // digest matches what the follow-up request carries. A page starts at
    // its row offset and fits the window of the call that reads it, so no
    // page cut is bound: pages read under any window list each row once.
    let identity = json!([
        q.walk_identity(root),
        q.view(),
        q.sort(),
        requested,
        q.page_rows(),
        q.scan_offset(),
        q.walk_offset(),
    ]);
    let policy = paths.identity();
    let offset = q.row_offset();
    let (walk, stored) = walked(offset, q.snapshot(), &policy, || {
        windows::ranked_window(q, (root, security), &policy, requested).map_or_else(
            || {
                walk_listing(
                    q,
                    root,
                    paths,
                    security,
                    cancel,
                    requested,
                    budget,
                    index_store,
                )
            },
            Ok,
        )
    })?;
    if let Some(before) = walk.meta.pinned_before.as_deref()
        && let Some(restart) = restart_if_stale(q, windows::pinned(q), before)
    {
        return Ok(restart);
    }
    let mut bound = vec![identity, json!(Q::LAYOUT), json!(walk.rows_digest())];
    // A later page of a listing past one window binds the windows before it too.
    bound.extend(
        walk.meta
            .pins_through
            .as_ref()
            .map(|through| json!(through)),
    );
    let snapshot = octocode_runtime_base::digest::json_sha256(&bound);
    if let Some(restart) = restart_if_stale(q, q.snapshot().filter(|_| offset > 0), &snapshot) {
        return Ok(restart);
    }
    let prefix = listing_prefix(paths, root);
    let deferred_detail = q.view() == StructureSearchView::Details
        && super::files::sort_key(&q.sort())
            != Some(crate::structure_search::files::SortKey::TotalLines);
    let flat = rows::lists_flat(&q.sort()).then(|| super::flat_prefix(paths, root));
    let form = PageForm {
        prefix,
        flat,
        view: q.view(),
    };
    let window = octocode_runtime_base::response::page_windows::row_window(response_window);
    let page = Page {
        q,
        walk: &walk,
        snapshot,
        form: &form,
        root,
        requested,
    };
    let (mut out, more) = page.fitted(
        window,
        (deferred_detail.then_some(paths), cancel, index_store),
        paths,
    )?;
    // A later page of this window reads the walk this one stored.
    if !stored && more {
        memo::put(page.snapshot.clone(), policy, paths, root, &walk);
    }
    let walk_flags = q.walk().under(paths.global_ignore());
    note_path_in_name_regex(&mut out, q);
    note_empty(&mut out, q, &walk.meta.uncovered, walk_flags);
    deepen_empty(&mut out, q, &walk.meta.uncovered)?;
    broaden_empty(&mut out, &q.broadening(), &walk.meta.uncovered)?;
    Ok(out)
}

/// One page of a walk's window: the rows from the query's row offset that
/// fit the row's window.
struct Page<'a, Q: Listing> {
    q: &'a Q,
    walk: &'a Walked,
    snapshot: String,
    form: &'a PageForm,
    root: &'a std::path::Path,
    requested: usize,
}

impl<Q: Listing> Page<'_, Q> {
    /// Rows of this window past the pages before this one.
    fn start(&self) -> usize {
        self.q.row_offset().min(self.walk.rows.len())
    }

    /// The page from the query's row offset holding as many rows as the
    /// response publishes within `window` chars
    /// ([`super::fit::rows_within`]), at least one, at most `limit`, and
    /// whether a page of this window follows it. `detail` reads the line
    /// counts of the rows the page may list.
    fn fitted(
        &self,
        window: usize,
        (detail, cancel, index_store): (
            Option<&PathPolicy>,
            &dyn CancellationCheck,
            Option<&dyn octocode_engine::search::trigram_index::IndexPersistence>,
        ),
        paths: &PathPolicy,
    ) -> Result<(Value, bool), ToolError> {
        let start = self.start();
        let rows = &self.walk.rows[start..];
        let candidates = super::fit::candidates(rows, self.form.view, window)
            .min(self.q.page_rows().unwrap_or(usize::MAX).max(1));
        let entries = rows::page_entries(
            &rows[..candidates.min(rows.len())],
            self.form.view,
            detail,
            cancel,
            index_store,
        )?;
        let asked = octocode_runtime_base::response::result::query_value(self.q);
        // The page may list every row left in the window: then it names no
        // next page of the window.
        let rest = entries.len() == rows.len();
        let shown = super::fit::rows_within(
            &entries,
            (self.form.flat.is_some(), rest),
            window,
            |count| {
                let page = self.build(&entries[..count], cancel)?;
                Ok(super::publish::published_chars(&page, paths, &asked))
            },
        )?;
        let more = start + shown < self.walk.rows.len();
        Ok((self.build(&entries[..shown], cancel)?, more))
    }

    /// The response for the page listing `entries`, the rows from
    /// [`Self::start`] as the view shows them.
    fn build(
        &self,
        entries: &[(String, String)],
        cancel: &dyn CancellationCheck,
    ) -> Result<Value, ToolError> {
        cancel.check().map_err(ToolError::cancelled)?;
        let (q, walk) = (self.q, self.walk);
        let total = walk.rows.len();
        let start = self.start();
        let shown = start..start + entries.len();
        let prefix = self.form.prefix.as_str();
        let flat = self.form.flat.as_ref();
        let cut = walk.cut(
            (q.row_offset(), shown.end),
            self.requested,
            q.early_exit(),
            (q.scan_offset(), q.walk_offset()),
            self.snapshot.clone(),
            prefix,
        );
        let files = rows::listed(entries, prefix, flat.map(|(prefix, _)| prefix.as_str()));
        // The listing's snapshot rides its continuations' cursors only: no
        // input takes it from the row.
        let mut out = json!({
            "path": prefix,
            "files": files,
        });
        // Flat entries outside the workspace are named from their tree's root,
        // which the row states as every local row does.
        if let Some((_, Some(tree))) = flat {
            out["root"] = json!(tree.to_string_lossy());
        }
        // Every page states its block; the response stage keeps it unless the
        // block is one complete first page (`response::pages::publish`'s
        // `complete`).
        // A window `next.nextPage` continues is not the listing's end: its
        // rows are what this window loaded, not the listing's total.
        let continues = cut.walk_lead().is_some();
        let has_more = cut.has_more() || continues;
        // A window of a listing walked whole counts the listing's rows, exactly;
        // its page count is known only once the later windows are cut, so it
        // states none.
        let ranking = cut.limit_cut && cut.whole_walk();
        // The walk left rows past this window when its row limit or its time
        // budget cut it: the rows are then what the window loaded, a floor of
        // the listing's (`countScope` below).
        let counted = if ranking { cut.matched() } else { total };
        let facts = octocode_runtime_base::response::pages::PageFacts::open(
            shown.start,
            shown.len(),
            has_more,
        )
        .with_total(counted)
        .out_of_range(cut.out_of_range());
        out["pagination"] = facts.to_value();
        if ranking {
            out["pagination"]["countScope"] = json!("complete");
        } else if continues || q.scan_offset() > 0 || q.walk_offset() > 0 {
            // A later window counts only what it loaded: stating that keeps the
            // block of its last page, which would otherwise read as one complete
            // first page and be dropped from the response.
            out["pagination"]["countScope"] = json!("loaded");
        }
        // A walk cut by time proved nothing about what it did not scan, and a
        // resumed walk-order window past every entry of its filters is no empty
        // listing; a sorted window that ended its walk ranked the whole scope.
        let whole_scope = q.walk_offset() == 0 || !super::files::is_traversal(&q.sort());
        if total == 0 && walk.meta.time_cut.is_none() && whole_scope && walk.meta.available == 0 {
            out["status"] = json!("empty");
        }
        let mut warnings = Vec::new();
        cut.finish(&mut out, q, &mut warnings);
        // A shown name with a secret replaced is redacted text, stated as every
        // tool states it.
        if walk.rows[shown].iter().any(|row| row.redacted) {
            warnings.push(octocode_runtime_base::security::redacted_mark());
        }
        // A sparse checkout holds only some of its repository: a listing of it
        // shows none of the rest.
        warnings.extend(octocode_tools_shared::clone_scope::sparse_miss::coverage(
            self.root,
        ));
        // The walk's summary, what it skipped and its retries describe the
        // whole listing: a window's first page states them once, and a sorted
        // walk states them when it ends (its paused windows carry them there).
        if q.row_offset() == 0 && walk.meta.time_window != super::cut::TimeWindow::Paused {
            walk.meta.disclose(&mut out, self.root, ranking)?;
            // An empty listing's zero totals restate its `files:[]` and its
            // `empty` status.
            if out["status"] == "empty"
                && out["summary"]
                    .as_object()
                    .is_some_and(|summary| summary.values().all(|count| count == 0))
                && let Some(fields) = out.as_object_mut()
            {
                fields.remove("summary");
            }
        }
        let (include, exclude) = q.globs();
        let query_notes =
            octocode_runtime_base::policy::include::parent_glob_warning(include, exclude)
                .into_iter()
                .collect();
        push_warnings(&mut out, query_notes, warnings);
        Ok(out)
    }
}
