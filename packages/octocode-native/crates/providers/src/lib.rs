//! The network providers the tools reach: GitHub authentication, login and
//! credential storage (`github`), the classification provider
//! (`classification`), the shared HTTP clients (`client_pool`) and saved
//! provider answers (`saved_answers`). The layers below them are
//! `octocode-runtime-base`.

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

pub mod classification;
pub mod client_pool;
pub mod github;
#[cfg(test)]
mod process_fixture;
pub mod saved_answers;
pub mod scan;
pub use client_pool::RuntimeClients;
