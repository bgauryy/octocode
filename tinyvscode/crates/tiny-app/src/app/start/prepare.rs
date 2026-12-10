//! Profile, settings and store initialization independent of the native window.

use std::path::PathBuf;
use std::time::Instant;

use tiny_core::config::{Session, Store, WorkspaceSpec};
use tiny_core::git::Repo;

use super::Start;
use crate::app::settings::{open_store, read_config};

impl Start {
    pub(super) fn prepare(
        spec: WorkspaceSpec,
        initial_file: Option<PathBuf>,
        trust: bool,
        started: Instant,
    ) -> Self {
        let mut problems = Vec::new();
        let base_home = tiny_core::config::home();
        if let Err(err) = tiny_core::config::ensure_home(&base_home) {
            problems.push(format!("{err:#}"));
        }
        problems.extend(tiny_core::crash::take_report(&base_home));
        let store = open_store(&base_home, &mut problems);
        let active_profile = crate::cli_profile()
            .map(str::to_owned)
            .or_else(|| {
                tiny_core::app_env("PROFILE")
                    .and_then(|s| s.into_string().ok())
                    .and_then(|raw| tiny_core::config::sanitize_profile_name(&raw).ok())
            })
            .or_else(|| {
                (!spec.is_empty())
                    .then(|| store.as_ref()?.workspace_profile(&spec.storage_key()))
                    .flatten()
            })
            .unwrap_or_else(|| "default".to_owned());
        let home = tiny_core::config::create_profile(&base_home, &active_profile)
            .unwrap_or_else(|_| base_home.clone());
        let (config, config_file) = read_config(&home, &mut problems);
        Self {
            base_home,
            active_profile,
            home,
            workspace: Workspace::load(spec, trust, store.as_deref()),
            initial_file,
            trust,
            started,
            config,
            config_file,
            store,
            problems,
        }
    }
}

/// Trust, repository root and session resolved together before the UI consumes them.
pub(super) struct Workspace {
    pub(super) spec: WorkspaceSpec,
    pub(super) root: PathBuf,
    pub(super) repo: Option<Repo>,
    pub(super) trusted: bool,
    pub(super) session: Option<Session>,
    pub(super) recovery_error: Option<String>,
}

impl Workspace {
    pub(super) fn load(spec: WorkspaceSpec, trust: bool, store: Option<&Store>) -> Self {
        if spec.is_empty() {
            return Self {
                spec: WorkspaceSpec::NoWorkspace,
                root: PathBuf::new(),
                repo: None,
                trusted: false,
                session: None,
                recovery_error: None,
            };
        }
        let first = spec.primary_root().map(PathBuf::from).unwrap_or_default();
        let first = first.canonicalize().unwrap_or(first);
        let trusted = trust || crate::app::workspace::trusted_in(store, &first);
        let repo = Repo::discover_as(&first, !trusted).ok();
        let (spec, root) = if matches!(spec, WorkspaceSpec::SingleFolder(_)) {
            let root = repo.as_ref().map_or(first.as_path(), Repo::root).to_owned();
            (WorkspaceSpec::SingleFolder(root.clone()), root)
        } else {
            (spec, first)
        };
        let (session, recovery_error) = match store
            .map(|store| store.workspace_session(&spec))
            .transpose()
        {
            Ok(session) => (session.flatten(), None),
            Err(error) => (
                None,
                Some(format!(
                    "Workspace recovery failed; saved state was retained: {error:#}"
                )),
            ),
        };
        Self {
            spec,
            root,
            repo,
            trusted,
            session,
            recovery_error,
        }
    }
}
