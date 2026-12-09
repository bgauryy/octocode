//! Install-source specifiers (`Registry`, `GitHub`, `Archive`, `LocalDir`), catalog index,
//! and bounded `HTTPS` download helper.

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use super::FORMAL_PLUGINS_REPO;
use crate::manifest::is_valid_plugin_id;

/// Entry in `plugins/index.toml` at `https://github.com/bgauryy/tiny-editor/plugins`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default)]
    pub homepage: Option<String>,
    pub download_url: String,
    pub archive_sha256: String,
    pub package_sha256: String,
    pub public_key: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub host_permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryIndex {
    pub registry_version: u32,
    #[serde(default)]
    pub plugin: Vec<RegistryEntry>,
}

impl RegistryIndex {
    pub fn parse(text: &str) -> Result<Self> {
        let idx: Self = crate::manifest::types::decode_toml_str(text)
            .map_err(|e| anyhow!("invalid registry index: {e}"))?;
        if idx.registry_version != 1 {
            bail!(
                "unsupported `registry_version = {}` (expected 1)",
                idx.registry_version
            );
        }
        Ok(idx)
    }
}

/// Origin from which a plugin is installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PackageSource {
    Registry {
        id: String,
    },
    GitHub {
        owner: String,
        repo: String,
        git_ref: Option<String>,
    },
    ArchiveUrl {
        url: String,
    },
    Archive {
        path: PathBuf,
    },
    LocalDir {
        path: PathBuf,
        dev_link: bool,
    },
}

impl PackageSource {
    pub fn parse(spec: &str, dev_link: bool) -> Result<Self> {
        let s = spec.trim();
        if s.is_empty() {
            bail!("empty plugin source");
        }
        if let Some(id) = s.strip_prefix("registry:") {
            if !is_valid_plugin_id(id) {
                bail!("invalid registry plugin id `{id}`");
            }
            return Ok(Self::Registry { id: id.to_owned() });
        }
        if let Some(gh) = s.strip_prefix("github:") {
            return parse_github_slug(gh);
        }
        if let Some(rest) = s.strip_prefix("https://github.com/") {
            return parse_github_https_url(s, rest);
        }
        if (s.starts_with("https://")
            || s.starts_with("http://127.0.0.1:")
            || s.starts_with("file://"))
            && is_archive_name(s)
        {
            return Ok(Self::ArchiveUrl { url: s.to_owned() });
        }
        let candidate = PathBuf::from(s);
        if candidate.exists() || s.contains('/') || s.contains('\\') || s.starts_with('.') {
            if is_archive_name(s) {
                return Ok(Self::Archive { path: candidate });
            }
            return Ok(Self::LocalDir {
                path: candidate,
                dev_link,
            });
        }
        if is_valid_plugin_id(s) {
            return Ok(Self::Registry { id: s.to_owned() });
        }
        bail!(
            "unrecognized plugin source `{s}` (use `<id>`, `github:<owner>/<repo>[@tag]`, or a local path)"
        )
    }

    pub fn display_label(&self) -> String {
        match self {
            Self::Registry { id } => format!("{FORMAL_PLUGINS_REPO}/{id}"),
            Self::GitHub {
                owner,
                repo,
                git_ref: Some(r),
            } => format!("github:{owner}/{repo}@{r}"),
            Self::GitHub {
                owner,
                repo,
                git_ref: None,
            } => format!("github:{owner}/{repo}"),
            Self::ArchiveUrl { url } => url.clone(),
            Self::Archive { path } => path.display().to_string(),
            Self::LocalDir { path, dev_link } => {
                if *dev_link {
                    format!("{} (dev link)", path.display())
                } else {
                    path.display().to_string()
                }
            }
        }
    }
}

