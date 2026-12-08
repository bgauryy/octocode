//! Sign-in arguments for externally managed accounts. Connection arguments are never reused for login.
use std::path::Path;
use tiny_config::{AgentKind, AgentProfile, AuthKind};

pub(crate) fn arguments(profile: &AgentProfile) -> Option<&'static [&'static str]> {
    if profile.auth != AuthKind::External
        || !matches!(profile.kind, AgentKind::Acp | AgentKind::Terminal)
    {
        return None;
    }
    let name = Path::new(profile.program.as_deref()?)
        .file_name()?
        .to_str()?;
    match name.strip_suffix(".exe").unwrap_or(name) {
        "claude" => Some(&["auth", "login"]),
        "codex" | "agent" | "cursor-agent" => Some(&["login"]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vendor_login_requires_external_ownership_and_known_program() {
        let mut profile = AgentProfile {
            kind: AgentKind::Terminal,
            program: Some("/bin/claude".into()),
            auth: AuthKind::External,
            ..Default::default()
        };
        assert_eq!(arguments(&profile), Some(["auth", "login"].as_slice()));
        profile.auth = AuthKind::Keychain;
        assert_eq!(arguments(&profile), None);
        profile.auth = AuthKind::External;
        profile.program = Some("/bin/custom".into());
        assert_eq!(arguments(&profile), None);
    }
}
