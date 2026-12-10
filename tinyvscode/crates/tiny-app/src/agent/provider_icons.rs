//! Maps configured agent profiles to their CLI provider glyph from `tiny_ui::providers`.

use std::borrow::Cow;

use tiny_core::config::{AgentKind, AgentProfile, ApiPreset};
use tiny_ui::providers::{CODEX, executable_icon};

pub(crate) fn profile_icon(profile: &AgentProfile) -> Option<&'static str> {
    match profile.kind {
        AgentKind::Api => match ApiPreset::of(profile)? {
            ApiPreset::ANTHROPIC => Some(tiny_ui::providers::CLAUDE),
            ApiPreset::GEMINI => Some(tiny_ui::providers::GEMINI),
            ApiPreset::OPENAI => Some(CODEX),
            ApiPreset::XAI => Some(tiny_ui::providers::XAI),
            ApiPreset::OPENCODE => Some(tiny_ui::providers::OPENCODE),
            _ => None,
        },
        AgentKind::Codex => Some(CODEX),
        AgentKind::Terminal | AgentKind::Acp => executable_icon(profile.program.as_deref()),
    }
}

pub(crate) fn profile_label<'a>(name: &'a str, profile: Option<&AgentProfile>) -> Cow<'a, str> {
    profile
        .and_then(profile_icon)
        .map_or(Cow::Borrowed(name), |icon| {
            Cow::Owned(format!("{icon}  {name}"))
        })
}

#[cfg(test)]
mod tests {
    use tiny_ui::providers::{CLAUDE, CURSOR, GEMINI, XAI};

    use super::*;

    #[test]
    fn api_badges_use_the_endpoint_host_not_an_arbitrary_profile_name() {
        let lookalike = |preset: ApiPreset| format!("https://{}.example.org/v1", preset.host());
        for (endpoint, expected) in [
            (ApiPreset::ANTHROPIC.base_url.to_owned(), Some(CLAUDE)),
            (ApiPreset::GEMINI.base_url.to_owned(), Some(GEMINI)),
            (ApiPreset::OPENAI.base_url.to_owned(), Some(CODEX)),
            (ApiPreset::XAI.base_url.to_owned(), Some(XAI)),
            (
                ApiPreset::OPENCODE.base_url.to_owned(),
                Some(tiny_ui::providers::OPENCODE),
            ),
            (lookalike(ApiPreset::OPENCODE), None),
            (lookalike(ApiPreset::ANTHROPIC), None),
            (lookalike(ApiPreset::XAI), None),
        ] {
            let profile = AgentProfile {
                kind: AgentKind::Api,
                base_url: Some(endpoint),
                ..AgentProfile::default()
            };
            assert_eq!(profile_icon(&profile), expected);
        }
    }

    #[test]
    fn badges_follow_the_profile_kind_and_api_profiles_keep_their_own_name() {
        let api = AgentProfile {
            kind: AgentKind::Api,
            program: Some("codex".into()),
            ..AgentProfile::default()
        };
        assert_eq!(profile_label("Research", Some(&api)), "Research");

        let codex = AgentProfile {
            kind: AgentKind::Codex,
            ..AgentProfile::default()
        };
        assert_eq!(profile_icon(&codex), Some(CODEX));
        assert!(profile_label("Codex", Some(&codex)).starts_with(CODEX));

        for (program, glyph) in [
            ("/usr/local/bin/claude", CLAUDE),
            ("codex.exe", CODEX),
            ("cursor-agent", CURSOR),
            ("gemini.cmd", GEMINI),
        ] {
            let acp = AgentProfile {
                kind: AgentKind::Acp,
                program: Some(program.into()),
                ..AgentProfile::default()
            };
            assert_eq!(profile_icon(&acp), Some(glyph));
        }

        let unknown = AgentProfile {
            kind: AgentKind::Terminal,
            program: Some("my-cli".into()),
            ..AgentProfile::default()
        };
        assert_eq!(profile_label("Mine", Some(&unknown)), "Mine");
    }
}
