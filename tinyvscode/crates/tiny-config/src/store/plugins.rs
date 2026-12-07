//! `PLUGIN_GRANTS` consent & signer-continuity records and global/workspace scoped `PLUGIN_KV`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Result, bail};
use redb::{ReadableDatabase, ReadableTable, ReadableTableMetadata as _};
use serde::{Deserialize, Serialize};

use super::{PLUGIN_GRANTS, PLUGIN_KV, PLUGIN_STORAGE_BYTES, Store, failed, key};

/// User-approved permission, `host_permissions`, and `Ed25519` signer grant for an installed plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grant {
    pub enabled: bool,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    pub signer_pubkey: Option<String>,
    pub manifest_sha256: String,
}

impl Grant {
    /// Lists reasons why an updated plugin requires fresh user consent (permission expansion,
    /// new `host_permissions`, or `Ed25519` signer key change/downgrade).
    pub fn escalation_reasons(
        &self,
        requested_permissions: &[String],
        requested_hosts: &[String],
        new_signer_pubkey: Option<&str>,
    ) -> Vec<String> {
        let mut reasons = Vec::new();
        for perm in requested_permissions {
            if !self.permissions.contains(perm) {
                reasons.push(format!("new permission `{perm}`"));
            }
        }
        for host in requested_hosts {
            if !self.host_permissions.contains(host) {
                reasons.push(format!("new host permission `{host}`"));
            }
        }
        match (&self.signer_pubkey, new_signer_pubkey) {
            (Some(_), None) => {
                reasons.push("package downgraded from signed to unsigned".to_owned());
            }
            (Some(prev), Some(next)) if prev != next => {
                reasons.push("signer Ed25519 public key changed".to_owned());
            }
            _ => {}
        }
        reasons
    }

    pub fn needs_approval(
        &self,
        requested_permissions: &[String],
        requested_hosts: &[String],
        new_signer_pubkey: Option<&str>,
    ) -> bool {
        !self
            .escalation_reasons(requested_permissions, requested_hosts, new_signer_pubkey)
            .is_empty()
    }
}

/// Storage partition for `storage.get` / `storage.set` / `storage.delete` / `storage.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginScope<'a> {
    Global,
    Workspace(&'a Path),
}

fn scope_prefix(plugin: &str, scope: PluginScope<'_>) -> String {
    match scope {
        PluginScope::Global => format!("g\0{plugin}\0"),
        PluginScope::Workspace(folder) => format!("w\0{plugin}\0{}\0", key(folder)),
    }
}

