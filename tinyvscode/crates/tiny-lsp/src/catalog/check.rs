//! The rules every catalog keeps; the tests say what each protects.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};

use anyhow::{Result, bail};

use super::{Catalog, PLATFORMS, Recipe, Release, ServerEntry};

impl Catalog {
    /// The rules every catalog keeps; see the module tests for what each protects.
    pub(super) fn check(&self) -> Result<()> {
        for language in &self.languages {
            check_language(&language.name, &language.extensions)?;
        }
        let mut names = HashSet::new();
        let mut preferred = HashMap::new();
        for server in &self.servers {
            if !names.insert(server.name.as_str()) {
                bail!("server {} is listed twice", server.name);
            }
            self.check_server(server, &mut preferred)?;
        }
        Ok(())
    }

    /// One server's rules; `preferred` collects which standalone server each key prefers.
    fn check_server<'a>(
        &self,
        server: &'a ServerEntry,
        preferred: &mut HashMap<&'a str, &'a str>,
    ) -> Result<()> {
        let name = &server.name;
        if server.command.split_whitespace().next().is_none() {
            bail!("server {name} has no command");
        }
        if server.command.contains(['\'', '"', '\\']) {
            bail!("server {name}: a catalog command is plain words, with no quote or backslash");
        }
        // Both name folders under the servers directory.
        for (what, folder) in [
            ("name", Some(name.as_str())),
            ("home", server.home.as_deref()),
        ] {
            if let Some(folder) = folder
                && !is_one_folder(folder)
            {
                bail!("server {name}: `{what}` must be one folder name, not `{folder}`");
            }
        }
        if server.install.is_empty() {
            bail!("server {name} has no install recipe and no detection");
        }
        for key in &server.languages {
            if self.language_of_key(key).is_none() {
                bail!("server {name}: `{key}` is no language's extension");
            }
        }
        for key in &server.preferred {
            if !server.languages.contains(key) {
                bail!("server {name} is preferred for `{key}`, which it does not serve");
            }
            if server.standalone
                && let Some(other) = preferred.insert(key.as_str(), name.as_str())
            {
                bail!("`{key}` has two preferred servers: {other} and {name}");
            }
        }
        for recipe in &server.install {
            if let Recipe::Release(release) = recipe {
                check_release(name, release)?;
            }
        }
        Ok(())
    }
}

/// A language's extensions: at least one, each lowercase and without a dot.
fn check_language(language: &str, extensions: &[String]) -> Result<()> {
    if extensions.is_empty() {
        bail!("language {language} has no extension");
    }
    for extension in extensions {
        if extension.is_empty()
            || extension.starts_with('.')
            || *extension != extension.to_lowercase()
        {
            bail!("language {language}: `{extension}` is not a lowercase extension without a dot");
        }
    }
    Ok(())
}

/// A release recipe: an `owner/name` repo, a tag that stays inside the server home, and
/// assets with known, distinct platforms, a relative bin and a lowercase SHA-256 (or none).
fn check_release(name: &str, release: &Release) -> Result<()> {
    if !is_repo_slug(&release.repo) {
        bail!(
            "server {name}: repo `{}` must be `owner/name`",
            release.repo
        );
    }
    if release.assets.is_empty() {
        bail!("server {name}: a release recipe with no asset");
    }
    // The tag names the install folder (`<home>/<tag>`); `@scope/pkg@1` nests.
    let tag = Path::new(&release.tag);
    if tag.is_absolute()
        || tag
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        bail!(
            "server {name}: tag `{}` must stay inside the server home",
            release.tag
        );
    }
    let mut platforms = HashSet::new();
    for asset in &release.assets {
        if !PLATFORMS.contains(&asset.platform.as_str()) {
            bail!("server {name}: unknown platform `{}`", asset.platform);
        }
        if !platforms.insert(asset.platform.as_str()) {
            bail!(
                "server {name}: platform `{}` has two assets",
                asset.platform
            );
        }
        let bin = Path::new(&asset.bin);
        if asset.bin.is_empty()
            || bin.is_absolute()
            || bin
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            bail!(
                "server {name}: asset bin `{}` must be a relative path inside the asset",
                asset.bin
            );
        }
        let hex = asset
            .sha256
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if !(asset.sha256.is_empty() || (asset.sha256.len() == 64 && hex)) {
            bail!(
                "server {name}: `{}` is not a lowercase SHA-256",
                asset.sha256
            );
        }
    }
    Ok(())
}

/// Whether `name` is a single ordinary folder name (no separator, not `.` or `..`).
fn is_one_folder(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
        && !name.contains(['/', '\\'])
}

/// Whether `repo` is `owner/name` with safe URL/path characters and no `.` or `..`.
fn is_repo_slug(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    [owner, name].into_iter().all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    })
}
