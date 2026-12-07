//! Where the OS keeps fonts: the candidate files, in the order they are probed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn is_last_resort_font(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("LastResort.otf")
                || name.eq_ignore_ascii_case("LastResort.ttf")
        })
}

pub(super) fn collect_system_font_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf| {
        if !is_last_resort_font(&p) && p.is_file() && seen.insert(p.clone()) {
            out.push(p);
        }
    };

    #[cfg(target_os = "macos")]
    {
        // Ordered from smallest script-dedicated system fonts first to comprehensive CJK/Unicode
        // collections, plus user-installed fonts (e.g. Nerd Fonts) at the end.
        for fixed in [
            "/System/Library/Fonts/Apple Color Emoji.ttc",
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Monaco.ttf",
            "/System/Library/Fonts/ArialHB.ttc",
            "/System/Library/Fonts/SFHebrew.ttf",
            "/System/Library/Fonts/GeezaPro.ttc",
            "/System/Library/Fonts/SFArabic.ttf",
            "/System/Library/Fonts/Kohinoor.ttc",
            "/System/Library/Fonts/Supplemental/Devanagari Sangam MN.ttc",
            "/System/Library/Fonts/Thonburi.ttc",
            "/System/Library/Fonts/Apple Symbols.ttf",
            "/System/Library/Fonts/Supplemental/Symbols.ttf",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ] {
            push(PathBuf::from(fixed));
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            scan_font_dir(&home.join("Library/Fonts"), 2, &mut push);
        }
        scan_font_dir(Path::new("/Library/Fonts"), 2, &mut push);
        scan_font_dir(
            Path::new("/System/Library/Fonts/Supplemental"),
            1,
            &mut push,
        );
    }

    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let fonts = windir.join("Fonts");
        for preferred in [
            "seguiemj.ttf",
            "cascadiamono.ttf",
            "consola.ttf",
            "seguisym.ttf",
            "arial.ttf",
            "tahoma.ttf",
            "nirmala.ttf",
            "leelawui.ttf",
            "msyh.ttc",
            "msgothic.ttc",
            "malgun.ttf",
        ] {
            push(fonts.join(preferred));
        }
        scan_font_dir(&fonts, 1, &mut push);
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            scan_font_dir(
                &PathBuf::from(local).join("Microsoft/Windows/Fonts"),
                1,
                &mut push,
            );
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for dir in ["/usr/share/fonts", "/usr/local/share/fonts"] {
            scan_font_dir(Path::new(dir), 3, &mut push);
        }
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            scan_font_dir(&home.join(".local/share/fonts"), 3, &mut push);
            scan_font_dir(&home.join(".fonts"), 3, &mut push);
        }
        out.sort_by_key(|p| linux_font_rank(p));
    }

    out
}

fn scan_font_dir(dir: &Path, depth: usize, push: &mut impl FnMut(PathBuf)) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_font_dir(&path, depth - 1, push);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                ext.eq_ignore_ascii_case("ttf")
                    || ext.eq_ignore_ascii_case("otf")
                    || ext.eq_ignore_ascii_case("ttc")
            })
        {
            push(path);
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_font_rank(path: &Path) -> u8 {
    let lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if lower.contains("notocoloremoji") || lower.contains("emoji") {
        0
    } else if lower.contains("notosansmono") || lower.contains("dejavusansmono") {
        1
    } else if lower.contains("cjk") || lower.contains("notosans") || lower.contains("dejavusans") {
        2
    } else if lower.contains("symbol") || lower.contains("nerd") {
        3
    } else {
        4
    }
}
