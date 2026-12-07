//! Scratch folders for tests: under the repository's `.octocode/tmp/te-lsp/` when this
//! workspace sits inside it (the repository's rule for temporary data), else the system's
//! temporary folder. Each is removed when dropped.

use std::path::{Path, PathBuf};

pub(crate) struct TestDir {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl TestDir {
    pub(crate) fn new(label: &str) -> Self {
        let repo_tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode");
        let base = if repo_tmp.is_dir() {
            let base = repo_tmp.join("tmp/te-lsp");
            std::fs::create_dir_all(&base).unwrap();
            base
        } else {
            std::env::temp_dir()
        };
        let dir = tempfile::Builder::new()
            .prefix(&format!("{label}-"))
            .tempdir_in(base)
            .unwrap();
        let path = dir.path().canonicalize().unwrap();
        Self { _dir: dir, path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}
