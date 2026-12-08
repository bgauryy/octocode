//! The icon beside a file name: a glyph for the kind of file and a color for its language.
//!
//! The glyphs are codicons from the subset [`crate::look::typeface`] bundles, the same
//! family as the button symbols. The color is one of the theme's terminal colors, so it suits every theme.

use std::path::Path;

/// One of the theme's terminal colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    /// The dimmed text color: files with nothing to say about themselves.
    Dim,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
}

impl Tint {
    /// The index of the color in the terminal palette's 16 ANSI colors; `None` for [`Tint::Dim`].
    pub fn ansi(self) -> Option<usize> {
        match self {
            Self::Dim => None,
            Self::Red => Some(1),
            Self::Green => Some(2),
            Self::Yellow => Some(3),
            Self::Blue => Some(4),
            Self::Magenta => Some(5),
            Self::Cyan => Some(6),
        }
    }
}

pub const CODE: &str = "\u{eae9}"; // file-code
pub const TEXT: &str = "\u{ea7b}"; // symbol-file
pub const CONFIG: &str = "\u{eb51}"; // settings-gear
pub const IMAGE: &str = "\u{eaea}"; // file-media
pub const LOCK: &str = "\u{ea75}"; // lock
pub const PACKAGE: &str = "\u{eb29}"; // package
pub const SHELL: &str = "\u{ea85}"; // terminal
pub const WEB: &str = "\u{eb01}"; // globe
pub const DATA: &str = "\u{ea8b}"; // symbol-namespace ({})
pub const BOOK: &str = "\u{eaa4}"; // book
pub const MEDIA: &str = "\u{ec1b}"; // music
pub const ARCHIVE: &str = "\u{eaef}"; // file-zip

/// Every glyph above, for the test that the bundled fonts have them.
#[cfg(test)]
const ALL: &[&str] = &[
    CODE, TEXT, CONFIG, IMAGE, LOCK, PACKAGE, SHELL, WEB, DATA, BOOK, MEDIA, ARCHIVE,
];

/// Whole file names that say more than their extension.
const BY_NAME: &[(&str, &str, Tint)] = &[
    ("cargo.toml", PACKAGE, Tint::Red),
    ("cargo.lock", LOCK, Tint::Dim),
    ("package.json", PACKAGE, Tint::Green),
    ("package-lock.json", LOCK, Tint::Dim),
    ("yarn.lock", LOCK, Tint::Dim),
    ("pnpm-lock.yaml", LOCK, Tint::Dim),
    ("go.mod", PACKAGE, Tint::Cyan),
    ("go.sum", LOCK, Tint::Dim),
    ("makefile", SHELL, Tint::Green),
    ("dockerfile", PACKAGE, Tint::Blue),
    ("license", BOOK, Tint::Yellow),
    ("readme.md", BOOK, Tint::Blue),
    (".gitignore", CONFIG, Tint::Red),
    (".gitattributes", CONFIG, Tint::Red),
    (".env", LOCK, Tint::Yellow),
];

/// Extensions, grouped by the icon and color they share.
const BY_EXTENSION: &[(&[&str], &str, Tint)] = &[
    (&["rs"], CODE, Tint::Red),
    (&["js", "jsx", "mjs", "cjs"], CODE, Tint::Yellow),
    (&["ts", "tsx"], CODE, Tint::Blue),
    (&["py", "pyi"], CODE, Tint::Cyan),
    (&["go"], CODE, Tint::Cyan),
    (&["c", "h", "cc", "cpp", "hpp", "m", "mm"], CODE, Tint::Blue),
    (
        &["java", "kt", "kts", "scala", "swift", "cs"],
        CODE,
        Tint::Magenta,
    ),
    (&["rb", "lua", "php", "pl"], CODE, Tint::Red),
    (
        &["sh", "bash", "zsh", "fish", "ps1", "bat"],
        SHELL,
        Tint::Green,
    ),
    (
        &["html", "htm", "css", "scss", "less", "vue", "svelte"],
        WEB,
        Tint::Magenta,
    ),
    (
        &[
            "json", "jsonc", "toml", "yaml", "yml", "ini", "conf", "cfg", "xml",
        ],
        CONFIG,
        Tint::Yellow,
    ),
    (&["md", "markdown", "mdx", "rst", "adoc"], BOOK, Tint::Blue),
    (&["txt", "log"], TEXT, Tint::Dim),
    (
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"],
        IMAGE,
        Tint::Magenta,
    ),
    (&["pdf"], BOOK, Tint::Red),
    (&["csv", "tsv", "sql", "db", "sqlite"], DATA, Tint::Green),
    (
        &["mp3", "wav", "ogg", "mp4", "mov", "webm"],
        MEDIA,
        Tint::Magenta,
    ),
    (
        &["zip", "tar", "gz", "tgz", "xz", "7z", "vsix", "wasm"],
        ARCHIVE,
        Tint::Yellow,
    ),
    (&["lock"], LOCK, Tint::Dim),
];

/// The glyph and color for a file, by its name and extension. A file nothing is known about
/// gets the plain document in the dim color.
pub fn file_icon(path: &Path) -> (&'static str, Tint) {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if let Some((_, icon, tint)) = BY_NAME.iter().find(|(known, _, _)| *known == name) {
        return (icon, *tint);
    }
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    BY_EXTENSION
        .iter()
        .find(|(extensions, _, _)| extensions.contains(&extension))
        .map_or((TEXT, Tint::Dim), |(_, icon, tint)| (icon, *tint))
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use super::*;

    #[test]
    fn every_file_icon_has_a_glyph_in_the_bundled_fonts() {
        let ctx = crate::look::typeface::test_context();
        // One empty frame loads the fonts. Its texture updates have no renderer to go to.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for icon in ALL {
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, icon)),
                "no glyph for {icon}"
            );
        }
    }

    #[test]
    fn names_win_over_extensions_and_case_is_ignored() {
        assert_eq!(file_icon(Path::new("src/main.rs")), (CODE, Tint::Red));
        assert_eq!(file_icon(Path::new("Cargo.toml")), (PACKAGE, Tint::Red));
        assert_eq!(file_icon(Path::new("other.toml")), (CONFIG, Tint::Yellow));
        assert_eq!(file_icon(Path::new("a/README.MD")), (BOOK, Tint::Blue));
        assert_eq!(file_icon(Path::new("photo.JPG")), (IMAGE, Tint::Magenta));
        assert_eq!(file_icon(Path::new("Makefile")), (SHELL, Tint::Green));
        // Nothing known: the plain document.
        assert_eq!(file_icon(Path::new("mystery")), (TEXT, Tint::Dim));
        assert_eq!(
            file_icon(Path::new("archive.tar.gz")),
            (ARCHIVE, Tint::Yellow)
        );
    }

    #[test]
    fn each_extension_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (extensions, _, _) in BY_EXTENSION {
            for extension in *extensions {
                assert!(seen.insert(extension), "{extension} is listed twice");
            }
        }
        assert_eq!(Tint::Dim.ansi(), None);
        assert_eq!(Tint::Red.ansi(), Some(1));
    }
}
