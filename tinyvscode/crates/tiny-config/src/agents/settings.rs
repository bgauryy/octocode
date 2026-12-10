use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

use super::executable::{codex_candidate, stdio_executable};
use super::{AgentKind, AgentProfile, McpServerSpec, McpTransport, validate_id};
use crate::Config;

/// A snapshot of personal settings. Save methods compare the current on-disk revision.
pub struct PersonalSettings {
    pub config: Config,
    pub(super) home: PathBuf,
    revision: Option<String>,
    pub pi_source_error: Option<String>,
    /// What the linked Pi file added, refreshed with every load and write.
    pub pi_source: super::PiSourceStatus,
    /// What tinyeditor's own `models.json` added, and why it could not.
    pub catalog: super::PiSourceStatus,
    pub catalog_error: Option<String>,
}

impl PersonalSettings {
    /// Load configuration only. This never starts a provider or opens a credential store.
    pub fn load(home: &Path) -> Result<Self> {
        Self::load_with_key(home, None).map(|(snapshot, _)| snapshot)
    }

    pub(super) fn load_with_key(home: &Path, id: Option<&str>) -> Result<(Self, Option<String>)> {
        let mut settings = Self::load_native(home)?;
        let mut linked =
            super::pi_source::Projection::apply(&mut settings.config, &settings.home, id);
        let key = linked.key.take();
        settings.take_links(linked);
        Ok((settings, key))
    }

    pub(super) fn load_native(home: &Path) -> Result<Self> {
        let home = match home.canonicalize() {
            Ok(home) => home,
            Err(err) if err.kind() == ErrorKind::NotFound => std::path::absolute(home)?,
            Err(err) => return Err(err).context("could not locate personal settings"),
        };
        let revision = read_config(&home)?;
        let config = Config::parse(revision.as_deref().unwrap_or_default())?.0;
        Ok(Self {
            pi_source_error: None,
            pi_source: super::PiSourceStatus::default(),
            catalog: super::PiSourceStatus::default(),
            catalog_error: None,
            config,
            home,
            revision,
        })
    }

    pub fn save_profile(
        &mut self,
        id: &str,
        profile: &AgentProfile,
        make_default: bool,
    ) -> Result<()> {
        validate_id(id)?;
        anyhow::ensure!(
            !self.is_pi_profile(id)
                && profile.auth != super::AuthKind::PiFile
                && profile.pi_source_id.is_none(),
            "Linked Pi profiles are managed in models.json. Import a personal copy to edit it."
        );
        let mut profile = profile.clone();
        if profile.kind != AgentKind::Codex {
            profile.approved_executable = None;
        }
        profile.validate()?;
        if profile.kind == AgentKind::Codex {
            let (_, fingerprint) = codex_candidate(&profile)?;
            profile.approved_executable = Some(fingerprint);
        }
        self.edit(|doc| {
            set_entry(doc, "agent", "profiles", id, &profile)?;
            let agent = ensure_table(doc.as_table_mut(), "agent")?;
            if make_default {
                agent.insert("default_profile", value(id));
            } else if agent.get("default_profile").and_then(Item::as_str) == Some(id) {
                agent.remove("default_profile");
            }
            Ok(())
        })
    }

    pub fn remove_profile(&mut self, id: &str) -> Result<()> {
        validate_id(id)?;
        anyhow::ensure!(
            !self.is_pi_profile(id),
            "Remove the linked profile in Pi models.json or disable the source"
        );
        self.edit(|doc| {
            let agent = ensure_table(doc.as_table_mut(), "agent")?;
            ensure_table(agent, "profiles")?.remove(id);
            if agent.get("default_profile").and_then(Item::as_str) == Some(id) {
                agent.remove("default_profile");
            }
            Ok(())
        })
    }

    pub fn save_server(&mut self, id: &str, server: &McpServerSpec) -> Result<()> {
        validate_id(id)?;
        let mut server = server.clone();
        let old = self.config.mcp.servers.get(id);
        let was_enabled = old.is_some_and(|old| old.enabled == Some(true));
        // The fingerprint belongs to the stored approval. CLI callers send the definition alone.
        server.approved_executable = if server.transport == McpTransport::Stdio {
            old.and_then(|old| old.approved_executable.clone())
        } else {
            None
        };
        let enable = server.enabled.unwrap_or(false);
        // A toggle changes availability only. Compare definitions at the previous enable state
        // so disabling an unchanged executable keeps the binding for its stored credentials.
        server.enabled = old.and_then(|old| old.enabled);
        let changed = was_enabled && old.is_some_and(|old| old != &server);
        server.enabled = Some(enable && !changed);
        if changed {
            server.approved_executable = None;
        }
        server.validate()?;
        if server.transport == McpTransport::Stdio && server.enabled == Some(true) {
            let fingerprint = stdio_executable(&server).map(|(_, fingerprint)| fingerprint);
            if was_enabled
                && !fingerprint
                    .as_ref()
                    .is_ok_and(|actual| Some(actual) == server.approved_executable.as_ref())
            {
                server.enabled = Some(false);
                server.approved_executable = None;
            } else {
                server.approved_executable = Some(fingerprint?);
            }
        }
        self.edit(|doc| set_entry(doc, "mcp", "servers", id, &server))
    }

