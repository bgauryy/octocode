//! Finding installed language servers, ranking a project's languages, and planning what to
//! offer.
//!
//! - [`find_server`] looks for one catalog server, in this order: the `[lsp]` command the user
//!   configured (it always wins, and is never silently replaced), the server home, the search
//!   path, toolchain detections (`rustup which rust-analyzer`, `xcrun --find sourcekit-lsp`),
//!   and last, only in a trusted folder, the project's own `node_modules/.bin` (that is the
//!   folder's code). A detection runs with standard input closed, an explicit program path, a
//!   short caller-owned bound, and a neutral working folder: `rustup which` would otherwise
//!   read the project's `rust-toolchain.toml`. A detection's answer is remembered on disk and
//!   reused while the tool is unchanged. When the caller allows it ([`FindContext::login_shell`])
//!   a server found nowhere else is looked up on the login shell's `PATH`, read once in the
//!   background and cached on disk.
//! - Lookups never start a subprocess for `which`: each search folder is listed once and the
//!   listing reused while the folder is unchanged, and each folder list is per OS (a stat in
//!   another OS's folder can be slow: `/home` is an automount on macOS).
//! - [`project_languages`] ranks languages by their share of the files the app already listed,
//!   plus the build manifests that name them. Pure: no file is read.
//! - [`plan_offer`] turns the languages the caller chose (by its own threshold, see
//!   [`LanguageShare::qualifies`]) into offers: use a server that is present, install one with
//!   a recipe whose tools are present, or name the tools that are missing.

mod find;
mod languages;
mod offer;
mod places;
mod remembered;
mod rustup;
mod shell_path;

pub use find::{DETECT_TIMEOUT, FindContext, Found, How, find_server, search_path};
pub use rustup::rustup_home;
pub(crate) use find::{command_line, resolve_launch_program, runtime_search_path};
pub use languages::{LanguageShare, project_languages};
pub use offer::{
    Finder, Offer, OfferAction, SystemFinder, action_for_server, offer_for_file, plan_offer,
};
pub use places::user_tool_dirs;

pub use crate::process::{installed_version, which};

#[cfg(test)]
mod tests;
