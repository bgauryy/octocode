//! A temporary directory for tests that write files.
#![cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "test fixture helper writes fixture files under temporary test roots"
    )
)]
#![expect(
    clippy::expect_used,
    reason = "a fixture for tests: a directory that cannot be made fails its test at once"
)]
use std::path::{Path, PathBuf};

/// A fresh temporary directory, removed (with everything under it) on drop.
/// `.0` is its path; it also derefs to a [`Path`].
#[derive(Debug)]
pub struct TmpDir(
    pub PathBuf,
    #[expect(dead_code, reason = "held only to remove the directory on drop")] tempfile::TempDir,
);

impl std::ops::Deref for TmpDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TmpDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Default for TmpDir {
    fn default() -> Self {
        Self::new()
    }
}

impl TmpDir {
    pub fn new() -> Self {
        let mut builder = tempfile::Builder::new();
        builder.prefix("octocode-test-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = match user_home_dir().as_deref().and_then(scratch_root_from_home) {
            Some(base) if ensure_private_dir(&base).is_ok() => builder
                .tempdir_in(&base)
                .expect("temp dir under ~/.octocode/tmp/test-support"),
            _ => builder.tempdir().expect("temp dir"),
        };
        Self(dir.path().to_path_buf(), dir)
    }

    /// Write `content` to `relative` under the root, creating its parents.
    pub fn write(&self, relative: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&path, content).expect("write file");
        path
    }

    /// The root as a string, as engine options take paths.
    pub fn path(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    home.filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Resolves `~/.octocode/tmp/test-support` when `home` is an existing absolute
/// directory with no `.git` or `.jj` ancestor; returns `None` otherwise so
/// callers fall back to [`std::env::temp_dir`].
///
/// Keeping scratch roots under `~/.octocode/tmp/` instead of `<repo>/.octocode/tmp/`
/// matches `crates/github/src/budget.rs` (`~/.octocode/tmp/ratelimit/`) and
/// `scripts/test-tmp.mjs`: `IgnoreRules` walks `canonicalize(root).ancestors()`,
/// so any directory physically beneath `<repo>/.git` inherits `in_repository() == true`
/// and `<repo>/.gitignore`, breaking non-repository walk and `RootedPrune` tests.
fn scratch_root_from_home(home: &Path) -> Option<PathBuf> {
    if !home.is_absolute() || !home.is_dir() {
        return None;
    }
    if home
        .ancestors()
        .any(|dir| dir.join(".git").exists() || dir.join(".jj").exists())
    {
        return None;
    }
    Some(home.join(".octocode").join("tmp").join("test-support"))
}

fn ensure_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)
    }
}

#[cfg(test)]
mod tests;
