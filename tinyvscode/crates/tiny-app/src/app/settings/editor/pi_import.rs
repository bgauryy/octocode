//! The Pi model source (which models.json, what it linked) and a preview of an import that
//! shows only the destination, models and credential source.
use std::path::{Path, PathBuf};

use egui::{TextEdit, Ui};
use tiny_core::config::{AuthKind, PersonalSettings, PiImportPlan, PiImportReport, PiModelsSource};

use super::{layout, operations::Change};
use tiny_ui::design;

pub(super) enum Outcome {
    Picked(PathBuf),
    Preview(PiImportPlan),
    Imported(PiImportReport),
}

/// What the view asks of the settings editor.
pub(super) enum Next {
    Work(Box<Change>),
    /// Leave the view for a new API provider form.
    AddProvider,
}

pub(super) struct ImportView {
    path: String,
    enabled: bool,
    workspace: Option<PathBuf>,
    outcome: Option<Outcome>,
}

impl ImportView {
    pub(super) fn new(source: &PiModelsSource) -> Self {
        Self {
            path: source
                .path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            enabled: source.enabled,
            workspace: None,
            outcome: None,
        }
    }

    pub(super) fn workspace(root: &Path) -> Self {
        Self {
            workspace: Some(root.to_owned()),
            ..Self::new(&PiModelsSource::default())
        }
    }

    pub(super) fn apply(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Picked(path) => {
                // A chosen file is saved as an enabled source.
                self.path = path.to_string_lossy().into_owned();
                self.enabled = true;
                self.outcome = None;
            }
            other => self.outcome = Some(other),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        settings: &PersonalSettings,
        trusted_root: Option<&Path>,
    ) -> Option<Next> {
        if let Some(root) = self.workspace.clone() {
            return self
                .workspace_review(ui, &root, trusted_root)
                .map(|change| Next::Work(Box::new(change)));
        }
        self.pi_source(ui, settings)
    }

    fn workspace_review(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        trusted_root: Option<&Path>,
    ) -> Option<Change> {
        if trusted_root != Some(root) {
            layout::note(
                ui,
                "Open the same trusted workspace to review its providers.",
            );
            return None;
        }
        layout::caption(ui, "Workspace providers");
        layout::note(
            ui,
            "Review the host and model IDs. Import saves personal profiles in Tinyeditor.",
        );
        if let Some(Outcome::Preview(plan)) = &self.outcome {
            render_report(ui, plan.report());
            if !plan.report().profiles.is_empty()
                && design::button(ui, "Import reviewed providers").clicked()
            {
                return Some(Change::ImportWorkspace(root.to_owned(), plan.review_id()));
            }
        } else if let Some(Outcome::Imported(report)) = &self.outcome {
            render_report(ui, report);
        }
        design::button(ui, "Refresh review")
            .clicked()
            .then(|| Change::PreviewWorkspace(root.to_owned()))
    }

    fn draft(&self) -> PiModelsSource {
        let path = self.path.trim();
        PiModelsSource {
            enabled: self.enabled,
            path: (!path.is_empty()).then(|| PathBuf::from(path)),
        }
    }

    fn pi_source(&mut self, ui: &mut Ui, settings: &PersonalSettings) -> Option<Next> {
        ui.checkbox(&mut self.enabled, "Load models from Pi");
        source_status(ui, settings);
        layout::caption(ui, "Pi models.json file");
        let hint = PiModelsSource::default()
            .resolved_path()
            .map(|path| home_relative(&path))
            .unwrap_or_default();
        if ui
            .add(TextEdit::singleline(&mut self.path).hint_text(hint))
            .changed()
        {
            self.outcome = None;
        }
        let source = self.draft();
        let path = PiModelsSource {
            enabled: true,
            ..source.clone()
        }
        .resolved_path();
        if path.is_none() {
            design::panel::error(ui, "Use an absolute path, or one that starts with ~/");
        }
        let save = source != settings.config.agent.pi_models && path.is_some();
        if let Some(change) = self.file_actions(ui, path.as_deref(), save.then_some(&source)) {
            return Some(Next::Work(Box::new(change)));
        }
        layout::note(
            ui,
            "Linked models follow this file. Import makes separate editable profiles.",
        );
        match &self.outcome {
            Some(Outcome::Preview(plan)) => render_report(ui, plan.report()),
            Some(Outcome::Imported(report)) => render_report(ui, report),
            None | Some(Outcome::Picked(_)) => {}
        }
        ui.add_space(2.0 * design::UNIT);
        layout::caption(ui, "Without Pi");
        layout::note(
            ui,
            "Add a provider by hand: its endpoint, API dialect, models and key.",
        );
        design::button(ui, "Add API Provider")
            .clicked()
            .then_some(Next::AddProvider)
    }

