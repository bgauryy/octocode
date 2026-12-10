//! The UI renderer layer for tinyeditor: design tokens, shared controls, themes,
//! icons, bundled typefaces, OS font fallback, provider glyphs, and virtual lists.
//!
//! Depends only on `egui` and `std`; application I/O and domain types stay in `tiny-app`.

#![forbid(unsafe_code)]

pub mod design;
pub mod file_icons;
pub mod fonts;
pub mod icons;
pub mod input;
pub mod list;
pub mod providers;
pub mod scroll;
pub mod theme;
pub mod typeface;
