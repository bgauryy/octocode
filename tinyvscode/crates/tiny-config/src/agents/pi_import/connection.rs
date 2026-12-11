use serde_json::Value;
use url::Url;

use super::{Source, present};
use crate::agents::{
    AgentKind, AgentProfile, ApiWire, AuthKind, canonical_endpoint, loopback, valid_env_name,
};

pub(in crate::agents) fn model_profile(
    provider_id: &str,
    provider: &Value,
    model: &Value,
    source: Source,
) -> Result<(AgentProfile, Option<&'static str>), &'static str> {
    if present(&model["headers"]) {
        return Err("Model uses custom request headers");
    }
    if source == Source::Workspace && (present(&model["oauth"]) || present(&model["apiKey"])) {
        return Err("Model-level credentials cannot be imported from a workspace");
    }
    let wire = match inherited(model, provider, "api") {
        Some("openai-completions") => ApiWire::OpenAiChat,
        Some("openai-responses") => ApiWire::OpenAiResponses,
        Some("anthropic-messages") => ApiWire::AnthropicMessages,
        Some("google-generative-ai") => ApiWire::GeminiGenerateContent,
        _ => return Err("Missing or unsupported Pi API dialect"),
    };
    // Pi's `authHeader` sends the key as `Authorization: Bearer`, as both `OpenAI` dialects do.
    if provider["authHeader"] == true
        && !matches!(wire, ApiWire::OpenAiChat | ApiWire::OpenAiResponses)
    {
        return Err("Custom Authorization header is incompatible with this API dialect");
    }
    let raw_url = inherited(model, provider, "baseUrl").ok_or("No explicit connection URL")?;
    if provider
        .get("apiKey")
        .is_some_and(|value| !value.is_string())
        || provider
            .get("authHeader")
            .is_some_and(|value| !value.is_boolean())
    {
        return Err("Invalid Pi authentication configuration");
    }
    let raw_key = provider["apiKey"].as_str().filter(|key| !key.is_empty());
    let documented_dummy = provider_id == "ollama" && raw_key == Some("ollama");
    if source == Source::Workspace {
        let model_id = model["id"].as_str().ok_or("Missing model ID")?;
        if raw_url.contains(['$', '`'])
            || !model_id.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@' | '+')
            })
            || model_id.contains("://")
            || (!documented_dummy && raw_key.is_some_and(|key| model_id.contains(key)))
        {
            return Err("Workspace definitions require a literal endpoint and model ID");
        }
    }
    if let Some(key) = raw_key
        && !documented_dummy
        && environment_name(key).is_none()
        && raw_url.contains(key)
    {
        return Err("Endpoint contains credential material");
    }
    let to = sdk_base(endpoint(raw_url)?, wire)?;
    let can_omit_key = loopback(&to) && (raw_key.is_none() || documented_dummy);
    let (auth, env, note) = if can_omit_key {
        (
            AuthKind::None,
            None,
            documented_dummy
                .then_some("Ollama's example key was dropped for this loopback profile"),
        )
    } else if source == Source::Tinyeditor {
        own_credential(raw_key)?
    } else if source == Source::Workspace {
        (
            AuthKind::Keychain,
            None,
            Some(if raw_key.is_some() {
                "Workspace credentials were ignored. Set a personal key for this profile after import."
            } else {
                "Set a personal key for this profile after import."
            }),
        )
    } else {
        credential_binding(provider, &to, raw_key, wire, source == Source::PiLink)
    };
    if to.scheme() != "https" && auth != AuthKind::None {
        return Err("Authenticated connections require HTTPS");
    }
    let profile = AgentProfile {
        kind: AgentKind::Api,
        wire: Some(wire),
        base_url: Some(to.into()),
        auth,
        api_key_env: env,
        adaptive_thinking: wire == ApiWire::AnthropicMessages
            && model["reasoning"] == true
            && model["compat"]
                .get("forceAdaptiveThinking")
                .or_else(|| provider["compat"].get("forceAdaptiveThinking"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ..AgentProfile::default()
    };
    profile.validate().map_err(|_| "Incompatible API profile")?;
    Ok((profile, note))
}

/// tinyeditor's file names where its key is, never the key: the OS keychain or a variable.
fn own_credential(
    key: Option<&str>,
) -> Result<(AuthKind, Option<String>, Option<&'static str>), &'static str> {
    use crate::agents::catalog::{KeyRef, key_ref};
    match key.map(key_ref) {
        None | Some(Some(KeyRef::Keychain(_))) => Ok((AuthKind::Keychain, None, None)),
        Some(Some(KeyRef::Env(name))) => Ok((AuthKind::Env, Some(name.to_owned()), None)),
        Some(None) => Err(crate::agents::catalog::PLAINTEXT),
    }
}

fn credential_binding(
    provider: &Value,
    destination: &Url,
    key: Option<&str>,
    wire: ApiWire,
    linked: bool,
) -> (AuthKind, Option<String>, Option<&'static str>) {
    let same_origin = provider["baseUrl"]
        .as_str()
        .and_then(|raw| endpoint(raw).ok())
        .is_some_and(|origin| origin.origin() == destination.origin());
    let reason = if let Some(name) = key.and_then(environment_name) {
        if wire == ApiWire::AnthropicMessages
            && matches!(name, "ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_OAUTH_TOKEN")
        {
            return (
                AuthKind::Keychain,
                None,
                Some("Set an Anthropic API key in TinyEditor. Pi OAuth is not imported."),
            );
        }
        if same_origin {
            return (AuthKind::Env, Some(name.to_owned()), None);
        }
        "Model uses a different or undeclared provider origin. Set its credential in TinyEditor."
    } else if wire == ApiWire::AnthropicMessages
        && key.is_some_and(|key| key.starts_with("sk-ant-oat"))
    {
        "Anthropic OAuth credentials require the vendor login. Set an API key in TinyEditor."
    } else if key.is_some_and(|key| key.starts_with('!')) {
        "Pi credential command was ignored. Set its credential in TinyEditor."
    } else if linked
        && same_origin
        && key.is_some_and(|key| {
            super::valid_text(key) && !key.contains('$') && !key.starts_with('!')
        })
    {
        return (AuthKind::PiFile, None, None);
    } else if key.is_some() {
        "Pi key was omitted. Set its credential in TinyEditor."
    } else {
        "Set its credential in TinyEditor."
    };
    (AuthKind::Keychain, None, Some(reason))
}

fn endpoint(raw: &str) -> Result<Url, &'static str> {
    let normalized;
    let raw = if let Some(rest) = raw.strip_prefix("http://localhost")
        && (rest.is_empty() || rest.starts_with([':', '/']))
    {
        normalized = format!("http://127.0.0.1{rest}");
        normalized.as_str()
    } else {
        raw
    };
    canonical_endpoint(raw, true).map_err(|_| "Invalid or unsupported connection URL")
}

/// The URL the editor appends its paths to, from Pi's `baseUrl`: Pi's SDKs add an API
/// version first. Anthropic posts to `/v1/messages` while the editor appends `/messages`;
/// Google's SDK posts to `{baseUrl}/v1beta/models/…` while the editor appends `/models/…`.
fn sdk_base(mut to: Url, wire: ApiWire) -> Result<Url, &'static str> {
    if wire == ApiWire::AnthropicMessages && !to.path().trim_end_matches('/').ends_with("/v1") {
        to.path_segments_mut()
            .map_err(|()| "Invalid Anthropic connection URL")?
            .pop_if_empty()
            .push("v1");
    }
    if wire == ApiWire::GeminiGenerateContent && !ends_with_api_version(&to) {
        to.path_segments_mut()
            .map_err(|()| "Invalid Gemini connection URL")?
            .pop_if_empty()
            .push("v1beta");
    }
    Ok(to)
}

/// Whether the URL's last path segment names an API version (`v1`, `v1beta`, `v1alpha`, `v2`…).
fn ends_with_api_version(url: &Url) -> bool {
    url.path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .and_then(|segment| segment.strip_prefix('v'))
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn environment_name(value: &str) -> Option<&str> {
    let value = value.strip_prefix('$')?;
    let name = value
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(value);
    valid_env_name(name).then_some(name)
}

fn inherited<'a>(model: &'a Value, provider: &'a Value, key: &str) -> Option<&'a str> {
    model.get(key).or_else(|| provider.get(key))?.as_str()
}
