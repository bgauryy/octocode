//! How a server gets onto the machine: install recipes and pinned releases.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// How a server gets onto the machine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Recipe {
    /// `npm install --prefix <home> <package> <extra…>`.
    Npm {
        package: String,
        #[serde(default)]
        extra: Vec<String>,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `uv tool install`, with its tool and bin folders under the server home.
    Uv {
        package: String,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `go install <module>@latest` with `GOBIN` under the server home.
    Go {
        module: String,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `cargo install --root <home> --locked [--git <url>] <package>`.
    Cargo {
        package: String,
        #[serde(default)]
        git: Option<String>,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `rustup component add <component>`: managed by rustup, outside the server home.
    Rustup { component: String },
    /// `gem install --install-dir <home>`; the server starts with `GEM_PATH=<home>`.
    Gem {
        package: String,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `dotnet tool install --tool-path <home>/bin <package>`.
    Dotnet {
        package: String,
        #[serde(default)]
        bin: Option<String>,
    },
    /// Coursier: `cs install --install-dir <home>/bin <package>`.
    Cs {
        package: String,
        #[serde(default)]
        bin: Option<String>,
    },
    /// `ghcup install <package>`: managed by ghcup, outside the server home.
    Ghcup { package: String },
    /// `brew install <formula>`: managed by Homebrew, outside the server home.
    Brew { formula: String },
    /// A pinned GitHub release asset, verified by SHA-256, unpacked into the server home.
    Release(Release),
    /// Shipped by a toolchain: detection only. `detect` (a program and its arguments) prints the
    /// server's path; without it the server is looked up on `PATH`.
    Bundled {
        #[serde(default)]
        detect: Vec<String>,
        /// `std::env::consts::OS` values this detection applies to; empty: all.
        #[serde(default)]
        os: Vec<String>,
        /// What provides the server, for "install X" messages.
        provider: String,
    },
}

/// A pinned GitHub release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// `owner/name`.
    pub repo: String,
    pub tag: String,
    /// For the lock script: the tag family to pick in a repository that releases several
    /// packages.
    #[serde(default)]
    pub tag_prefix: Option<String>,
    #[serde(rename = "asset")]
    pub assets: Vec<Asset>,
}

/// How a release asset is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Archive {
    /// The executable itself.
    #[serde(rename = "raw")]
    Raw,
    /// The executable, gzip-compressed.
    #[serde(rename = "gz")]
    Gz,
    #[serde(rename = "zip")]
    Zip,
    #[serde(rename = "tar.gz")]
    TarGz,
    #[serde(rename = "tar.xz")]
    TarXz,
}

/// One platform's asset of a release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub platform: String,
    /// The asset's file name; `{tag}` and `{version}` are replaced.
    pub name: String,
    pub archive: Archive,
    /// The executable's path inside the unpacked asset; `{tag}` and `{version}` are replaced.
    pub bin: String,
    /// Bytes, from the lock.
    pub size: u64,
    /// Lowercase hex, from the lock. Empty: the download is refused.
    pub sha256: String,
}

impl Recipe {
    /// Whether the recipe installs something (every kind but `bundled`).
    pub fn installable(&self) -> bool {
        !matches!(self, Self::Bundled { .. })
    }

    /// Whether the recipe installs outside the server home, where the editor cannot remove it.
    pub fn global(&self) -> bool {
        matches!(
            self,
            Self::Rustup { .. } | Self::Ghcup { .. } | Self::Brew { .. }
        )
    }

    /// A short name for the UI: "npm", "uv", "release", …
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Npm { .. } => "npm",
            Self::Uv { .. } => "uv",
            Self::Go { .. } => "go",
            Self::Cargo { .. } => "cargo",
            Self::Rustup { .. } => "rustup",
            Self::Gem { .. } => "gem",
            Self::Dotnet { .. } => "dotnet",
            Self::Cs { .. } => "cs",
            Self::Ghcup { .. } => "ghcup",
            Self::Brew { .. } => "brew",
            Self::Release(_) => "release",
            Self::Bundled { .. } => "bundled",
        }
    }

    /// The programs the recipe runs, which must be on `PATH` for it to be usable. `platform`
    /// picks a release's asset, whose archive decides the unpacking tool.
    pub fn tools(&self, platform: &str) -> Vec<&'static str> {
        match self {
            Self::Npm { .. } => vec!["npm"],
            Self::Uv { .. } => vec!["uv"],
            Self::Go { .. } => vec!["go"],
            Self::Cargo { .. } => vec!["cargo"],
            Self::Rustup { .. } => vec!["rustup"],
            Self::Gem { .. } => vec!["gem"],
            Self::Dotnet { .. } => vec!["dotnet"],
            Self::Cs { .. } => vec!["cs"],
            Self::Ghcup { .. } => vec!["ghcup"],
            Self::Brew { .. } => vec!["brew"],
            Self::Release(release) => {
                let mut tools = vec!["curl"];
                match release.asset_for(platform).map(|asset| asset.archive) {
                    Some(Archive::Gz) => tools.push("gzip"),
                    Some(Archive::Zip) => tools.push("unzip"),
                    Some(Archive::TarGz | Archive::TarXz) => tools.push("tar"),
                    Some(Archive::Raw) | None => {}
                }
                tools
            }
            Self::Bundled { .. } => Vec::new(),
        }
    }

    /// Whether the recipe applies on `platform` (a release needs an asset for it; a bundled
    /// detection may name operating systems).
    pub fn applies_on(&self, platform: &str) -> bool {
        match self {
            Self::Release(release) => release.asset_for(platform).is_some(),
            Self::Bundled { os, .. } => {
                let system = platform
                    .split('-')
                    .next()
                    .map(|name| if name == "darwin" { "macos" } else { name });
                os.is_empty() || os.iter().any(|os| Some(os.as_str()) == system)
            }
            _ => true,
        }
    }

    /// Where the recipe puts the server's program inside the server home, for the server whose
    /// program is `program`. `None` for global recipes and detections.
    pub fn installed_program(&self, program: &str, home: &Path, platform: &str) -> Option<PathBuf> {
        let bin = |bin: &Option<String>| home.join("bin").join(bin.as_deref().unwrap_or(program));
        match self {
            Self::Npm { bin: name, .. } => Some(
                home.join("node_modules")
                    .join(".bin")
                    .join(name.as_deref().unwrap_or(program)),
            ),
            Self::Uv { bin: name, .. }
            | Self::Go { bin: name, .. }
            | Self::Cargo { bin: name, .. }
            | Self::Gem { bin: name, .. }
            | Self::Dotnet { bin: name, .. }
            | Self::Cs { bin: name, .. } => Some(bin(name)),
            Self::Release(release) => {
                let asset = release.asset_for(platform)?;
                Some(home.join(&release.tag).join(release.expand(&asset.bin)))
            }
            Self::Rustup { .. } | Self::Ghcup { .. } | Self::Brew { .. } | Self::Bundled { .. } => {
                None
            }
        }
    }

    /// Environment the installed server needs at launch.
    pub fn launch_env(&self, home: &Path) -> Vec<(String, String)> {
        match self {
            Self::Gem { .. } => {
                vec![("GEM_PATH".to_owned(), home.to_string_lossy().into_owned())]
            }
            _ => Vec::new(),
        }
    }
}

impl Release {
    /// The asset for a platform: its own, else a platform-independent one.
    pub fn asset_for(&self, platform: &str) -> Option<&Asset> {
        self.assets
            .iter()
            .find(|asset| asset.platform == platform)
            .or_else(|| self.assets.iter().find(|asset| asset.platform == "any"))
    }

    /// `{tag}` and `{version}` (the tag without a leading `v`) replaced.
    pub fn expand(&self, template: &str) -> String {
        let version = self.tag.strip_prefix('v').unwrap_or(&self.tag);
        template
            .replace("{tag}", &self.tag)
            .replace("{version}", version)
    }

    /// The asset's download address under `base` (`https://github.com`, or a test's `file://`
    /// folder).
    pub fn url(&self, base: &str, asset: &Asset) -> String {
        format!(
            "{}/{}/releases/download/{}/{}",
            base.trim_end_matches('/'),
            self.repo,
            self.tag,
            self.expand(&asset.name)
        )
    }
}
