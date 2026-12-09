//! The `egui` font provider: on a missing glyph, the first OS face that covers it, extracted
//! alone and installed once.

use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::epaint::text::{
    FallbackRequest, FontData, FontFamily, FontInsert, FontPriority, FontProvider, InsertFontFamily,
};

use super::discover::{collect_system_font_candidates, is_last_resort_font};
use super::sfnt::{extract_single_face, probe_file_for_char};

#[derive(Default)]
struct ProviderState {
    /// Faces `(path, face_index)` already handed back to `epaint`, avoiding duplicate inserts.
    installed_faces: HashSet<(PathBuf, u32)>,
    /// Lazily collected candidate system + user font paths.
    candidate_paths: Option<Vec<PathBuf>>,
}

/// Discovers and extracts compact single-face fallback fonts from the OS on demand for
/// missing Unicode scripts and color emojis.
#[derive(Default)]
pub struct OsFontProvider {
    state: Mutex<ProviderState>,
}

impl OsFontProvider {
    pub fn new() -> Self {
        Self::default()
    }
}

/// The face of `path` that covers `ch` and is not installed yet, as a font to insert.
fn try_install_from_path(
    state: &mut ProviderState,
    path: &Path,
    ch: char,
    cmap_scratch: &mut Vec<u8>,
) -> Option<FontInsert> {
    if is_last_resort_font(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let face_index =
        probe_file_for_char(&mut file, ch, &state.installed_faces, path, cmap_scratch)?;
    let font_bytes = extract_single_face(&mut file, face_index)?;
    state
        .installed_faces
        .insert((path.to_path_buf(), face_index));

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("os-fallback");
    let name = format!("os-{stem}-{face_index}");
    let data = FontData::from_blob(Arc::new(font_bytes), 0);
    let families = vec![
        InsertFontFamily {
            family: FontFamily::Monospace,
            priority: FontPriority::Lowest,
        },
        InsertFontFamily {
            family: FontFamily::Proportional,
            priority: FontPriority::Lowest,
        },
    ];
    Some(FontInsert::new(&name, data, families))
}

impl FontProvider for OsFontProvider {
    #[cold]
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let ch = request.cluster.chars().next()?;
        if ch.is_control() || ch == '\u{FFFD}' {
            return None;
        }

        let mut state = self.state.lock().ok()?;
        let candidates = state
            .candidate_paths
            .get_or_insert_with(collect_system_font_candidates)
            .clone();

        // Check color-emoji fonts first for emoji codepoints so color glyphs win over
        // monochrome symbol outlines; check non-emoji fonts first for text scripts.
        let prefer_emoji = is_likely_emoji(ch);
        let mut cmap_scratch = Vec::new();
        for pass in 0..2 {
            for path in &candidates {
                let path_is_emoji = looks_like_emoji_font_path(path);
                if prefer_emoji && ((pass == 0) != path_is_emoji) {
                    continue;
                }
                if !prefer_emoji && pass == 0 && path_is_emoji {
                    continue;
                }
                if let Some(insert) = try_install_from_path(&mut state, path, ch, &mut cmap_scratch)
                {
                    return Some(insert);
                }
            }
        }
        None
    }
}

pub fn is_likely_emoji(ch: char) -> bool {
    let cp = u32::from(ch);
    matches!(
        cp,
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2300..=0x23FF | 0x2B50..=0x2B55 | 0xFE0F
    )
}

fn looks_like_emoji_font_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            lower.contains("emoji") || lower.contains("seguiemj")
        })
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn safe_os_font_provider_and_color_emoji_resolve_all_scripts() {
        use std::sync::Arc;

        use super::OsFontProvider;
        use crate::fonts::ColorEmojiFont;

        let emoji_font = ColorEmojiFont::open_system().expect("Apple Color Emoji sbix");
        for ch in ['🚀', '😀', '🔥'] {
            let png = emoji_font
                .glyph_png(ch)
                .unwrap_or_else(|| panic!("expected color bitmap for {ch}"));
            // A PNG file: its signature, then a header chunk with a size of at least 32x32.
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n") && &png[12..16] == b"IHDR");
            let side =
                |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
            assert!(
                side(16) >= 32 && side(20) >= 32,
                "{ch}: {}x{}",
                side(16),
                side(20)
            );
            // Color type 6 is RGBA: a picture in color, not a mask.
            assert_eq!(png[25], 6, "expected an RGBA bitmap for {ch}");
        }

        let ctx = crate::typeface::test_context();
        ctx.add_font_provider(Arc::new(OsFontProvider::new()));
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();

        let mono = egui::FontId::monospace(13.0);
        for sample in [
            "שלום",
            "مرحبا",
            "你好",
            "日本語",
            "한국어",
            "Привет",
            "नमस्ते",
            "สวัสดี",
        ] {
            let _ = ctx
                .fonts_mut(|f| f.layout_no_wrap(sample.into(), mono.clone(), egui::Color32::WHITE));
            let mut step = ctx.run_ui(egui::RawInput::default(), |_| {});
            step.textures_delta.clear();
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&mono, sample)),
                "expected OS font fallback to cover {sample:?}"
            );
        }
    }
}
