//! Multi-source plugin package installer, `.partial` staging, symlink containment,
//! `Ed25519` signature verification (`bgauryy/tiny-editor/plugins`), `.install.toml` receipts,
//! recoverable commits and uninstallation ([`commit`]).

mod archive;
mod commit;
mod source;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use archive::verify_contained_tree;
pub use commit::{recover_interrupted_updates, uninstall_plugin};
pub use source::{PackageSource, RegistryEntry, RegistryIndex};

use archive::{MAX_UNPACKED_BYTES, copy_dir_contained, locate_manifest_root, unpack_archive};
use source::download_bytes;

use crate::Plugin;
use crate::manifest::PluginManifest;
use crate::sig::{TrustTier, hex_encode, verify_directory};

/// Canonical repository `URL` for formal `tinyeditor` plugins.
pub const FORMAL_PLUGINS_REPO: &str = "https://github.com/bgauryy/tiny-editor/plugins";
/// Default raw catalog index `URL` for `tinyeditor --plugin install <id>`.
pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml";

const MAX_ARCHIVE_BYTES: u64 = 64 << 20;

/// Provenance receipt written by the host to `~/.tinyeditor/plugins/<id>/.install.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallReceipt {
    pub id: String,
    pub version: String,
    pub source: String,
    pub package_sha256: String,
    pub manifest_sha256: String,
    pub trust: TrustTier,
    pub dev_link: bool,
}

/// Staged, verified package ready for user consent review before activation.
#[derive(Debug)]
pub struct StagedInstall {
    pub staging_dir: PathBuf,
    pub package_root: PathBuf,
    pub source: PackageSource,
    pub manifest: PluginManifest,
    pub manifest_sha256: String,
    pub package_sha256: String,
    pub trust: TrustTier,
    pub total_bytes: u64,
}

impl StagedInstall {
    /// Human-readable summary of contributions for the pre-activation consent modal or CLI.
    pub fn contribution_summary(&self) -> Vec<String> {
        let m = &self.manifest;
        let mut lines = Vec::new();
        if !m.commands.is_empty() {
            lines.push(format!("{} command(s)", m.commands.len()));
        }
        if !m.keybindings.is_empty() {
            lines.push(format!("{} shortcut(s)", m.keybindings.len()));
        }
        if !m.views.is_empty() {
            let places: Vec<&str> = m.views.iter().map(|v| v.placement.name()).collect();
            lines.push(format!("{} view(s) ({})", m.views.len(), places.join(", ")));
        }
        if !m.status.is_empty() {
            lines.push(format!("{} footer status item(s)", m.status.len()));
        }
        if !m.menus.is_empty() {
            lines.push(format!("{} menu item(s)", m.menus.len()));
        }
        if !m.subscriptions.is_empty() {
            lines.push(format!("{} event listener(s)", m.subscriptions.len()));
        }
        if !m.agent.tool.is_empty() {
            lines.push(format!("{} MCP agent tool(s)", m.agent.tool.len()));
        }
        if !m.languages.is_empty() || !m.servers.is_empty() {
            lines.push(format!(
                "{} language(s), {} LSP server(s)",
                m.languages.len(),
                m.servers.len()
            ));
        }
        lines
    }
}