    /// One row for the file: Browse…, Preview, Import once a preview has profiles, and Save
    /// (the primary action) while the draft differs from the saved source.
    fn file_actions(
        &mut self,
        ui: &mut Ui,
        path: Option<&Path>,
        save: Option<&PiModelsSource>,
    ) -> Option<Change> {
        let importable = matches!(&self.outcome,
            Some(Outcome::Preview(plan)) if !plan.report().profiles.is_empty());
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            if design::button(ui, "Browse…").clicked() {
                next = Some(Change::PickPi(path.map(Path::to_owned).unwrap_or_default()));
            }
            if layout::button_if(ui, path.is_some(), "Preview Pi models").clicked()
                && let Some(path) = path
            {
                next = Some(Change::PreviewPi(path.to_owned()));
            }
            if importable && design::button(ui, "Import profiles").clicked() {
                next = self.outcome.take().and_then(|outcome| match outcome {
                    Outcome::Preview(plan) => Some(Change::ImportPi(plan)),
                    _ => None,
                });
            }
            let on_accent = tiny_ui::theme::readable_on(ui.visuals().hyperlink_color);
            let saved = ui.add_enabled(save.is_some(), |ui: &mut Ui| {
                design::primary_button(ui, "Save model source", on_accent, 0.0)
            });
            if saved.clicked() {
                next = save.cloned().map(Change::PiSource);
            }
        });
        if matches!(next, Some(Change::PreviewPi(_))) {
            self.outcome = None;
        }
        next
    }
}

/// One line on what the saved Pi source linked, in the error ink when its file failed.
pub(super) fn source_status(ui: &mut Ui, settings: &PersonalSettings) {
    let status = &settings.pi_source;
    let shown = status.path.as_deref().map(home_relative);
    let text = match (&settings.pi_source_error, &shown) {
        (Some(error), Some(path)) => {
            design::panel::error(ui, &format!("{error} · {path}"));
            return;
        }
        (Some(error), None) => {
            design::panel::error(ui, error);
            return;
        }
        _ if !settings.config.agent.pi_models.enabled => "Pi models are off.".to_owned(),
        (None, Some(path)) if status.found => {
            let skipped = if status.skipped > 0 {
                format!(" · {} skipped (Preview shows why)", status.skipped)
            } else {
                String::new()
            };
            let shadowed = if status.shadowed.is_empty() {
                String::new()
            } else {
                format!(" · {} shadowed by models.json", status.shadowed.join(", "))
            };
            format!(
                "Found {path} · {}, {}{skipped}{shadowed}",
                count(status.providers, "provider"),
                count(status.models, "model")
            )
        }
        (None, Some(path)) => {
            format!("No models.json at {path}. Browse… for one, or add a provider manually.")
        }
        (None, None) => "No home folder to look for Pi models in.".to_owned(),
    };
    layout::note(ui, &text);
}

/// `n` with `noun`, plural unless it is one.
pub(super) fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// `path` with the home folder written as `~`.
pub(super) fn home_relative(path: &Path) -> String {
    std::env::home_dir()
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned))
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        )
}

fn render_report(ui: &mut Ui, report: &PiImportReport) {
    if report.profiles.is_empty() {
        layout::note(ui, "No compatible profiles to import.");
    }
    for profile in &report.profiles {
        layout::caption(ui, &profile.id);
        layout::note(
            ui,
            &format!("{} · {}", profile.endpoint, profile.wire.label()),
        );
        let auth = match (profile.auth, &profile.environment_variable) {
            (AuthKind::Env, Some(var)) => format!("Credential from environment variable {var}"),
            (AuthKind::None, _) => "Unauthenticated loopback".to_owned(),
            _ => "Configure a credential in TinyEditor before connecting".to_owned(),
        };
        layout::note(ui, &auth);
        layout::note(ui, &profile.models.join(", "));
    }
    for notice in &report.notices {
        let prefix = if notice.skipped { "Skipped" } else { "Note" };
        layout::note(ui, &format!("{prefix} · {}", notice.description()));
    }
}
