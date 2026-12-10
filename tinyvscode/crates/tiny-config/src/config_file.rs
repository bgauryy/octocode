//! Watch the personal editor config and its linked model catalog.
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};

use crate::agents::pi_source::Projection;
use crate::{Config, PiModelsSource};

#[derive(PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
    })
}

/// Where Pi's default `models.json` is looked up: Pi's `PI_CODING_AGENT_DIR` and the
/// person's home folder. [`Self::none`] stands for a machine without Pi.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PiFolders {
    pub pi_dir: Option<OsString>,
    pub home: Option<PathBuf>,
}

impl PiFolders {
    /// This process's: its environment and its user's home.
    pub fn of_this_machine() -> Self {
        let (pi_dir, home) = crate::agents::pi_source::personal_folders();
        Self { pi_dir, home }
    }

    /// No Pi folder and no home: only an absolute path in the config reaches a Pi file.
    pub fn none() -> Self {
        Self::default()
    }
}

pub struct ConfigFile {
    path: PathBuf,
    source: PiModelsSource,
    folders: PiFolders,
    /// The stamps of `config.toml`, the Pi source and tinyeditor's own `models.json`.
    seen: Option<(Option<Stamp>, Option<Stamp>, Option<Stamp>)>,
}

impl ConfigFile {
    pub fn new(home: &Path) -> Self {
        Self::with_pi_folders(home, PiFolders::of_this_machine())
    }

    /// The config in `home`, its Pi source looked up in `folders` rather than this machine's.
    pub fn with_pi_folders(home: &Path, folders: PiFolders) -> Self {
        Self {
            path: home.join("config.toml"),
            source: PiModelsSource::default(),
            folders,
            seen: None,
        }
    }

    fn source_path(&self) -> Option<PathBuf> {
        self.source
            .resolve(self.folders.pi_dir.clone(), self.folders.home.clone())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn home(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    fn own_path(&self) -> PathBuf {
        self.home().join(crate::agents::catalog::FILE)
    }

    pub fn poll(&mut self) -> Option<Result<(Config, Vec<String>)>> {
        let config_stamp = stamp(&self.path);
        let source_stamp = self.source_path().as_deref().and_then(stamp);
        let own_stamp = stamp(&self.own_path());
        if self
            .seen
            .as_ref()
            .is_some_and(|(c, s, o)| c == &config_stamp && s == &source_stamp && o == &own_stamp)
        {
            return None;
        }
        self.seen = Some((config_stamp, source_stamp, own_stamp));
        Some(self.load())
    }

    fn load(&mut self) -> Result<(Config, Vec<String>)> {
        let (mut config, unknown) = match fs::read_to_string(&self.path) {
            Ok(text) => Config::parse(&text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok((Config::default(), Vec::new()))
            }
            Err(err) => Err(err.into()),
        }
        .with_context(|| format!("{} was not loaded", self.path.display()))?;
        if self.source != config.agent.pi_models {
            self.source = config.agent.pi_models.clone();
            let source = self.source_path().as_deref().and_then(stamp);
            self.seen.as_mut().expect("poll recorded the revision").1 = source;
        }
        // Canonical, as `PersonalSettings` links it, so both bind one path.
        let home = self
            .home()
            .canonicalize()
            .unwrap_or_else(|_| self.home().to_owned());
        Projection::apply_linked(&mut config, Some(&home), None, self.source_path());
        Ok((config, unknown))
    }
}
