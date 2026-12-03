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
        let dir = tempfile::Builder::new()
            .prefix("octocode-test-")
            .tempdir()
            .expect("temp dir");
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
