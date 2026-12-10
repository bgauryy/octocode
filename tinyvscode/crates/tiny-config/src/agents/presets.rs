//! First-party API providers a new API profile can start from: the dialect and the base URL
//! that dialect's paths are appended to. The key and the models stay the person's.
use super::{AgentKind, AgentProfile, ApiWire, canonical_endpoint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiPreset {
    /// The profile name a new profile gets.
    pub id: &'static str,
    pub label: &'static str,
    pub wire: ApiWire,
    /// The base URL: `/messages`, `/chat/completions`, `/responses` or
    /// `/models/{model}:generateContent` follow it.
    pub base_url: &'static str,
}

impl ApiPreset {
    pub const ANTHROPIC: Self = Self {
        id: "anthropic",
        label: "Anthropic",
        wire: ApiWire::AnthropicMessages,
        base_url: "https://api.anthropic.com/v1",
    };
    /// Responses, `OpenAI`'s API for its reasoning models. Only new profiles start here: a
    /// profile saved with Chat Completions keeps it.
    pub const OPENAI: Self = Self {
        id: "openai",
        label: "OpenAI",
        wire: ApiWire::OpenAiResponses,
        base_url: "https://api.openai.com/v1",
    };
    pub const GEMINI: Self = Self {
        id: "gemini",
        label: "Google Gemini",
        wire: ApiWire::GeminiGenerateContent,
        base_url: "https://generativelanguage.googleapis.com/v1beta",
    };
    pub const XAI: Self = Self {
        id: "xai",
        label: "xAI",
        wire: ApiWire::OpenAiChat,
        base_url: "https://api.x.ai/v1",
    };
    /// `OpenCode`'s pay-as-you-go API, documented for use from any coding agent with a Console
    /// key (opencode.ai/docs/zen); Chat Completions reaches every model it lists.
    pub const OPENCODE: Self = Self {
        id: "opencode",
        label: "OpenCode Console",
        wire: ApiWire::OpenAiChat,
        base_url: "https://opencode.ai/inference/openai/v1",
    };
    pub const ALL: [Self; 5] = [
        Self::ANTHROPIC,
        Self::OPENAI,
        Self::GEMINI,
        Self::XAI,
        Self::OPENCODE,
    ];

    /// The provider's API host, such as `api.x.ai`.
    pub fn host(self) -> &'static str {
        let rest = self.base_url.split_once("://").map_or("", |(_, rest)| rest);
        rest.split('/').next().unwrap_or_default()
    }

    /// The preset whose host serves `profile`'s endpoint (any path, default port).
    pub fn of(profile: &AgentProfile) -> Option<Self> {
        if profile.kind != AgentKind::Api {
            return None;
        }
        let url = canonical_endpoint(profile.base_url.as_deref()?, false).ok()?;
        let host = url.host_str()?;
        Self::ALL
            .into_iter()
            .find(|preset| preset.host() == host && url.port_or_known_default() == Some(443))
    }

    /// Points `profile` at this provider: an API profile with its dialect and base URL.
    pub fn apply(self, profile: &mut AgentProfile) {
        profile.kind = AgentKind::Api;
        profile.wire = Some(self.wire);
        profile.base_url = Some(self.base_url.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::AuthKind;

    #[test]
    fn every_preset_is_a_valid_https_endpoint_found_again_by_its_host() {
        for preset in ApiPreset::ALL {
            let mut profile = AgentProfile {
                auth: AuthKind::Keychain,
                ..AgentProfile::default()
            };
            preset.apply(&mut profile);
            profile.validate().unwrap();
            let url = canonical_endpoint(preset.base_url, false).unwrap();
            assert_eq!(url.host_str(), Some(preset.host()));
            assert_eq!(ApiPreset::of(&profile), Some(preset));
            assert_eq!(crate::sanitize_profile_name(preset.id).unwrap(), preset.id);
        }
        let mut other = AgentProfile {
            kind: AgentKind::Api,
            base_url: Some("https://api.x.ai.example/v1".into()),
            ..AgentProfile::default()
        };
        assert_eq!(ApiPreset::of(&other), None);
        other.base_url = Some("https://api.x.ai:8443/v1".into());
        assert_eq!(ApiPreset::of(&other), None);
    }

    /// A new `OpenAI` profile starts on Responses; `OpenAI`-compatible hosts keep Chat. A profile
    /// saved with Chat Completions loads as written: the preset never rewrites a saved dialect.
    #[test]
    fn openai_starts_on_responses_and_saved_chat_profiles_load_as_written() {
        assert_eq!(ApiPreset::OPENAI.wire, ApiWire::OpenAiResponses);
        assert_eq!(ApiPreset::XAI.wire, ApiWire::OpenAiChat);
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-config-tests");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::tempdir_in(scratch).unwrap();
        let saved = "[agent.profiles.openai]\nkind = 'api'\nwire = 'openai-chat'\n\
                     base_url = 'https://api.openai.com/v1'\nauth = 'keychain'\n";
        std::fs::write(dir.path().join("config.toml"), saved).unwrap();
        let settings = crate::PersonalSettings::load(dir.path()).unwrap();
        let profile = &settings.config.agent.profiles["openai"];
        assert_eq!(profile.wire, Some(ApiWire::OpenAiChat));
        assert_eq!(ApiPreset::of(profile), Some(ApiPreset::OPENAI));
        profile.validate().unwrap();
    }
}
