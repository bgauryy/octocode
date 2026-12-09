//! Maps configured agent profiles to their CLI provider glyph from `tiny_ui::providers`.

use std::borrow::Cow;

use tiny_core::config::{AgentKind, AgentProfile};
use tiny_ui::providers::{CODEX, executable_icon};

pub(crate) fn profile_icon(profile: &AgentProfile) -> Option<&'static str> {
    match profile.kind {
        AgentKind::Api => None,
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
    use tiny_ui::providers::{CLAUDE, CURSOR, GEMINI};

    use super::*;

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
