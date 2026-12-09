//! The language-server catalog: which servers exist, which files they serve, how they start and
//! how each can be installed.
//!
//! The data lives in `catalog.toml` beside this crate's manifest and is compiled into the binary
//! ([`Catalog::embedded`]). It comes from the verified install matrix; a release asset's size and
//! SHA-256 are filled by `scripts/lsp-lock.mjs` from the GitHub release API, never typed. A file
//! is matched by its *key*: its lowercase extension, or for a file a language names exactly
//! (`Dockerfile`, `CMakeLists.txt`) that language's first extension ([`Catalog::key_of`]).
//!
//! Nothing here runs a program: [`crate::detect`] finds servers and plans offers,
//! [`crate::install`] runs recipes.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The catalog source compiled into the binary.
pub const CATALOG_TOML: &str = include_str!("../../catalog.toml");

/// The platforms a release asset can name. `any` is a platform-independent asset.
pub const PLATFORMS: &[&str] = &[
    "darwin-arm64",
    "darwin-x64",
    "linux-x64",
    "linux-arm64",
    "linux-x64-musl",
    "linux-arm64-musl",
    "any",
];

/// The parsed catalog.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(rename = "language", default)]
    pub languages: Vec<Language>,
    #[serde(rename = "server", default)]
    pub servers: Vec<ServerEntry>,
}

mod check;
mod entry;
mod language_id;
mod recipe;

pub use entry::{Language, Runtime, ServerEntry};
pub use recipe::{Archive, Asset, Recipe, Release};

impl Catalog {
    /// The catalog compiled into the binary. Its validity is a test of this crate
    /// (`the_embedded_catalog_keeps_every_rule`); were it ever invalid, no server would be
    /// offered rather than the editor failing.
    pub fn embedded() -> &'static Self {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            Self::parse(CATALOG_TOML).unwrap_or(Self {
                languages: Vec::new(),
                servers: Vec::new(),
            })
        })
    }

    /// Parses and checks a catalog.
    pub fn parse(text: &str) -> Result<Self> {
        let table: toml::Table = toml::from_str(text).context("the server catalog is not valid")?;
        let json = toml_value_to_json(toml::Value::Table(table))
            .context("the server catalog is not valid")?;
        let catalog: Self =
            serde_json::from_value(json).context("the server catalog is not valid")?;
        catalog.check()?;
        Ok(catalog)
    }

    /// This catalog with servers declared elsewhere added: each a `[[server]]` table in the
    /// catalog's shape (a plugin's, with where it came from for messages). A server with a
    /// listed name replaces it; its `preferred` keys move the preference to it; an extension
    /// no language has becomes a language of its own, named by the extension. A table may not
    /// carry a toolchain `detect` (it would run a program the moment a folder opens, with no
    /// click). Each table is checked with the whole catalog's rules; a failing one is left out
    /// and its problem returned, the others are added.
    pub fn with_extra(
        &self,
        servers: impl IntoIterator<Item = (String, toml::Table)>,
    ) -> (Self, Vec<String>) {
        let mut catalog = self.clone();
        let mut problems = Vec::new();
        for (origin, table) in servers {
            match catalog.add(table) {
                Ok(next) => catalog = next,
                Err(err) => problems.push(format!("{origin}: {err:#}")),
            }
        }
        (catalog, problems)
    }

    /// The catalog with one more server, checked.
    fn add(&self, table: toml::Table) -> Result<Self> {
        let json = toml_value_to_json(toml::Value::Table(table))
            .context("the `[[server]]` table is not in the catalog's shape")?;
        let server: ServerEntry = serde_json::from_value(json)
            .context("the `[[server]]` table is not in the catalog's shape")?;
        if server
            .install
            .iter()
            .any(|recipe| matches!(recipe, Recipe::Bundled { detect, .. } if !detect.is_empty()))
        {
            bail!(
                "server {}: `detect` is for the built-in catalog only",
                server.name
            );
        }
        let mut next = self.clone();
        next.servers.retain(|known| known.name != server.name);
        for known in &mut next.servers {
            known
                .preferred
                .retain(|key| !server.preferred.contains(key));
        }
        for key in &server.languages {
            if next.language_of_key(key).is_none() {
                next.languages.push(Language {
                    name: key.clone(),
                    extensions: vec![key.clone()],
                    filenames: Vec::new(),
                    manifests: Vec::new(),
                });
            }
        }
        next.servers.push(server);
        next.check()?;
        Ok(next)
    }

    pub fn server(&self, name: &str) -> Option<&ServerEntry> {
        self.servers.iter().find(|server| server.name == name)
    }

    pub fn language(&self, name: &str) -> Option<&Language> {
        self.languages.iter().find(|language| language.name == name)
    }

    /// The language a file key belongs to.
    pub fn language_of_key(&self, key: &str) -> Option<&Language> {
        self.languages
            .iter()
            .find(|language| language.extensions.iter().any(|extension| extension == key))
    }

    /// A file's key: the language's first extension for a file it names exactly, otherwise the
    /// lowercase extension. `None` for a file with neither.
    pub fn key_of(&self, path: &Path) -> Option<String> {
        let name = path.file_name()?.to_str()?;
        if let Some(language) = self
            .languages
            .iter()
            .find(|language| language.filenames.iter().any(|known| known == name))
        {
            return language.extensions.first().cloned();
        }
        let extension = path.extension()?.to_str()?;
        Some(extension.to_lowercase())
    }

    /// The servers offered alone for a key, the preferred one first, then in catalog order.
    pub fn servers_for(&self, key: &str) -> Vec<&ServerEntry> {
        let mut servers: Vec<&ServerEntry> = self
            .servers
            .iter()
            .filter(|server| {
                server.standalone && server.languages.iter().any(|served| served == key)
            })
            .collect();
        servers.sort_by_key(|server| !server.preferred.iter().any(|preferred| preferred == key));
        servers
    }
}

/// This machine's platform id: `darwin-arm64`, `linux-x64`, `linux-x64-musl`, …
pub fn platform_id() -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    match std::env::consts::OS {
        "macos" => format!("darwin-{arch}"),
        "linux" if is_musl() => format!("linux-{arch}-musl"),
        "linux" => format!("linux-{arch}"),
        other => format!("{other}-{arch}"),
    }
}

/// Whether this Linux links musl (Alpine): its loader is `/lib/ld-musl-*`.
fn is_musl() -> bool {
    std::fs::read_dir("/lib").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("ld-musl-"))
    })
}

/// The folder servers install into, under the editor's home folder (`~/.tinyeditor`).
pub fn servers_dir(editor_home: &Path) -> PathBuf {
    editor_home.join("servers")
}

fn toml_value_to_json(val: toml::Value) -> Result<serde_json::Value> {
    Ok(match val {
        toml::Value::String(s) => serde_json::Value::String(s),
        toml::Value::Integer(n) => serde_json::Value::Number(n.into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .context("non-finite float in TOML")?,
        toml::Value::Boolean(b) => serde_json::Value::Bool(b),
        toml::Value::Datetime(dt) => serde_json::Value::String(dt.to_string()),
        toml::Value::Array(items) => serde_json::Value::Array(
            items
                .into_iter()
                .map(toml_value_to_json)
                .collect::<Result<Vec<_>>>()?,
        ),
        toml::Value::Table(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                out.insert(k, toml_value_to_json(v)?);
            }
            serde_json::Value::Object(out)
        }
    })
}

#[cfg(test)]
mod tests;
