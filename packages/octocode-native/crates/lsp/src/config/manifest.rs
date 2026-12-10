//! Project manifests: the file names that mark a language's project, each
//! with the source extensions of the server that loads that project. They
//! are the built-in project markers ([`super::workspace_root`]) and the
//! `rootMarkers` of the consulted `lsp-servers.json` entries, so a manifest
//! of any server, built-in or the user's, names it.
use super::types::LspDiscoveryOptions;
use std::path::Path;

/// One manifest name and the source extensions (without the dot) of the
/// server whose project it marks.
#[derive(Clone, Debug)]
struct Marker {
    /// A file or directory name relative to the project directory, or for
    /// `*.ext` any file with that suffix.
    name: String,
    sources: Vec<String>,
}

impl Marker {
    fn marks(&self, path: &Path) -> bool {
        match self.name.strip_prefix('*') {
            Some(suffix) => path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(suffix)),
            None => path.ends_with(&self.name),
        }
    }
}

/// The project manifests one lookup knows.
#[derive(Clone, Debug, Default)]
pub struct ProjectManifests {
    markers: Vec<Marker>,
}

impl ProjectManifests {
    /// The built-in markers, then the `rootMarkers` of the entries of every
    /// `lsp-servers.json` a lookup in `project_root` consults.
    #[must_use]
    pub fn load(project_root: &str, options: &LspDiscoveryOptions) -> Self {
        let built_in = super::workspace_root::marker_sources().map(|(name, sources)| Marker {
            name: name.to_owned(),
            sources: sources.iter().map(|source| (*source).to_owned()).collect(),
        });
        let user = super::user_config::user_root_marker_sources(project_root, options)
            .into_iter()
            .map(|(name, sources)| Marker { name, sources });
        Self {
            markers: built_in.chain(user).collect(),
        }
    }

    /// The source extensions (without the dot) of the servers whose project
    /// `path` marks, each once, in marker order; empty when it is no
    /// manifest.
    #[must_use]
    pub fn sources_of(&self, path: &Path) -> Vec<&str> {
        let mut sources = Vec::new();
        for marker in self.markers.iter().filter(|marker| marker.marks(path)) {
            for source in &marker.sources {
                if !sources.contains(&source.as_str()) {
                    sources.push(source.as_str());
                }
            }
        }
        sources
    }
}