fn parse_github_https_url(full_url: &str, rest: &str) -> Result<PackageSource> {
    let without_query = rest.split(['?', '#']).next().unwrap_or(rest);
    let trimmed = without_query.trim_end_matches('/');
    let segs: Vec<&str> = trimmed.split('/').filter(|p| !p.is_empty()).collect();
    if segs.len() < 2 {
        bail!("invalid GitHub URL `{full_url}`");
    }
    let (owner, repo) = (segs[0], segs[1].strip_suffix(".git").unwrap_or(segs[1]));
    if segs.len() == 2 {
        return parse_github_slug(&format!("{owner}/{repo}"));
    }
    match segs[2] {
        "tree" if segs.len() >= 4 => parse_github_slug(&format!("{owner}/{repo}@{}", segs[3])),
        "releases" if segs.len() == 3 => parse_github_slug(&format!("{owner}/{repo}")),
        "releases" if segs.len() >= 5 && segs[3] == "tag" => {
            parse_github_slug(&format!("{owner}/{repo}@{}", segs[4]))
        }
        "releases" if segs.len() >= 6 && segs[3] == "download" => {
            if !is_archive_name(segs.last().copied().unwrap_or("")) {
                bail!(
                    "GitHub release asset `{full_url}` must be a `.tinyplugin`, `.tar.gz`, `.tgz`, or `.zip` archive"
                );
            }
            Ok(PackageSource::ArchiveUrl {
                url: full_url.to_owned(),
            })
        }
        "archive" if is_archive_name(trimmed) => Ok(PackageSource::ArchiveUrl {
            url: full_url.to_owned(),
        }),
        _ => bail!(
            "unsupported GitHub URL `{full_url}` (expected repo root, `/tree/<ref>`, `/releases/tag/<tag>`, or `/releases/download/<tag>/<asset>`)"
        ),
    }
}

fn is_archive_name(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") {
        return true;
    }
    std::path::Path::new(s)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("tinyplugin")
                || ext.eq_ignore_ascii_case("tgz")
                || ext.eq_ignore_ascii_case("zip")
        })
}

fn is_slug_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn parse_github_slug(raw: &str) -> Result<PackageSource> {
    let (repo_part, git_ref) = match raw.split_once('@') {
        Some((r, tag)) => (r, Some(tag.to_owned())),
        None => (raw, None),
    };
    let Some((owner, repo)) = repo_part.split_once('/') else {
        bail!("GitHub source `{raw}` must be `<owner>/<repo>[@<tag>]`");
    };
    if repo.contains('/') || !is_slug_part(owner) || !is_slug_part(repo) {
        bail!("invalid GitHub repository slug `{repo_part}`");
    }
    if let Some(r) = &git_ref
        && !is_slug_part(r)
    {
        bail!("invalid GitHub ref `{r}`");
    }
    Ok(PackageSource::GitHub {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
        git_ref,
    })
}

pub(super) fn download_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>> {
    if let Some(local_path) = url.strip_prefix("file://") {
        let meta = std::fs::metadata(local_path)
            .with_context(|| format!("could not read {local_path}"))?;
        if meta.len() > max_bytes {
            bail!("{local_path} exceeds {max_bytes} bytes");
        }
        return std::fs::read(local_path).with_context(|| format!("could not read {local_path}"));
    }
    let max_usize = usize::try_from(max_bytes).unwrap_or(usize::MAX);
    let mut current_url = url.trim().to_owned();
    for hop in 0..=5usize {
        if !current_url.starts_with("https://") && !current_url.starts_with("http://127.0.0.1:") {
            bail!("plugin download URL `{current_url}` must use `https://`");
        }
        let connect_to = crate::net::resolve_and_pin_url(&current_url)?;
        let proto = if current_url.starts_with("https://") {
            "=https"
        } else {
            "=http"
        };
        let output = Command::new("curl")
            .args([
                "--proto",
                proto,
                "--silent",
                "--show-error",
                "--include",
                "--max-redirs",
                "0",
                "--connect-to",
                &connect_to,
                "--connect-timeout",
                "10",
                "--max-time",
                "60",
                "--max-filesize",
                &max_bytes.to_string(),
                &current_url,
            ])
            .output()
            .context("could not run `curl` to download plugin")?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("download failed for `{current_url}`: {}", stderr.trim());
        }
        let (status, headers, body) =
            crate::net::parse_http_response_bounded(&output.stdout, max_usize)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = headers.get("location")
        {
            if hop == 5 {
                bail!("too many HTTP redirects downloading `{url}`");
            }
            current_url = crate::net::resolve_redirect(&current_url, loc)?;
            continue;
        }
        if !(200..300).contains(&status) {
            bail!("download failed for `{current_url}`: HTTP {status}");
        }
        return Ok(body);
    }
    bail!("redirect loop downloading `{url}`")
}
