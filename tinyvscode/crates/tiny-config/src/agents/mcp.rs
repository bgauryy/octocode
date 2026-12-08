use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{
    AuthKind, canonical_endpoint, valid_env_name, valid_ref, validate_auth, validate_command,
    validate_id,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpTransport {
    #[default]
    Stdio,
    StreamableHttp,
}

/// One external MCP server declared in personal settings.
#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct McpServerSpec {
    pub transport: McpTransport,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: Option<String>,
    pub auth: AuthKind,
    pub credential_ref: Option<String>,
    pub api_key_env: Option<String>,
    pub enabled: Option<bool>,
    pub env_refs: BTreeMap<String, String>,
    #[doc(hidden)]
    pub approved_executable: Option<String>,
}

impl fmt::Debug for McpServerSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpServerSpec")
            .field("transport", &self.transport)
            .field("auth", &self.auth)
            .field("enabled", &self.enabled)
            .field("legacy_env_count", &self.env.len())
            .field("credential_env_count", &self.env_refs.len())
            .finish_non_exhaustive()
    }
}

impl McpServerSpec {
    pub fn validate(&self) -> Result<()> {
        match self.transport {
            McpTransport::Stdio => self.validate_stdio(),
            McpTransport::StreamableHttp => self.validate_http(),
        }
    }

    fn validate_stdio(&self) -> Result<()> {
        validate_command(&self.command, &self.args)?;
        if self.url.is_some()
            || self.auth != AuthKind::None
            || self.credential_ref.is_some()
            || self.api_key_env.is_some()
        {
            bail!("a stdio MCP server cannot configure HTTP connection fields");
        }
        let mut vars = BTreeSet::new();
        if self.env.iter().any(|(key, value)| {
            !valid_env_name(key) || value.contains('\0') || !vars.insert(key.to_ascii_uppercase())
        }) {
            bail!("the legacy MCP environment contains an invalid or duplicate entry");
        }
        if self.env_refs.iter().any(|(key, reference)| {
            !valid_env_name(key) || !valid_ref(reference) || !vars.insert(key.to_ascii_uppercase())
        }) {
            bail!("the MCP credential mappings contain an invalid or duplicate entry");
        }
        if !self.env_refs.is_empty() && !Path::new(&self.command).is_absolute() {
            bail!("a stdio MCP credential requires an absolute executable path");
        }
        if self.enabled == Some(true) && !self.env.is_empty() {
            bail!("migrate legacy MCP environment values to credential references before enabling");
        }
        Ok(())
    }

    fn validate_http(&self) -> Result<()> {
        canonical_endpoint(
            self.url.as_deref().unwrap_or_default(),
            self.auth == AuthKind::None,
        )?;
        if !self.command.is_empty()
            || !self.args.is_empty()
            || !self.env.is_empty()
            || !self.env_refs.is_empty()
            || self.approved_executable.is_some()
        {
            bail!("an HTTP MCP server cannot configure executable or environment fields");
        }
        if matches!(self.auth, AuthKind::External | AuthKind::PiFile) {
            bail!("an HTTP MCP server cannot use a vendor CLI account");
        }
        validate_auth(
            self.auth,
            self.credential_ref.as_deref(),
            self.api_key_env.as_deref(),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct McpConfig {
    pub servers: BTreeMap<String, McpServerSpec>,
}

impl McpConfig {
    pub fn validate(&self) -> Result<()> {
        for (id, spec) in &self.servers {
            if id == "tinyeditor" {
                bail!(
                    "`[mcp.servers.tinyeditor]` is reserved for the built-in workspace MCP server"
                );
            }
            validate_id(id)?;
            spec.validate()
                .with_context(|| format!("invalid MCP server {id}"))
                // Preserve the reason in the UI's single-line errors.
                .map_err(|err| anyhow::anyhow!("{err:#}"))?;
        }
        Ok(())
    }
}
