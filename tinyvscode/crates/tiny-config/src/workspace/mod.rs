//! Workspace specifications (`NoWorkspace`, `SingleFolder`, `MultiRoot`).

mod jsonc;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
pub use jsonc::strip_jsonc;
use serde::{Deserialize, Serialize};

/// Hard ceiling on folders inside one multi-root workspace.
pub const MAX_WORKSPACE_ROOTS: usize = 16;

/// Returns `true` when `path` has a `.code-workspace` extension.
pub fn is_workspace_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("code-workspace"))
}

/// One root folder entry inside a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFolderSpec {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl WorkspaceFolderSpec {
    pub fn new(path: &Path) -> Self {
        Self {
            path: crate::store::canonical_or_clean(path),
            name: None,
        }
    }

    pub fn display_name(&self) -> String {
        if let Some(name) = self.name.as_deref().filter(|s| !s.trim().is_empty()) {
            return name.to_owned();
        }
        folder_leaf_name(&self.path)
    }
}

/// What a `tinyeditor` window or warm slot currently has open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceSpec {
    /// Welcome / empty window with no open folder.
    #[default]
    NoWorkspace,
    /// Classic single-folder workspace.
    SingleFolder(PathBuf),
    /// Multi-root workspace backed by an optional `.code-workspace` file.
    MultiRoot {
        file: Option<PathBuf>,
        name: Option<String>,
        folders: Vec<WorkspaceFolderSpec>,
    },
}

