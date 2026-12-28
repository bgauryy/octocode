//! Private temporary directory removed on drop.
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

/// Attempts to pick an unused random directory name before giving up.
const MAX_ATTEMPTS: usize = 64;

/// A private (`0o700` on Unix) temporary directory removed on [`Drop`].
pub(crate) struct ScratchDir {
    path: PathBuf,
    keep: bool,
}

impl ScratchDir {
    /// Create a new private directory under [`std::env::temp_dir`].
    pub(crate) fn in_temp(prefix: &str) -> io::Result<Self> {
        Self::in_dir(&std::env::temp_dir(), prefix)
    }

    /// Create a new private directory directly inside `parent`.
    pub(crate) fn in_dir(parent: &Path, prefix: &str) -> io::Result<Self> {
        std::fs::create_dir_all(parent)?;
        for _ in 0..MAX_ATTEMPTS {
            let mut random = [0_u8; 8];
            getrandom::fill(&mut random)
                .map_err(|error| io::Error::other(format!("random bytes: {error}")))?;
            let mut name = String::with_capacity(prefix.len() + random.len() * 2);
            name.push_str(prefix);
            for byte in random {
                let _ = write!(name, "{byte:02x}");
            }
            let candidate = parent.join(name);
            #[cfg(unix)]
            let created = {
                use std::os::unix::fs::DirBuilderExt as _;
                std::fs::DirBuilder::new().mode(0o700).create(&candidate)
            };
            #[cfg(not(unix))]
            let created = std::fs::create_dir(&candidate);
            match created {
                Ok(()) => {
                    return Ok(Self {
                        path: candidate,
                        keep: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create unique temporary directory",
        ))
    }

    /// Path to the temporary directory.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Disarm removal on drop and return the directory path.
    pub(crate) fn keep(mut self) -> PathBuf {
        self.keep = true;
        std::mem::take(&mut self.path)
    }

    /// Remove the directory now and return any I/O error instead of ignoring it in [`Drop`].
    pub(crate) fn close(mut self) -> io::Result<()> {
        self.keep = true;
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        std::fs::remove_dir_all(&self.path)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if !self.keep && !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}
