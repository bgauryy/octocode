//! `octocode-syntax` — the parse engines over the tree-sitter grammars and
//! oxc: declaration signatures and graph facts (`signatures`), compact views
//! (`minify`), structural (AST) search (`structural`) and graph-fact scans
//! (`fact_scan`). The grammar-free primitives they build on are
//! `octocode-engine`.
// The workspace lint floor applies (Cargo.toml `[lints] workspace = true`).
// This library adds one rule the CLI host cannot share: output goes through
// its callers, never to stdout/stderr.
#![deny(clippy::print_stdout, clippy::print_stderr)]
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

pub mod fact_scan;
pub mod grammar;
pub mod minify;
pub mod signatures;
pub mod structural;