impl WorkspaceSpec {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::NoWorkspace)
    }

    /// Resolves either a folder path or a `.code-workspace` file into a `WorkspaceSpec`.
    pub fn from_open_target(target: &Path) -> Result<Self> {
        if is_workspace_file(target) {
            return Self::load_workspace_file(target);
        }
        Ok(Self::SingleFolder(crate::store::canonical_or_clean(target)))
    }

    /// Canonical key used for `SESSION` and `RECENT` records.
    /// `SingleFolder` matches `store::key(&folder)` byte-for-byte for backward compatibility.
    pub fn storage_key(&self) -> String {
        match self {
            Self::NoWorkspace => "__welcome__".to_owned(),
            Self::SingleFolder(folder) => crate::store::key(folder),
            Self::MultiRoot {
                file: Some(file), ..
            } => format!("wsfile:{}", crate::store::key(file)),
            Self::MultiRoot {
                file: None,
                folders,
                ..
            } => {
                let mut hash = 0xcbf2_9ce4_8422_2325_u64;
                for folder in folders {
                    for byte in crate::store::key(&folder.path).as_bytes() {
                        hash ^= u64::from(*byte);
                        hash = hash.wrapping_mul(0x0100_0000_01b3);
                    }
                    hash ^= 0xff;
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
                format!("adhoc:{hash:016x}")
            }
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::NoWorkspace => "Welcome".to_owned(),
            Self::SingleFolder(folder) => folder_leaf_name(folder),
            Self::MultiRoot {
                name: Some(name), ..
            } if !name.trim().is_empty() => name.clone(),
            Self::MultiRoot {
                file: Some(file), ..
            } => file.file_stem().map_or_else(
                || "Workspace".to_owned(),
                |s| s.to_string_lossy().into_owned(),
            ),
            Self::MultiRoot { folders, .. } => match folders.as_slice() {
                [] => "Untitled Workspace".to_owned(),
                [only] => only.display_name(),
                [first, rest @ ..] => format!("{} (+{})", first.display_name(), rest.len()),
            },
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::NoWorkspace => String::new(),
            Self::SingleFolder(folder) => tilde_path(folder),
            Self::MultiRoot {
                file: Some(file),
                folders,
                ..
            } => format!("{} ({} folders)", tilde_path(file), folders.len()),
            Self::MultiRoot {
                file: None,
                folders,
                ..
            } => format!("{} folders (unsaved workspace)", folders.len()),
        }
    }

    pub fn roots(&self) -> Vec<WorkspaceFolderSpec> {
        match self {
            Self::NoWorkspace => Vec::new(),
            Self::SingleFolder(folder) => vec![WorkspaceFolderSpec {
                path: folder.clone(),
                name: None,
            }],
            Self::MultiRoot { folders, .. } => folders.clone(),
        }
    }

    pub fn primary_root(&self) -> Option<&Path> {
        match self {
            Self::NoWorkspace => None,
            Self::SingleFolder(folder) => Some(folder.as_path()),
            Self::MultiRoot { folders, .. } => folders.first().map(|f| f.path.as_path()),
        }
    }

    pub fn workspace_file(&self) -> Option<&Path> {
        match self {
            Self::MultiRoot { file, .. } => file.as_deref(),
            Self::NoWorkspace | Self::SingleFolder(_) => None,
        }
    }

    /// Adds `folder` to this workspace, promoting `SingleFolder` to `MultiRoot` when distinct.
    pub fn with_added_folder(&self, folder: &Path) -> Result<Self> {
        let clean = crate::store::canonical_or_clean(folder);
        let new_key = crate::store::key(&clean);
        match self {
            Self::NoWorkspace => Ok(Self::SingleFolder(clean)),
            Self::SingleFolder(existing) => {
                if crate::store::key(existing) == new_key {
                    return Ok(self.clone());
                }
                Ok(Self::MultiRoot {
                    file: None,
                    name: None,
                    folders: vec![
                        WorkspaceFolderSpec::new(existing),
                        WorkspaceFolderSpec::new(&clean),
                    ],
                })
            }
            Self::MultiRoot {
                file,
                name,
                folders,
            } => {
                if folders
                    .iter()
                    .any(|f| crate::store::key(&f.path) == new_key)
                {
                    return Ok(self.clone());
                }
                if folders.len() >= MAX_WORKSPACE_ROOTS {
                    bail!("a workspace may contain at most {MAX_WORKSPACE_ROOTS} folders");
                }
                let mut next = folders.clone();
                next.push(WorkspaceFolderSpec::new(&clean));
                Ok(Self::MultiRoot {
                    file: file.clone(),
                    name: name.clone(),
                    folders: next,
                })
            }
        }
    }

    /// Removes `folder` from this workspace.
    #[must_use]
    pub fn with_removed_folder(&self, folder: &Path) -> Self {
        let target_key = crate::store::key(folder);
        match self {
            Self::NoWorkspace => Self::NoWorkspace,
            Self::SingleFolder(existing) => {
                if crate::store::key(existing) == target_key {
                    Self::NoWorkspace
                } else {
                    self.clone()
                }
            }
            Self::MultiRoot {
                file,
                name,
                folders,
            } => {
                let remaining: Vec<WorkspaceFolderSpec> = folders
                    .iter()
                    .filter(|f| crate::store::key(&f.path) != target_key)
                    .cloned()
                    .collect();
                match (file, remaining.as_slice()) {
                    (None, []) => Self::NoWorkspace,
                    (None, [only]) => Self::SingleFolder(only.path.clone()),
                    _ => Self::MultiRoot {
                        file: file.clone(),
                        name: name.clone(),
                        folders: remaining,
                    },
                }
            }
        }
    }

    /// Reorders root folder `from_idx` to `to_idx` inside a `MultiRoot` workspace.
    #[must_use]
    pub fn with_reordered_folder(&self, from_idx: usize, to_idx: usize) -> Self {
        match self {
            Self::MultiRoot {
                file,
                name,
                folders,
            } if from_idx < folders.len() && to_idx < folders.len() && from_idx != to_idx => {
                let mut next = folders.clone();
                let item = next.remove(from_idx);
                next.insert(to_idx, item);
                Self::MultiRoot {
                    file: file.clone(),
                    name: name.clone(),
                    folders: next,
                }
            }
            _ => self.clone(),
        }
    }
}

fn folder_leaf_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn tilde_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_path = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home_path) {
            if rest.as_os_str().is_empty() {
                return "~".to_owned();
            }
            return format!("~/{}", rest.to_string_lossy());
        }
    }
    path.to_string_lossy().into_owned()
}