impl Store {
    /// Saved [`Grant`] for `plugin_id`, if any.
    pub fn plugin_grant(&self, plugin_id: &str) -> Result<Option<Grant>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(PLUGIN_GRANTS).map_err(failed)?;
        let found = table.get(plugin_id).map_err(failed)?;
        Ok(found.and_then(|v| serde_json::from_slice(v.value()).ok()))
    }

    /// All saved [`Grant`] entries keyed by `plugin_id`.
    pub fn plugin_grants(&self) -> Result<BTreeMap<String, Grant>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(PLUGIN_GRANTS).map_err(failed)?;
        if table.is_empty().map_err(failed)? {
            return Ok(BTreeMap::new());
        }
        let mut out = BTreeMap::new();
        for entry in table.iter().map_err(failed)? {
            let (k, v) = entry.map_err(failed)?;
            if let Ok(grant) = serde_json::from_slice::<Grant>(v.value()) {
                out.insert(k.value().to_owned(), grant);
            }
        }
        Ok(out)
    }

    /// Saves or updates the [`Grant`] for `plugin_id`.
    pub fn set_plugin_grant(&self, plugin_id: &str, grant: &Grant) -> Result<()> {
        let json = serde_json::to_vec(grant).map_err(failed)?;
        let write = self.db.begin_write().map_err(failed)?;
        write
            .open_table(PLUGIN_GRANTS)
            .map_err(failed)?
            .insert(plugin_id, json.as_slice())
            .map_err(failed)?;
        write.commit().map_err(failed)
    }

    /// Deletes the [`Grant`] for `plugin_id`.
    pub fn remove_plugin_grant(&self, plugin_id: &str) -> Result<()> {
        let write = self.db.begin_write().map_err(failed)?;
        write
            .open_table(PLUGIN_GRANTS)
            .map_err(failed)?
            .remove(plugin_id)
            .map_err(failed)?;
        write.commit().map_err(failed)
    }

    /// Legacy unscoped read (`<plugin>\0<name>`).
    pub fn plugin_get(&self, plugin: &str, name: &str) -> Result<Option<Vec<u8>>> {
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(PLUGIN_KV).map_err(failed)?;
        let found = table
            .get(format!("{plugin}\0{name}").as_str())
            .map_err(failed)?;
        Ok(found.map(|value| value.value().to_vec()))
    }

    /// Legacy unscoped write (`<plugin>\0<name>`), capped at [`PLUGIN_STORAGE_BYTES`].
    pub fn plugin_set(&self, plugin: &str, name: &str, value: &[u8]) -> Result<()> {
        let prefix = format!("{plugin}\0");
        self.write_kv_capped(plugin, &prefix, &format!("{prefix}{name}"), value)
    }

    /// Scoped read (`Global` falls back transparently to legacy `<plugin>\0<name>`).
    pub fn plugin_get_scoped(
        &self,
        plugin: &str,
        scope: PluginScope<'_>,
        name: &str,
    ) -> Result<Option<Vec<u8>>> {
        let full = format!("{}{name}", scope_prefix(plugin, scope));
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(PLUGIN_KV).map_err(failed)?;
        if let Some(found) = table.get(full.as_str()).map_err(failed)? {
            return Ok(Some(found.value().to_vec()));
        }
        if matches!(scope, PluginScope::Global)
            && let Some(legacy) = table
                .get(format!("{plugin}\0{name}").as_str())
                .map_err(failed)?
        {
            return Ok(Some(legacy.value().to_vec()));
        }
        Ok(None)
    }

    /// Scoped write capped at [`PLUGIN_STORAGE_BYTES`] per `(plugin, scope)`.
    pub fn plugin_set_scoped(
        &self,
        plugin: &str,
        scope: PluginScope<'_>,
        name: &str,
        value: &[u8],
    ) -> Result<()> {
        let prefix = scope_prefix(plugin, scope);
        let full = format!("{prefix}{name}");
        self.write_kv_capped(plugin, &prefix, &full, value)
    }

    fn write_kv_capped(&self, plugin: &str, prefix: &str, full: &str, value: &[u8]) -> Result<()> {
        let write = self.db.begin_write().map_err(failed)?;
        {
            let mut table = write.open_table(PLUGIN_KV).map_err(failed)?;
            let mut held = full.len() + value.len();
            for entry in table.range(prefix..).map_err(failed)? {
                let (other, stored) = entry.map_err(failed)?;
                if !other.value().starts_with(prefix) {
                    break;
                }
                if other.value() != full {
                    held += other.value().len() + stored.value().len();
                }
            }
            if held > PLUGIN_STORAGE_BYTES {
                bail!(
                    "plugin `{plugin}` may store {PLUGIN_STORAGE_BYTES} bytes; this would be {held}"
                );
            }
            table.insert(full, value).map_err(failed)?;
        }
        write.commit().map_err(failed)
    }

    /// Deletes a single scoped key; returns `true` when an entry existed.
    pub fn plugin_delete_scoped(
        &self,
        plugin: &str,
        scope: PluginScope<'_>,
        name: &str,
    ) -> Result<bool> {
        let full = format!("{}{name}", scope_prefix(plugin, scope));
        let write = self.db.begin_write().map_err(failed)?;
        let removed = {
            let mut table = write.open_table(PLUGIN_KV).map_err(failed)?;
            table.remove(full.as_str()).map_err(failed)?.is_some()
        };
        write.commit().map_err(failed)?;
        Ok(removed)
    }

    /// Lists keys in `(plugin, scope)` starting with `key_prefix`.
    pub fn plugin_list_scoped(
        &self,
        plugin: &str,
        scope: PluginScope<'_>,
        key_prefix: &str,
    ) -> Result<Vec<String>> {
        let base = scope_prefix(plugin, scope);
        let scan_from = format!("{base}{key_prefix}");
        let read = self.db.begin_read().map_err(failed)?;
        let table = read.open_table(PLUGIN_KV).map_err(failed)?;
        let mut keys = Vec::new();
        for entry in table.range(scan_from.as_str()..).map_err(failed)? {
            let (k, _) = entry.map_err(failed)?;
            let raw = k.value();
            if !raw.starts_with(&scan_from) {
                break;
            }
            if let Some(short) = raw.strip_prefix(&base) {
                keys.push(short.to_owned());
            }
        }
        Ok(keys)
    }

    /// Purges all global, workspace, and legacy `PLUGIN_KV` entries for `plugin` (`--purge-data`).
    pub fn plugin_clear_all(&self, plugin: &str) -> Result<usize> {
        let prefixes = [
            format!("g\0{plugin}\0"),
            format!("w\0{plugin}\0"),
            format!("{plugin}\0"),
        ];
        let write = self.db.begin_write().map_err(failed)?;
        let mut removed = 0usize;
        {
            let mut table = write.open_table(PLUGIN_KV).map_err(failed)?;
            let mut doomed = Vec::new();
            for pfx in &prefixes {
                for entry in table.range(pfx.as_str()..).map_err(failed)? {
                    let (k, _) = entry.map_err(failed)?;
                    if !k.value().starts_with(pfx) {
                        break;
                    }
                    doomed.push(k.value().to_owned());
                }
            }
            for k in doomed {
                if table.remove(k.as_str()).map_err(failed)?.is_some() {
                    removed += 1;
                }
            }
        }
        write.commit().map_err(failed)?;
        Ok(removed)
    }
}
