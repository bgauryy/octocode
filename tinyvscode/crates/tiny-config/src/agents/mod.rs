//! Typed personal agent profiles and external connector definitions.

pub(crate) mod catalog;
mod cli_chat;
mod cli_keys;
mod credentials;
mod executable;
mod hooks;
mod mcp;
mod pi_import;
pub(crate) mod pi_source;
mod presets;
mod reasoning;
mod settings;
mod shortcuts;
mod vault;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

pub use catalog::{CatalogKey, CatalogLink, CatalogMove, CatalogProvider, CatalogSource};
pub use cli_chat::{CliAccess, CliAuth, CliChatConfig};
pub use cli_keys::read_cli_key;
pub use credentials::CredentialState;
pub use executable::codex_executable;
pub use hooks::{HookEvent, WasmHook};
pub use mcp::{McpConfig, McpServerSpec, McpTransport};
pub use pi_import::{PiImportNotice, PiImportPlan, PiImportReport, PiProfileSummary};
pub use pi_source::{PiModelsSource, PiSourceStatus};
pub use presets::ApiPreset;
pub use reasoning::ReasoningLevel;
pub use settings::PersonalSettings;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentKind {
    #[default]
    Terminal,
    Acp,
    Codex,
    Api,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApiWire {
    /// `OpenAI` Chat Completions, which `OpenAI`-compatible servers (xAI, gateways, local models)
    /// speak.
    #[serde(rename = "openai-chat")]
    OpenAiChat,
    /// `OpenAI` Responses, `api.openai.com`'s API for reasoning models: their reasoning carries
    /// across tool rounds.
    #[serde(rename = "openai-responses")]
    OpenAiResponses,
    AnthropicMessages,
    GeminiGenerateContent,
}

impl ApiWire {
    pub const ALL: [Self; 4] = [
        Self::OpenAiChat,
        Self::OpenAiResponses,
        Self::AnthropicMessages,
        Self::GeminiGenerateContent,
    ];

    /// The dialect's name as Settings shows it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenAiChat => "OpenAI Chat Completions",
            Self::OpenAiResponses => "OpenAI Responses",
            Self::AnthropicMessages => "Anthropic Messages",
            Self::GeminiGenerateContent => "Gemini GenerateContent",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthKind {
    #[default]
    None,
    External,
    Env,
    Keychain,
    /// Resolved only from a linked personal Pi source at dispatch.
    #[serde(skip_deserializing)]
    PiFile,
    Oauth,
}

/// A named agent definition. Remote credentials are stored independently of the definition.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct AgentProfile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<WasmHook>,
    pub kind: AgentKind,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub wire: Option<ApiWire>,
    pub base_url: Option<String>,
    pub auth: AuthKind,
    pub credential_ref: Option<String>,
    pub api_key_env: Option<String>,
    pub models: Vec<String>,
    /// Per-model context windows advertised by the linked catalog, read together with its model IDs.
    #[serde(skip)]
    pub model_windows: std::collections::BTreeMap<String, u64>,
    pub mcp_servers: Vec<String>,
    pub default_model: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub adaptive_thinking: bool,
    /// Opt-in longer writes on the first-party Anthropic Messages API.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub anthropic_cache_one_hour: bool,
    /// Optional per-turn cumulative input-token circuit breaker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turn_input_tokens: Option<u64>,
    /// Optional per-turn model-request circuit breaker (`1..=64`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turn_requests: Option<u32>,
    /// Reasoning depth for every request of an API profile; unset keeps each model's default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningLevel>,
    /// Output-token ceiling for each request of an API profile (thinking counts toward it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    /// Non-secret source identity. Only the linked personal file can supply this field.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub pi_source_id: Option<String>,
    /// The `models.json` that linked this profile and its provider there; never read from or
    /// written to `config.toml`.
    #[serde(skip)]
    pub catalog: Option<CatalogLink>,
    #[doc(hidden)]
    pub approved_executable: Option<String>,
}

impl AgentProfile {
    pub fn supports_anthropic_cache(&self) -> bool {
        self.wire == Some(ApiWire::AnthropicMessages)
            && ApiPreset::of(self) == Some(ApiPreset::ANTHROPIC)
    }

    pub fn validate(&self) -> Result<()> {
        if !self.hooks.is_empty() && self.kind != AgentKind::Api {
            bail!("Wasm hooks apply only to Tiny Agent API profiles");
        }
        for hook in &self.hooks {
            hook.validate()?;
        }
        if self.anthropic_cache_one_hour && !self.supports_anthropic_cache() {
            bail!("One-hour cache requires the first-party Anthropic Messages endpoint");
        }
        if self.adaptive_thinking
            && (self.kind != AgentKind::Api || self.wire != Some(ApiWire::AnthropicMessages))
        {
            bail!("adaptive thinking requires the Anthropic Messages dialect");
        }
        if self.max_turn_input_tokens == Some(0)
            || self.max_turn_requests.is_some_and(|n| n == 0 || n > 64)
            || self.max_output_tokens == Some(0)
        {
            bail!("token and request limits must be positive (and max_turn_requests <= 64)");
        }
        if self.kind != AgentKind::Api
            && (self.max_turn_input_tokens.is_some()
                || self.max_turn_requests.is_some()
                || self.reasoning.is_some()
                || self.max_output_tokens.is_some())
        {
            bail!("turn budgets, reasoning and max_output_tokens apply only to API profiles");
        }
        let mut selected = BTreeSet::new();
        for id in &self.mcp_servers {
            validate_id(id)?;
            if id == "tinyeditor" || !selected.insert(id) {
                bail!("MCP server selections must be unique external server IDs");
            }
        }
        match self.kind {
            AgentKind::Api => self.validate_api(),
            AgentKind::Terminal | AgentKind::Acp => self.validate_program(),
            AgentKind::Codex => self.validate_codex(),
        }
    }

    fn validate_api(&self) -> Result<()> {
        if self.wire.is_none() {
            bail!("an API profile requires a wire dialect");
        }
        if self.base_url.is_none() {
            bail!("enter the provider's API base URL (https://…)");
        }
        let endpoint = canonical_endpoint(
            self.base_url.as_deref().unwrap_or_default(),
            self.auth == AuthKind::None,
        )?;
        if self.auth == AuthKind::None && !loopback(&endpoint) {
            bail!("unauthenticated API profiles require a loopback IP address");
        }
        if matches!(self.auth, AuthKind::External | AuthKind::Oauth) {
            bail!("API profiles require keychain, env, or explicit loopback authentication");
        }
        if self.program.is_some() || !self.args.is_empty() || self.approved_executable.is_some() {
            bail!("an API profile cannot configure a program or arguments");
        }
        self.validate_models()?;
        validate_auth(
            self.auth,
            self.credential_ref.as_deref(),
            self.api_key_env.as_deref(),
        )
    }

    fn validate_codex(&self) -> Result<()> {
        validate_command(self.program.as_deref().unwrap_or("codex"), &self.args)?;
        if !self.args.is_empty() {
            bail!("a Codex app-server profile uses fixed launch arguments");
        }
        if self.wire.is_some() || self.base_url.is_some() {
            bail!("a Codex app-server profile uses the fixed OpenAI API destination");
        }
        if !matches!(self.auth, AuthKind::Keychain | AuthKind::Env) {
            bail!("a Codex app-server profile requires an API key");
        }
        self.validate_models()?;
        validate_auth(
            self.auth,
            self.credential_ref.as_deref(),
            self.api_key_env.as_deref(),
        )
    }

    fn validate_models(&self) -> Result<()> {
        let mut models = BTreeSet::new();
        if self
            .models
            .iter()
            .any(|model| !valid_text(model) || !models.insert(model.as_str()))
        {
            bail!("model IDs must be nonempty, unique, and free of control characters");
        }
        if self
            .default_model
            .as_deref()
            .is_some_and(|model| !models.contains(model))
        {
            bail!("the default model must belong to the profile's model catalog");
        }
        Ok(())
    }

    fn validate_program(&self) -> Result<()> {
        validate_command(self.program.as_deref().unwrap_or_default(), &self.args)?;
        if !matches!(self.auth, AuthKind::External | AuthKind::None) {
            bail!("a CLI profile uses its vendor's credentials");
        }
        if self.wire.is_some()
            || self.base_url.is_some()
            || self.credential_ref.is_some()
            || self.api_key_env.is_some()
            || !self.models.is_empty()
            || self.default_model.is_some()
            || self.approved_executable.is_some()
        {
            bail!("a CLI profile cannot configure API connection fields");
        }
        Ok(())
    }
}

/// Parse the destination that will be shown before dispatch and used for binding.
/// Plain HTTP requires an explicit unauthenticated loopback connection.
pub fn canonical_endpoint(raw: &str, allow_loopback_http: bool) -> Result<Url> {
    if !valid_text(raw) || raw.trim() != raw || raw.contains('\\') {
        bail!("the endpoint URL is invalid");
    }
    let (scheme, rest) = raw
        .split_once("://")
        .ok_or_else(|| anyhow::anyhow!("an absolute endpoint URL is required"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || !matches!(scheme, "https" | "http") {
        bail!("an HTTP(S) endpoint without embedded credentials is required");
    }
    let url = Url::parse(raw).map_err(|_| anyhow::anyhow!("the endpoint URL is invalid"))?;
    if url.host().is_none() || url.query().is_some() || url.fragment().is_some() {
        bail!("the endpoint cannot include a query string or fragment");
    }
    if url.scheme() != "https" && !(allow_loopback_http && loopback(&url)) {
        bail!("the endpoint requires HTTPS or explicit unauthenticated loopback HTTP");
    }
    Ok(url)
}

fn loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(addr)) => addr.is_loopback(),
        Some(Host::Ipv6(addr)) => addr.is_loopback(),
        _ => false,
    }
}

