//! `octocode-engine` — the grammar-free engine primitives: text, walks and
//! text search, the graph-fact model, processes and budgets. The parse engines
//! over the grammars (signatures, minify, structural search, fact scans) are
//! `octocode-syntax`, above this crate.
//!
//! The runtime and CLI crates consume it as a plain Rust library.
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

pub mod contain;
pub mod cpu;
pub mod deep_stack;
pub mod digest;
pub mod error;
pub mod graph;
pub mod host;
pub mod json_size;
pub mod memory;
pub mod num;
pub mod process;
pub mod process_env;
pub mod scan_budget;
pub mod search;
pub mod stamp;
pub mod symbol_kind;
#[cfg(test)]
pub(crate) mod test_support;
pub mod text;
pub mod types;
