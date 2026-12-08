//! Watch the personal editor config and its linked model catalog.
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

pub struct ConfigFile {
    path: PathBuf,
    source: PiModelsSource,
    seen: Option<(Option<Stamp>, Option<Stamp>)>,
}

impl ConfigFile {
    pub fn new(home: &Path) -> Self {
        Self {
            path: home.join("config.toml"),
            source: PiModelsSource::default(),
            seen: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn poll(&mut self) -> Option<Result<(Config, Vec<String>)>> {
        let config_stamp = stamp(&self.path);
        let source_stamp = self.source.resolved_path().as_deref().and_then(stamp);
        if self
            .seen
            .as_ref()
            .is_some_and(|(c, s)| c == &config_stamp && s == &source_stamp)
        {
            return None;
        }
        self.seen = Some((config_stamp, source_stamp));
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
            self.seen.as_mut().expect("poll recorded the revision").1 =
                self.source.resolved_path().as_deref().and_then(stamp);
        }
        Projection::apply(&mut config, None);
        Ok((config, unknown))
    }
}
