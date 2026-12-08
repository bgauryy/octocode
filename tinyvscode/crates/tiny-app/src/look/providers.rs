//! Use the executable's brand on CLI profiles. A custom API may speak any provider's wire.
use std::borrow::Cow;
use std::path::Path;
use tiny_config::{AgentKind, AgentProfile};

pub(crate) fn cli_label<'a>(label: &'a str, program: Option<&str>) -> Cow<'a, str> {
    let basename = program
        .and_then(|p| Path::new(p).file_name()?.to_str())
        .unwrap_or("");
    let name = basename
        .strip_suffix(".exe")
        .or_else(|| basename.strip_suffix(".cmd"))
        .unwrap_or(basename);
    let icon = match name {
        "claude" => '\u{e100}',
        "codex" => '\u{e101}',
        "agent" | "cursor-agent" | "cursor" => '\u{e102}',
        "gemini" => '\u{e103}',
        _ => return Cow::Borrowed(label),
    };
    Cow::Owned(format!("{icon}  {label}"))
}

pub(crate) fn profile_label<'a>(name: &'a str, profile: Option<&AgentProfile>) -> Cow<'a, str> {
    cli_label(
        name,
        profile
            .filter(|p| p.kind != AgentKind::Api)
            .and_then(|p| p.program.as_deref()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn badges_follow_the_executable_and_custom_endpoints_keep_their_own_name() {
        for (command, glyph) in [
            ("/usr/local/bin/claude", '\u{e100}'),
            ("codex.exe", '\u{e101}'),
            ("cursor-agent", '\u{e102}'),
            ("gemini.cmd", '\u{e103}'),
        ] {
            assert!(cli_label("My agent", Some(command)).starts_with(glyph));
        }
        let api = AgentProfile {
            kind: AgentKind::Api,
            program: Some("codex".into()),
            ..AgentProfile::default()
        };
        assert_eq!(profile_label("Research", Some(&api)), "Research");
        assert_eq!(cli_label("Mine", Some("my-cli")), "Mine");
    }
}
