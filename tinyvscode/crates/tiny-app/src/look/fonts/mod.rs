//! On-demand native OS font fallback provider (`egui::FontProvider`), written in 100% safe
//! Rust (`#![forbid(unsafe_code)]`) with zero extra dependencies.
//!
//! Bundled fonts cover Latin, basic arrows and monochrome symbols, but lack CJK, Hebrew,
//! Arabic, Indic, Thai and color emoji glyphs. [`OsFontProvider`] probes candidate system
//! font files via `Seek` + `Read` (`cmap` only, a few KiB per candidate) without loading
//! non-matching files into memory. When a `.ttc` collection matches, only the single needed
//! face is extracted (and oversized `sbix` bitmap tables such as `Apple Color Emoji.ttc`'s
//! `160px` strikes are trimmed to terminal-sized strikes `<= 64 ppem`), cutting memory from
//! `~183 MiB` down to `~10 MiB`.
//!
//! Modules: `provider` (the fallback provider), `discover` (where the OS keeps fonts), `sfnt`
//! (reading and extracting faces), `cmap` (code point coverage), `emoji` (color emoji bitmaps).

#![forbid(unsafe_code)]

mod cmap;
mod discover;
mod emoji;
mod provider;
mod sfnt;

pub use emoji::ColorEmojiFont;
pub use provider::{OsFontProvider, is_likely_emoji};

/// Maximum single-face font size accepted (`64 MiB` after face extraction / `sbix` trim).
const MAX_EXTRACTED_FACE_BYTES: usize = 64 << 20;
/// Maximum `cmap` table size read while probing a font file (`4 MiB`).
const MAX_CMAP_BYTES: usize = 4 << 20;
/// Maximum faces inspected inside a TrueType Collection (`.ttc`).
const MAX_TTC_FACES: u32 = 64;
/// Maximum `numTables` accepted in a single OpenType face directory.
const MAX_SFNT_TABLES: u16 = 128;
