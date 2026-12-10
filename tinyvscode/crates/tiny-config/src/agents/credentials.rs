use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::executable::{add_field, codex_executable, stdio_executable};
use super::settings::set_entry;
use super::{
    AgentKind, AgentProfile, AuthKind, McpServerSpec, McpTransport, PersonalSettings,
    canonical_endpoint, valid_env_name, vault,
};
use crate::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialState {
    NotRequired,
    Missing,
    Present,
    Locked,
    External,
}

impl Config {
    /// Process variable names configured as credentials. Omit these from unrelated children.
    pub fn secret_env_names(&self) -> BTreeSet<String> {
        self.agent
            .profiles
            .values()
            .filter_map(|profile| profile.api_key_env.clone())
            .chain(
                self.mcp
                    .servers
                    .values()
                    .filter_map(|server| server.api_key_env.clone()),
            )
            .collect()
    }
}

impl PersonalSettings {
    /// Resolve for one committed personal profile immediately before transport dispatch.
    pub fn resolve_profile_secret(
        &self,
        id: &str,
        expected: &AgentProfile,
    ) -> Result<Option<String>> {
        let (active, linked_key) = if expected.pi_source_id.is_some() {
            Self::load_with_key(&self.home, Some(id))?
        } else {
            (Self::load_native(&self.home)?, None)
        };
        if active.config.agent.profiles.get(id) != Some(expected) {
            bail!("the personal agent profile changed; reload settings");
        }
        if expected.mcp_servers.iter().any(|server| {
            active.config.mcp.servers.get(server) != self.config.mcp.servers.get(server)
        }) {
            bail!("the profile's MCP grants changed; reconnect before continuing");
        }
        if expected.kind == AgentKind::Codex {
            codex_executable(expected)?;
        }
        if expected.auth == AuthKind::PiFile {
            return Ok(Some(
                linked_key.context("the linked Pi credential is unavailable")?,
            ));
        }
        resolve(
            expected.auth,
            expected.api_key_env.as_deref(),
            active.profile_key(id, expected)?,
        )
    }

    /// Resolve the endpoint's credential. OAuth negotiation is a separate operation.
    pub fn resolve_server_secret(
        &self,
        id: &str,
        expected: &McpServerSpec,
    ) -> Result<Option<String>> {
        let active = self.committed_server(id, expected)?;
        if expected.transport != McpTransport::StreamableHttp {
            bail!("HTTP credentials require a Streamable HTTP server");
        }
        resolve(
            expected.auth,
            expected.api_key_env.as_deref(),
            active.server_key(id, expected)?,
        )
    }

    /// Resolves and rechecks the identity of a personally approved stdio executable.
    pub fn approved_stdio(&self, id: &str, expected: &McpServerSpec) -> Result<PathBuf> {
        self.committed_server(id, expected)?;
        if expected.transport != McpTransport::Stdio {
            bail!("the MCP server does not use stdio");
        }
        let (path, fingerprint) = stdio_executable(expected)?;
        if expected.approved_executable.as_ref() != Some(&fingerprint) {
            bail!("the MCP executable or arguments changed; approve the server again");
        }
        Ok(path)
    }

    /// Only protected mappings are returned. Literal legacy values stay in the personal file.
    pub fn resolve_server_env(
        &self,
        id: &str,
        expected: &McpServerSpec,
    ) -> Result<BTreeMap<String, String>> {
        self.approved_stdio(id, expected)?;
        expected
            .env_refs
            .iter()
            .map(|(var, reference)| {
                let key = self.stdio_key(id, expected, var, reference)?;
                let secret =
                    vault::read(&key)?.ok_or_else(|| anyhow!("an MCP credential is missing"))?;
                Ok((var.clone(), secret))
            })
            .collect()
    }

    pub fn profile_credential_state(&self, id: &str) -> CredentialState {
        let Some(profile) = self.config.agent.profiles.get(id) else {
            return CredentialState::Missing;
        };
        state(
            profile.auth,
            profile.api_key_env.as_deref(),
            self.profile_key(id, profile),
        )
    }

    pub fn server_credential_state(&self, id: &str) -> CredentialState {
        let Some(server) = self.config.mcp.servers.get(id) else {
            return CredentialState::Missing;
        };
        state(
            server.auth,
            server.api_key_env.as_deref(),
            self.server_key(id, server),
        )
    }

