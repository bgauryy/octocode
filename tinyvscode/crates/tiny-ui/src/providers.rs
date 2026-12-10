//! Provider brand glyphs for CLI agent executables and API endpoints, from the bundled
//! `providers.ttf` subset.

use std::borrow::Cow;
use std::path::Path;

pub const CLAUDE: &str = "\u{e100}";
pub const CODEX: &str = "\u{e101}";
pub const CURSOR: &str = "\u{e102}";
pub const GEMINI: &str = "\u{e103}";
pub const GOOGLE: &str = "\u{e104}";
/// The xAI mark, shown for profiles on xAI's API (no CLI executable maps to it).
pub const XAI: &str = "\u{e105}";
pub const OPENCODE: &str = "\u{e106}";

/// Prefixes `label` with the provider's glyph when `program` matches a known CLI executable.
pub fn cli_label<'a>(label: &'a str, program: Option<&str>) -> Cow<'a, str> {
    executable_icon(program).map_or(Cow::Borrowed(label), |icon| {
        Cow::Owned(format!("{icon}  {label}"))
    })
}

/// The provider glyph for a CLI executable path or name, if recognized.
pub fn executable_icon(program: Option<&str>) -> Option<&'static str> {
    let basename = Path::new(program?).file_name()?.to_str()?;
    let name = basename
        .strip_suffix(".exe")
        .or_else(|| basename.strip_suffix(".cmd"))
        .unwrap_or(basename);
    match name {
        "claude" | "claude-agent-acp" => Some(CLAUDE),
        "codex" | "codex-acp" => Some(CODEX),
        "agent" | "cursor-agent" | "cursor" => Some(CURSOR),
        "gemini" => Some(GEMINI),
        "agy" => Some(GOOGLE),
        "opencode" => Some(OPENCODE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_follow_the_executable_and_unknown_commands_keep_their_own_name() {
        for (command, glyph) in [
            ("/usr/local/bin/claude", CLAUDE),
            ("codex.exe", CODEX),
            ("cursor-agent", CURSOR),
            ("gemini.cmd", GEMINI),
            ("agy", GOOGLE),
            ("opencode", OPENCODE),
        ] {
            assert_eq!(executable_icon(Some(command)), Some(glyph));
            assert!(cli_label("My agent", Some(command)).starts_with(glyph));
        }
        assert_eq!(executable_icon(Some("my-cli")), None);
        assert_eq!(cli_label("Mine", Some("my-cli")), "Mine");
        assert_eq!(cli_label("Mine", None), "Mine");
    }

    #[test]
    fn every_provider_glyph_is_in_the_bundled_fonts() {
        let ctx = crate::typeface::test_context();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for glyph in [CLAUDE, CODEX, CURSOR, GEMINI, GOOGLE, XAI] {
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, glyph)),
                "no glyph for {glyph}"
            );
        }
    }
}
