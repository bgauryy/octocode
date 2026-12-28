//! The code every tool family shares, organized into four domains without
//! naming any tool:
//!
//! - **Walk & Scope**: [`clone_scope`], [`empty_walk`], [`import_resolution`],
//!   [`test_code`], [`workspace_walk`], plus the root walk builders
//!   ([`pruned_walk`], [`pruned_walk_under`], [`pruned_walk_in`],
//!   [`package_walk`], [`display_name`]).
//! - **Source & Redaction**: [`ast_rule`], [`declarations`], [`judged_rows`],
//!   [`line_spans`], [`source`], [`source_view`].
//! - **Row & Page Shaping**: [`match_keys`], [`page_memo`], [`same_line`],
//!   [`structure_rows`], [mod@variant_field].
//! - **Recovery Leads & Process**: [`bounded_process`], [`leads`],
//!   [`root_read`], [`workers`].

// Numeric conversions are explicit (`try_from` with a stated outcome): a
// lossy `as` cast fails CI (`-D warnings`). Tests may cast fixture values.
#![cfg_attr(
    not(test),
    warn(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]
// Library output reaches people through its callers or the `octocode_io::notice`
// owner, never stray stdout/stderr prints; deliberate sites carry `#[expect]`.
#![deny(clippy::print_stdout, clippy::print_stderr)]

// ── Walk & Scope ─────────────────────────────────────────────────────────────

// Sparse-checkout scope and out-of-scope diagnostics for `ghCloneRepo` trees.
pub mod clone_scope;
// Skip-cause accounting and recovery flag hints when a local walk is empty.
pub mod empty_walk;
// Project import placement (`tsconfig`, workspaces, Python roots, C includes).
pub mod import_resolution;
// Shared test-code classification (paths, Rust test mounts, `#[cfg(test)]`).
pub mod test_code;
/// Watch-proven workspace directory snapshot shared across local tools.
pub mod workspace_walk;

// ── Source & Redaction ───────────────────────────────────────────────────────

/// Structural AST rule parsing shared by code-shape search and graph scans.
pub mod ast_rule;
// Single-file declaration extraction cached by text digest.
pub mod declarations;
// Whole-file secret-redaction judgment from which row snippets are sliced.
pub mod judged_rows;
/// 1-based line-span arithmetic and window bounds.
pub mod line_spans;
/// Bounded regular-file source reads and UTF-8 decoding.
pub mod source;
/// Shared `content`, `compact`, and `symbols` renderer over fetched source text.
pub mod source_view;

// ── Row & Page Shaping ───────────────────────────────────────────────────────

/// Structured JSON/TOML key-path attribution for matched lines.
pub mod match_keys;
// Retained continuation-page memoization keyed by issued cursor state.
pub mod page_memo;
// Column-disambiguation tracking for repeated line and text hits.
pub mod same_line;
// Split between filesystem-listing (`tree`, `files`) and code-shape queries.
pub mod structure_rows;
// Shared-field accessors across generated per-operation query enums.
pub mod variant_field;

// ── Recovery Leads & Process ─────────────────────────────────────────────────

// Deadline-, output-, and environment-bounded subprocess execution.
pub mod bounded_process;
/// Typed executable follow-up and recovery tool-call builders.
pub mod leads;
/// Entry-point file ranking for directory-listing follow-up reads.
pub mod root_read;
// Request-fair per-query worker fan-out sizing.
pub mod workers;

#[cfg(test)]
mod process_fixture;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

/// An empty registry cannot be repaired by changing a selector or a glob.
pub fn empty_registry_hint(
    registry: octocode_syntax::signatures::languages::RegistryView<'_>,
) -> Option<&'static str> {
    registry.entries().next().is_none().then_some(
        "This build has no structural grammars. Use a build with --all-grammars or search text with localSearch and localFetch.",
    )
}

/// The final component of `path` (lossy UTF-8), or "" when it has none.
pub fn display_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The engine walk a tool's own file walk builds: the default ignore policy
/// (ignore rules honored, dot entries skipped), never descending into a
/// directory the one default prune leaves out, nor into the credential
/// stores or the tool's `extra` names ([`octocode_runtime_base::policy::prune::OwnWalk`];
/// the root itself is always walked).
pub fn pruned_walk(
    root: &std::path::Path,
    extra: impl IntoIterator<Item = String>,
    global: octocode_engine::search::walk::GlobalIgnore,
) -> ignore::WalkBuilder {
    pruned_walk_under(
        root,
        true,
        extra,
        (octocode_engine::types::IgnorePolicy::default(), global),
    )
}

/// [`pruned_walk`] with the default prune lifted when `defaults` is false
/// (the credential stores stay out) and under an explicit ignore policy; the
/// default prunes still apply, so `node_modules`, build output and credential
/// stores stay out whatever the policy admits.
pub fn pruned_walk_under(
    root: &std::path::Path,
    defaults: bool,
    extra: impl IntoIterator<Item = String>,
    rules: (
        octocode_engine::types::IgnorePolicy,
        octocode_engine::search::walk::GlobalIgnore,
    ),
) -> ignore::WalkBuilder {
    pruned_walk_in(root, defaults, extra, rules, |_| true)
}

/// [`pruned_walk_under`] that also enters only the entries `keep` admits (a
/// walk has one entry filter, so the prune, the call's global ignore rules
/// (carried by its [`PathPolicy`], asked per repository) and a tool's own
/// rule compose here): a tool's rule such as "nested packages are their own"
/// never walks around the prune.
///
/// [`PathPolicy`]: octocode_runtime_base::policy::path::PathPolicy
pub fn pruned_walk_in(
    root: &std::path::Path,
    defaults: bool,
    extra: impl IntoIterator<Item = String>,
    (policy, global): (
        octocode_engine::types::IgnorePolicy,
        octocode_engine::search::walk::GlobalIgnore,
    ),
    keep: impl Fn(&ignore::DirEntry) -> bool + Send + Sync + 'static,
) -> ignore::WalkBuilder {
    let prune = octocode_runtime_base::policy::prune::OwnWalk::with_defaults(
        root,
        defaults,
        extra,
        global.clone(),
    );
    let (mut walk, global) =
        octocode_engine::search::walk::walk_builder_under(root, policy, global, None);
    walk.filter_entry(move |entry| {
        !prune.prunes(
            entry.path(),
            entry.file_type().is_some_and(|kind| kind.is_dir()),
        ) && !global.hides_entry(entry)
            && keep(entry)
    });
    walk
}

/// The walk of one Cargo package's own files: [`pruned_walk`] under no
/// global ignore rules (what a package compiles is no user's choice) that
/// does not enter a nested package (a directory under `package` holding its own
/// `Cargo.toml` is a package of its own).
pub fn package_walk(package: &std::path::Path) -> ignore::WalkBuilder {
    let root = package.to_path_buf();
    pruned_walk_in(
        package,
        true,
        [],
        (
            octocode_engine::types::IgnorePolicy::default(),
            octocode_engine::search::walk::GlobalIgnore::NONE,
        ),
        move |entry| {
            entry.path() == root
                || !entry.file_type().is_some_and(|kind| kind.is_dir())
                || !entry.path().join("Cargo.toml").is_file()
        },
    )
}