    pub fn rotate_profile_secret(&mut self, id: &str, secret: &str) -> Result<()> {
        self.edit_profile_secret(id, Some(secret))
    }

    pub fn remove_profile_secret(&mut self, id: &str) -> Result<()> {
        self.edit_profile_secret(id, None)
    }

    pub fn rotate_server_secret(&mut self, id: &str, secret: &str) -> Result<()> {
        self.edit_server_secret(id, Some(secret))
    }

    pub fn remove_server_secret(&mut self, id: &str) -> Result<()> {
        self.edit_server_secret(id, None)
    }

    pub fn rotate_server_env_secret(
        &mut self,
        id: &str,
        variable: &str,
        secret: &str,
    ) -> Result<()> {
        self.edit_server_env(id, variable, Some(secret))
    }

    pub fn remove_server_env_secret(&mut self, id: &str, variable: &str) -> Result<()> {
        self.edit_server_env(id, variable, None)
    }

    fn edit_profile_secret(&mut self, id: &str, secret: Option<&str>) -> Result<()> {
        anyhow::ensure!(
            !self.is_pi_profile(id),
            "Manage the linked credential in Pi models.json"
        );
        let _lock = self.lock_for_edit()?;
        let mut profile = self
            .config
            .agent
            .profiles
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("the agent profile is missing"))?;
        if profile.auth != AuthKind::Keychain {
            bail!("select keychain authentication before replacing a credential");
        }
        profile.credential_ref = None;
        if let Some(secret) = secret {
            if profile.kind == AgentKind::Codex {
                codex_executable(&profile)?;
            }
            profile.credential_ref =
                Some(vault::new_reference(&self.home, &format!("provider/{id}"))?);
            let key = self
                .profile_key(id, &profile)?
                .context("no credential binding")?;
            vault::register(&self.home, &key, secret)?;
        }
        self.apply_edit(|doc| set_entry(doc, "agent", "profiles", id, &profile))
    }

    fn edit_server_secret(&mut self, id: &str, secret: Option<&str>) -> Result<()> {
        let _lock = self.lock_for_edit()?;
        let mut server = self
            .config
            .mcp
            .servers
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("the MCP server is missing"))?;
        if server.auth != AuthKind::Keychain {
            bail!("select keychain authentication before replacing a credential");
        }
        server.credential_ref = None;
        server.enabled = Some(false);
        if let Some(secret) = secret {
            server.credential_ref = Some(vault::new_reference(&self.home, &format!("mcp/{id}"))?);
            let key = self
                .server_key(id, &server)?
                .context("no credential binding")?;
            vault::register(&self.home, &key, secret)?;
        }
        self.apply_edit(|doc| set_entry(doc, "mcp", "servers", id, &server))
    }

    fn edit_server_env(&mut self, id: &str, variable: &str, secret: Option<&str>) -> Result<()> {
        if !valid_env_name(variable) {
            bail!("enter a valid environment variable name");
        }
        let _lock = self.lock_for_edit()?;
        let mut server = self
            .config
            .mcp
            .servers
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("the MCP server is missing"))?;
        if server.transport != McpTransport::Stdio {
            bail!("only a stdio MCP server can receive environment credentials");
        }
        server.enabled = Some(false);
        server.env_refs.remove(variable);
        if let Some(secret) = secret {
            let (_, fingerprint) = stdio_executable(&server)?;
            server.approved_executable = Some(fingerprint);
            let reference = vault::new_reference(&self.home, &format!("mcp/{id}"))?;
            let key = self.stdio_key(id, &server, variable, &reference)?;
            server.env_refs.insert(variable.to_owned(), reference);
            server.env.remove(variable);
            server.validate()?;
            vault::register(&self.home, &key, secret)?;
        }
        self.apply_edit(|doc| set_entry(doc, "mcp", "servers", id, &server))
    }

    fn committed_server(&self, id: &str, expected: &McpServerSpec) -> Result<Self> {
        let active = Self::load_native(&self.home)?;
        if active.config.mcp.servers.get(id) != Some(expected) || expected.enabled != Some(true) {
            bail!("the personal MCP grant changed or is disabled; review the server");
        }
        Ok(active)
    }

    pub(super) fn profile_key(&self, id: &str, profile: &AgentProfile) -> Result<Option<String>> {
        let Some(reference) = profile.credential_ref.as_deref() else {
            return Ok(None);
        };
        let id = super::catalog::binding_id(id, profile);
        if profile.kind == AgentKind::Codex {
            let Some(executable) = profile.approved_executable.as_deref() else {
                return Ok(None);
            };
            return Ok(Some(self.key(&[
                "provider-codex",
                id,
                "https://api.openai.com",
                executable,
                reference,
            ])));
        }
        let url = canonical_endpoint(profile.base_url.as_deref().unwrap_or_default(), false)?;
        let wire = serde_json::to_string(&profile.wire)?;
        Ok(Some(self.key(&[
            "provider",
            id,
            url.as_str(),
            &wire,
            reference,
        ])))
    }

    fn server_key(&self, id: &str, server: &McpServerSpec) -> Result<Option<String>> {
        let Some(reference) = server.credential_ref.as_deref() else {
            return Ok(None);
        };
        let url = canonical_endpoint(server.url.as_deref().unwrap_or_default(), false)?;
        let auth = serde_json::to_string(&server.auth)?;
        Ok(Some(self.key(&[
            "mcp-http",
            id,
            url.as_str(),
            &auth,
            reference,
        ])))
    }

    fn stdio_key(
        &self,
        id: &str,
        server: &McpServerSpec,
        var: &str,
        reference: &str,
    ) -> Result<String> {
        let target = server
            .approved_executable
            .as_deref()
            .context("approve the MCP executable first")?;
        Ok(self.key(&["mcp-stdio", id, target, var, reference]))
    }

    fn key(&self, fields: &[&str]) -> String {
        let mut hash = Sha256::new();
        add_field(&mut hash, self.home.as_os_str().as_encoded_bytes());
        for field in fields {
            add_field(&mut hash, field.as_bytes());
        }
        hex::encode(hash.finalize())
    }

    pub(super) fn reclaim_credentials(&self) {
        let Some(mut live) = self.catalog_live_keys().map(BTreeSet::from_iter) else {
            return;
        };
        for (id, profile) in &self.config.agent.profiles {
            live.extend(self.profile_key(id, profile).ok().flatten());
        }
        for (id, server) in &self.config.mcp.servers {
            live.extend(self.server_key(id, server).ok().flatten());
            live.extend(
                server
                    .env_refs
                    .iter()
                    .filter_map(|(var, reference)| self.stdio_key(id, server, var, reference).ok()),
            );
        }
        live.extend(self.cli_live_keys());
        vault::reclaim(&self.home, &live);
    }
}