    pub fn remove_server(&mut self, id: &str) -> Result<()> {
        validate_id(id)?;
        self.edit(|doc| {
            let mcp = ensure_table(doc.as_table_mut(), "mcp")?;
            ensure_table(mcp, "servers")?.remove(id);
            Ok(())
        })
    }

    pub(super) fn edit(
        &mut self,
        change: impl FnOnce(&mut DocumentMut) -> Result<()>,
    ) -> Result<()> {
        let _lock = self.lock_for_edit()?;
        self.apply_edit(change)
    }

    pub(super) fn lock_for_edit(&self) -> Result<File> {
        fs::create_dir_all(&self.home)?;
        crate::set_private_dir_mode(&self.home);
        let path = self.home.join("config.toml.lock");
        refuse_symlink(&path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lock.lock()?;
        self.check_revision()?;
        Ok(lock)
    }

    fn check_revision(&self) -> Result<()> {
        if read_config(&self.home)? != self.revision {
            bail!("personal settings changed; reload them before saving");
        }
        Ok(())
    }

    /// Caller holds the writer lock.
    pub(super) fn apply_edit(
        &mut self,
        change: impl FnOnce(&mut DocumentMut) -> Result<()>,
    ) -> Result<()> {
        let mut doc: DocumentMut = self
            .revision
            .as_deref()
            .unwrap_or_default()
            .parse()
            .map_err(|_| anyhow!("invalid personal settings TOML"))?;
        change(&mut doc)?;
        let next = doc.to_string();
        let mut config = Config::parse(&next)?.0;
        let linked = super::pi_source::Projection::apply(&mut config, &self.home, None);
        self.check_revision()?;
        persist(&self.home, "config.toml", next.as_bytes())?;
        self.take_links(linked);
        self.config = config;
        self.revision = Some(next);
        self.reclaim_credentials();
        Ok(())
    }

    /// Links the catalogs again over the saved `config.toml`, after a catalog file changed.
    /// Caller holds the writer lock.
    pub(super) fn relink(&mut self) -> Result<()> {
        let mut config = Config::parse(self.revision.as_deref().unwrap_or_default())?.0;
        let linked = super::pi_source::Projection::apply(&mut config, &self.home, None);
        self.take_links(linked);
        self.config = config;
        self.reclaim_credentials();
        Ok(())
    }

    fn take_links(&mut self, linked: super::pi_source::Projection) {
        self.pi_source_error = linked.error;
        self.pi_source = linked.status;
        self.catalog_error = linked.own_error;
        self.catalog = linked.own;
    }
}

fn read_config(home: &Path) -> Result<Option<String>> {
    let path = home.join("config.toml");
    refuse_symlink(&path)?;
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).context("could not read personal settings"),
    }
}

pub(super) fn refuse_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => bail!("the personal settings path must be a regular file"),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).context("could not inspect personal settings"),
    }
}

pub(super) fn persist(home: &Path, name: &str, data: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(home)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    let target = home.join(name);
    temp.persist(&target)
        .map_err(|err| err.error)
        .context("could not atomically replace personal settings")?;
    crate::set_private_file_mode(&target);
    Ok(())
}

pub(super) fn ensure_table<'a>(
    table: &'a mut dyn TableLike,
    name: &str,
) -> Result<&'a mut dyn TableLike> {
    if !table.contains_key(name) {
        let mut child = Table::new();
        child.set_implicit(true);
        table.insert(name, Item::Table(child));
    }
    table
        .get_mut(name)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| anyhow!("the settings section {name} must be a table"))
}

pub(super) fn set_entry(
    doc: &mut DocumentMut,
    section: &str,
    collection: &str,
    id: &str,
    value: &impl Serialize,
) -> Result<()> {
    let parent = ensure_table(doc.as_table_mut(), section)?;
    let table = ensure_table(parent, collection)?;
    let mut fields = toml_edit::ser::to_document(value)
        .map_err(|_| anyhow!("could not encode settings"))?
        .into_table();
    // Keep unrecognized fields and their formatting in edited records.
    let entry = ensure_table(table, id)?;
    let owned = match section {
        "agent" => &[
            "kind",
            "program",
            "args",
            "wire",
            "base_url",
            "auth",
            "credential_ref",
            "api_key_env",
            "models",
            "default_model",
            "adaptive_thinking",
            "anthropic_cache_one_hour",
            "max_turn_input_tokens",
            "max_turn_requests",
            "reasoning",
            "max_output_tokens",
            "hooks",
            "mcp_servers",
            "approved_executable",
        ][..],
        _ => &[
            "transport",
            "command",
            "args",
            "env",
            "url",
            "auth",
            "credential_ref",
            "api_key_env",
            "enabled",
            "env_refs",
            "approved_executable",
        ][..],
    };
    for key in owned {
        if let Some(field) = fields.remove(key) {
            let field = if entry.is_dotted() {
                Item::Value(
                    field
                        .into_value()
                        .map_err(|_| anyhow!("could not encode inline settings"))?,
                )
            } else {
                field
            };
            entry.insert(key, field);
        } else {
            entry.remove(key);
        }
    }
    if let Some(table) = table.get_mut(id).and_then(Item::as_table_mut) {
        table.set_implicit(false);
    }
    Ok(())
}
