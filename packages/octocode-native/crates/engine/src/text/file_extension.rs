/// Canonical JavaScript/TypeScript family extensions (lowercase, no leading
/// dot). Single source of truth for every JS/TS dispatch in the crate — native
/// oxc symbols/references and the JS/TS content-view minifier both read this,
/// so the set never drifts between modules.
pub const JS_TS_EXTENSIONS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

/// The JavaScript (non-TypeScript) members of [`JS_TS_EXTENSIONS`]: the
/// extensions the JavaScript grammar parses.
pub const JS_EXTENSIONS: &[&str] = &["js", "jsx", "mjs", "cjs"];

/// The final component of `path`: after the last path separator of the
/// platform (`/` everywhere, `\\` too on Windows). On Unix `\\` is a legal
/// file-name byte, so `f\\g.rs` is one name.
pub fn basename(path: &str) -> &str {
    path.rsplit(std::path::is_separator).next().unwrap_or(path)
}

/// The extension of the path's basename ([`basename`]), the
/// one extension helper for the crate. A dotfile names its own extension
/// (`.bashrc` → `bashrc`); a dot in a directory name is never read; a name
/// without a dot gives `fallback`. `lowercase` folds case so `.TS` matches
/// `ts`.
pub fn extension_of(file_path: &str, lowercase: bool, fallback: &str) -> String {
    let basename = basename(file_path);

    let ext = if let Some(dotfile_ext) = basename.strip_prefix('.') {
        if dotfile_ext.contains('.') {
            basename
                .rsplit_once('.')
                .map(|(_, ext)| ext)
                .unwrap_or(fallback)
        } else {
            dotfile_ext
        }
    } else {
        basename
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .unwrap_or(fallback)
    };

    if lowercase {
        ext.to_lowercase()
    } else {
        ext.to_owned()
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────
#[cfg(test)]
mod tests;