fn state(auth: AuthKind, var: Option<&str>, key: Result<Option<String>>) -> CredentialState {
    match auth {
        AuthKind::None => CredentialState::NotRequired,
        AuthKind::PiFile => CredentialState::Present,
        AuthKind::External | AuthKind::Oauth => CredentialState::External,
        AuthKind::Env | AuthKind::Keychain => {
            match key.and_then(|key| read_credential(auth, var, key)) {
                Ok(Some(value)) => {
                    let _secret = Zeroizing::new(value);
                    CredentialState::Present
                }
                Ok(None) => CredentialState::Missing,
                Err(_) => CredentialState::Locked,
            }
        }
    }
}

fn resolve(auth: AuthKind, var: Option<&str>, key: Option<String>) -> Result<Option<String>> {
    match auth {
        AuthKind::None | AuthKind::External => Ok(None),
        AuthKind::Env => read_credential(auth, var, key)?
            .map(Some)
            .context("the configured process environment credential is missing or invalid"),
        AuthKind::Keychain => read_credential(auth, var, key)?
            .map(Some)
            .context("the keychain credential is missing"),
        AuthKind::Oauth => bail!("connect the MCP server through its OAuth flow"),
        AuthKind::PiFile => bail!("Pi credentials require the linked provider source"),
    }
}

fn read_credential(
    auth: AuthKind,
    var: Option<&str>,
    key: Option<String>,
) -> Result<Option<String>> {
    if auth == AuthKind::Env {
        return Ok(var
            .and_then(|name| std::env::var(name).ok())
            .filter(|value| !value.trim().is_empty() && !value.chars().any(char::is_control)));
    }
    Ok(key.map(|key| vault::read(&key)).transpose()?.flatten())
}