fn valid_text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn validate_id(id: &str) -> Result<()> {
    if crate::sanitize_profile_name(id)? != id {
        bail!("connection IDs cannot contain whitespace");
    }
    Ok(())
}

fn validate_command(program: &str, args: &[String]) -> Result<()> {
    if !valid_text(program) || args.iter().any(|arg| arg.contains('\0')) {
        bail!("a valid executable and separate arguments are required");
    }
    Ok(())
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn valid_ref(reference: &str) -> bool {
    reference.len() <= 255
        && !reference.is_empty()
        && reference
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'/'))
}

fn validate_auth(auth: AuthKind, reference: Option<&str>, var: Option<&str>) -> Result<()> {
    if auth == AuthKind::Env && !var.is_some_and(valid_env_name) {
        bail!(
            "enter the name of the environment variable that holds the key \
             (letters, digits and _, not starting with a digit)"
        );
    }
    let valid = match auth {
        AuthKind::Env => reference.is_none() && var.is_some_and(valid_env_name),
        AuthKind::Keychain | AuthKind::Oauth => var.is_none() && reference.is_none_or(valid_ref),
        AuthKind::External | AuthKind::None | AuthKind::PiFile => {
            reference.is_none() && var.is_none()
        }
    };
    if !valid {
        bail!("configure only the credential source selected by auth");
    }
    Ok(())
}
