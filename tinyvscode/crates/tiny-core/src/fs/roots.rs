//! Shared workspace-root table (`SingleFolder` and `MultiRoot`) for workspace bridges and chat
//! links, providing symlink-confined path resolution and workspace-relative formatting.

use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};

#[derive(Clone, Debug)]
pub struct RootEntry {
    pub path: PathBuf,
    pub real_path: PathBuf,
    pub name: String,
    pub restricted: bool,
}

impl RootEntry {
    pub fn new(path: PathBuf, name: String, restricted: bool) -> Result<Self> {
        let real_path = path
            .canonicalize()
            .with_context(|| format!("resolving {}", path.display()))?;
        Ok(Self {
            path,
            real_path,
            name,
            restricted,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceRoots {
    pub entries: Vec<RootEntry>,
    pub exclude_globs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedPath {
    /// Display path relative to the workspace (`<root_name>/<rel>` in multi-root, else `<rel>`).
    pub shown: String,
    /// Owning workspace root folder.
    pub root: PathBuf,
    /// Path relative to `root` (for `fs::write_file`).
    pub root_rel: PathBuf,
    /// Full path (`root.join(&root_rel)`).
    pub full: PathBuf,
}

impl ResolvedPath {
    pub fn as_tracked(&self) -> tiny_agent::changeset::TrackedPath<'_> {
        tiny_agent::changeset::TrackedPath {
            root: &self.root,
            root_rel: &self.root_rel,
            full: &self.full,
            shown: &self.shown,
        }
    }
}

impl WorkspaceRoots {
    pub fn from_single(root: &Path, restricted: bool) -> Result<Self> {
        let name = root
            .file_name()
            .map_or_else(|| "root".to_owned(), |s| s.to_string_lossy().into_owned());
        Ok(Self {
            entries: vec![RootEntry::new(root.to_path_buf(), name, restricted)?],
            exclude_globs: tiny_config::DEFAULT_EXCLUDE_GLOBS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        })
    }

    pub fn single(root: &Path, exclude_globs: Vec<String>) -> Self {
        let name = root
            .file_name()
            .map_or_else(|| "root".to_owned(), |s| s.to_string_lossy().into_owned());
        let entries = RootEntry::new(root.to_path_buf(), name, false)
            .map(|e| vec![e])
            .unwrap_or_default();
        Self {
            entries,
            exclude_globs,
        }
    }

    pub fn is_multi(&self) -> bool {
        self.entries.len() > 1
    }

    pub fn socket_roots(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|e| e.path.clone()).collect()
    }

    /// Resolves a relative `MCP` path against the workspace's root(s), enforcing `fs::confined`
    /// and canonical symlink containment inside the matched root.
    pub fn resolve(&self, raw: &str) -> Result<ResolvedPath> {
        let Some(primary) = self.entries.first() else {
            bail!("no folder is open in this window");
        };
        let rel_path = Path::new(raw);
        if self.is_multi() {
            let mut comps = rel_path.components();
            if let Some(Component::Normal(first)) = comps.next() {
                let first_str = first.to_string_lossy();
                if let Some(entry) = self.entries.iter().find(|e| e.name == first_str) {
                    let remainder: PathBuf = comps.collect();
                    if remainder.as_os_str().is_empty() {
                        return Ok(ResolvedPath {
                            shown: entry.name.clone(),
                            root: entry.path.clone(),
                            root_rel: PathBuf::new(),
                            full: entry.path.clone(),
                        });
                    }
                    return confine_in_entry(entry, &remainder, true, raw);
                }
            }
        }
        confine_in_entry(primary, rel_path, self.is_multi(), raw)
    }

    /// Formats an absolute `full` path back into its workspace-relative display form.
    pub fn relative_shown(&self, full: &Path) -> Option<String> {
        let multi = self.is_multi();
        let mut best: Option<(&RootEntry, &Path)> = None;
        for entry in &self.entries {
            if let Ok(rel) = full.strip_prefix(&entry.path)
                && best.is_none_or(|(prev, _)| {
                    entry.path.as_os_str().len() > prev.path.as_os_str().len()
                })
            {
                best = Some((entry, rel));
            } else if let Ok(rel) = full.strip_prefix(&entry.real_path)
                && best.is_none_or(|(prev, _)| {
                    entry.real_path.as_os_str().len() > prev.real_path.as_os_str().len()
                })
            {
                best = Some((entry, rel));
            }
        }
        let (entry, rel) = best?;
        if multi {
            if rel.as_os_str().is_empty() {
                Some(entry.name.clone())
            } else {
                Some(format!("{}/{}", entry.name, rel.to_string_lossy()))
            }
        } else {
            Some(rel.to_string_lossy().into_owned())
        }
    }
}

fn confine_in_entry(
    entry: &RootEntry,
    root_rel: &Path,
    multi: bool,
    raw_label: &str,
) -> Result<ResolvedPath> {
    let full = super::confined(&entry.path, root_rel)?;
    if let Ok(real) = full.canonicalize()
        && !real.starts_with(&entry.real_path)
    {
        bail!("{raw_label} is a link to outside the open folder");
    }
    let shown = if multi {
        format!("{}/{}", entry.name, root_rel.to_string_lossy())
    } else {
        root_rel.to_string_lossy().into_owned()
    };
    Ok(ResolvedPath {
        shown,
        root: entry.path.clone(),
        root_rel: root_rel.to_path_buf(),
        full,
    })
}