/// Stages, unpacks, confines, validates, and verifies `Ed25519` signatures in `<plugins_dir>/.partial/`.
pub fn stage_install(
    plugins_dir: &Path,
    source: &PackageSource,
    registry_url_override: Option<&str>,
    extra_official_pubkeys: &[String],
) -> Result<StagedInstall> {
    let partial_root = plugins_dir.join(".partial");
    std::fs::create_dir_all(&partial_root)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let staging_dir = partial_root.join(format!("stage-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&staging_dir)?;

    let result = stage_inner(
        &staging_dir,
        source,
        registry_url_override,
        extra_official_pubkeys,
    );
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    result
}

fn stage_inner(
    staging_dir: &Path,
    source: &PackageSource,
    registry_url_override: Option<&str>,
    extra_official_pubkeys: &[String],
) -> Result<StagedInstall> {
    let unpacked_dir = staging_dir.join("pkg");
    std::fs::create_dir_all(&unpacked_dir)?;

    let expected_entry =
        fetch_or_unpack_source(staging_dir, &unpacked_dir, source, registry_url_override)?;
    let package_root = locate_manifest_root(&unpacked_dir)?;
    let total_bytes = verify_contained_tree(&package_root)?;
    if total_bytes > MAX_UNPACKED_BYTES {
        bail!("unpacked plugin size ({total_bytes} bytes) exceeds {MAX_UNPACKED_BYTES} bytes");
    }

    let (package_sha256, trust) = verify_directory(&package_root, extra_official_pubkeys)?;
    if let Some(reg) = &expected_entry {
        if package_sha256 != reg.package_sha256 {
            bail!(
                "registry package_sha256 mismatch: index says `{}`, unpacked `{package_sha256}`",
                reg.package_sha256
            );
        }
        if !matches!(trust, TrustTier::VerifiedOfficial { .. }) {
            bail!(
                "formal registry plugin `{}` is not signed by an official `tinyeditor` key",
                reg.id
            );
        }
    }

    let manifest_bytes = std::fs::read(package_root.join("plugin.toml"))?;
    let manifest_sha256 = hex_encode(&Sha256::digest(&manifest_bytes));

    let plugin = Plugin::from_folder(&package_root, Box::new(crate::NoHost))?;
    plugin.validate_module_imports()?;
    let manifest = plugin.manifest().clone();

    if let Some(reg) = &expected_entry
        && manifest.id != reg.id
    {
        bail!(
            "registry entry id `{}` does not match manifest id `{}`",
            reg.id,
            manifest.id
        );
    }

    Ok(StagedInstall {
        staging_dir: staging_dir.to_path_buf(),
        package_root,
        source: source.clone(),
        manifest,
        manifest_sha256,
        package_sha256,
        trust,
        total_bytes,
    })
}

fn fetch_or_unpack_source(
    staging_dir: &Path,
    unpacked_dir: &Path,
    source: &PackageSource,
    registry_url_override: Option<&str>,
) -> Result<Option<RegistryEntry>> {
    match source {
        PackageSource::Registry { id } => {
            let index_url = registry_url_override
                .map(str::to_owned)
                .or_else(|| std::env::var("TINYEDITOR_PLUGIN_REGISTRY").ok())
                .unwrap_or_else(|| DEFAULT_REGISTRY_URL.to_owned());
            let index_bytes = download_bytes(&index_url, 2 << 20)?;
            let index_text =
                String::from_utf8(index_bytes).context("registry index is not UTF-8")?;
            let index = RegistryIndex::parse(&index_text)?;
            let entry = index
                .plugin
                .into_iter()
                .find(|p| p.id == *id)
                .ok_or_else(|| {
                    anyhow!("plugin `{id}` was not found in formal catalog `{index_url}`")
                })?;
            let archive_file = staging_dir.join("download.tinyplugin");
            let bytes = download_bytes(&entry.download_url, MAX_ARCHIVE_BYTES)?;
            let actual_sha = hex_encode(&Sha256::digest(&bytes));
            if actual_sha != entry.archive_sha256 {
                bail!(
                    "registry archive SHA-256 mismatch for `{id}`: expected `{}`, got `{actual_sha}`",
                    entry.archive_sha256
                );
            }
            std::fs::write(&archive_file, &bytes)?;
            unpack_archive(&archive_file, unpacked_dir)?;
            Ok(Some(entry))
        }
        PackageSource::GitHub {
            owner,
            repo,
            git_ref,
        } => {
            let reference = git_ref.as_deref().unwrap_or("HEAD");
            let url = format!("https://github.com/{owner}/{repo}/archive/{reference}.tar.gz");
            let bytes = download_bytes(&url, MAX_ARCHIVE_BYTES)?;
            let archive_file = staging_dir.join("github.tar.gz");
            std::fs::write(&archive_file, &bytes)?;
            unpack_archive(&archive_file, unpacked_dir)?;
            Ok(None)
        }
        PackageSource::ArchiveUrl { url } => {
            let bytes = download_bytes(url, MAX_ARCHIVE_BYTES)?;
            let archive_file = staging_dir.join("download.archive");
            std::fs::write(&archive_file, &bytes)?;
            unpack_archive(&archive_file, unpacked_dir)?;
            Ok(None)
        }
        PackageSource::Archive { path } => {
            let meta = std::fs::metadata(path)
                .with_context(|| format!("could not read {}", path.display()))?;
            if meta.len() > MAX_ARCHIVE_BYTES {
                bail!(
                    "archive {} exceeds {MAX_ARCHIVE_BYTES} bytes",
                    path.display()
                );
            }
            unpack_archive(path, unpacked_dir)?;
            Ok(None)
        }
        PackageSource::LocalDir { path, .. } => {
            if !path.is_dir() {
                bail!("local plugin folder {} does not exist", path.display());
            }
            copy_dir_contained(path, unpacked_dir)?;
            Ok(None)
        }
    }
}
