//! `reasoning` on a Tiny Agent API profile: one depth for the person, which each wire maps to
//! its vendor's own field (Anthropic `output_config.effort`, `OpenAI` `reasoning_effort`, Gemini
//! `thinkingConfig`). Unset keeps each model's own default.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReasoningLevel {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl ReasoningLevel {
    pub const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    /// What the profile form says for an unset `reasoning`.
    pub const DEFAULT_LABEL: &str = "Model default";
    pub const DEFAULT_ABOUT: &str = "Send no reasoning setting; each model uses its own default.";

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Xhigh => "Extra high",
            Self::Max => "Max",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Low => "Fastest and cheapest; little thinking before answering.",
            Self::Medium => "Balanced thinking for everyday coding.",
            Self::High => "Thorough thinking for hard changes.",
            Self::Xhigh => "Deeper than high where the model offers it; otherwise high.",
            Self::Max => "The model's deepest setting; slowest and costliest.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{AgentKind, AgentProfile, ApiWire, AuthKind, PersonalSettings};
    use super::ReasoningLevel;

    fn profile(wire: ApiWire) -> AgentProfile {
        AgentProfile {
            kind: AgentKind::Api,
            wire: Some(wire),
            base_url: Some("http://127.0.0.1:8080/v1".into()),
            auth: AuthKind::None,
            models: vec!["m".into()],
            ..AgentProfile::default()
        }
    }

    #[test]
    fn reasoning_and_output_ceiling_round_trip_through_config_toml() {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-config-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        for wire in ApiWire::ALL {
            for level in ReasoningLevel::ALL {
                let mut spec = profile(wire);
                spec.reasoning = Some(level);
                spec.max_output_tokens = Some(32_000);
                spec.validate().unwrap();
                let mut settings = PersonalSettings::load(dir.path()).unwrap();
                settings.save_profile("api", &spec, true).unwrap();
                let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
                let key = serde_json::to_value(level).unwrap();
                assert!(text.contains(&format!("reasoning = {key}")), "{text}");
                let saved = &PersonalSettings::load(dir.path())
                    .unwrap()
                    .config
                    .agent
                    .profiles;
                assert_eq!(saved["api"], spec);
            }
        }
        let mut settings = PersonalSettings::load(dir.path()).unwrap();
        settings
            .save_profile("api", &profile(ApiWire::OpenAiChat), true)
            .unwrap();
        let text = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
        assert!(!text.contains("reasoning") && !text.contains("max_output_tokens"));
    }

    #[test]
    fn reasoning_applies_only_to_api_profiles_and_the_ceiling_is_positive() {
        let mut spec = profile(ApiWire::OpenAiChat);
        spec.max_output_tokens = Some(0);
        assert!(spec.validate().is_err());
        let cli = AgentProfile {
            kind: AgentKind::Terminal,
            program: Some("claude".into()),
            auth: AuthKind::External,
            ..AgentProfile::default()
        };
        cli.validate().unwrap();
        for set in [
            |p: &mut AgentProfile| p.reasoning = Some(ReasoningLevel::High),
            |p: &mut AgentProfile| p.max_output_tokens = Some(1),
        ] {
            let mut spec = cli.clone();
            set(&mut spec);
            assert!(spec.validate().is_err());
        }
    }
}
