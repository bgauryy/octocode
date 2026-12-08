//! Finding installed language servers, ranking a project's languages, and planning what to
//! offer.
//!
//! - [`find_server`] looks for one catalog server, in this order: the `[lsp]` command the user
//!   configured (it always wins, and is never silently replaced), the server home, the search
//!   path, toolchain detections (`rustup which rust-analyzer`, `xcrun --find sourcekit-lsp`),
//!   and last, only in a trusted folder, the project's own `node_modules/.bin` (that is the
//!   folder's code). A detection runs with standard input closed, an explicit program path, a
//!   short caller-owned bound, and a neutral working folder: `rustup which` would otherwise
//!   read the project's `rust-toolchain.toml`.
//! - [`project_languages`] ranks languages by their share of the files the app already listed,
//!   plus the build manifests that name them. Pure: no file is read.
//! - [`plan_offer`] turns the languages the caller chose (by its own threshold, see
//!   [`LanguageShare::qualifies`]) into offers: use a server that is present, install one with
//!   a recipe whose tools are present, or name the tools that are missing.

mod find;
mod languages;
mod offer;

pub use find::{DETECT_TIMEOUT, FindContext, Found, How, find_server, search_path, user_tool_dirs};
pub(crate) use find::{command_line, resolve_launch_program, runtime_search_path};
pub use languages::{LanguageShare, project_languages};
pub use offer::{
    Finder, Offer, OfferAction, SystemFinder, action_for_server, offer_for_file, plan_offer,
};

pub use crate::process::{installed_version, which};

#[cfg(test)]
mod tests;
