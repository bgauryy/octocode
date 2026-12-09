//! Preview only the destination, models and credential source for a Pi import.
use std::path::{Path, PathBuf};

use egui::{TextEdit, Ui};
use tiny_core::config::{ApiWire, AuthKind, PiImportPlan, PiImportReport, PiModelsSource};

use super::{layout, operations::Change};
use tiny_ui::design;

pub(super) enum Outcome {
    Picked(PathBuf),
    Preview(PiImportPlan),
    Imported(PiImportReport),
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
                self.path = path.to_string_lossy().into_owned();
                self.outcome = None;
            }
            other => self.outcome = Some(other),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        saved: &PiModelsSource,
        trusted_root: Option<&Path>,
    ) -> Option<Change> {
        if let Some(root) = &self.workspace {
            if trusted_root != Some(root.as_path()) {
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
                    return Some(Change::ImportWorkspace(root.clone(), plan.review_id()));
                }
            } else if let Some(Outcome::Imported(report)) = &self.outcome {
                render_report(ui, report);
            }
            return design::button(ui, "Refresh review")
                .clicked()
                .then(|| Change::PreviewWorkspace(root.clone()));
        }
        ui.checkbox(&mut self.enabled, "Load models from Pi");
        layout::caption(ui, "Pi models.json file");
        let default_path = PiModelsSource::default().resolved_path();
        let hint = default_path
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if ui
            .add(TextEdit::singleline(&mut self.path).hint_text(hint))
            .changed()
        {
            self.outcome = None;
        }
        let source = PiModelsSource {
            enabled: self.enabled,
            path: (!self.path.trim().is_empty()).then(|| PathBuf::from(self.path.trim())),
        };
        let path = PiModelsSource {
            enabled: true,
            ..source.clone()
        }
        .resolved_path();
        let mut browse = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            browse = design::button(ui, "Browse…").clicked();
            save = ui
                .add_enabled(&source != saved, egui::Button::new("Save model source"))
                .clicked();
        });
        if browse {
            return Some(Change::PickPi(path.clone().unwrap_or_default()));
        }
        if save {
            return Some(Change::PiSource(source));
        }
        layout::note(
            ui,
            "Linked models follow this file. Import makes separate editable profiles.",
        );
        let mut preview = false;
        let mut import = false;
        ui.horizontal_wrapped(|ui| {
            preview = ui
                .add_enabled(path.is_some(), egui::Button::new("Preview Pi models"))
                .clicked();
            if matches!(&self.outcome, Some(Outcome::Preview(plan)) if !plan.report().profiles.is_empty()) {
                import = design::button(ui, "Import profiles").clicked();
            }
        });
        if preview && let Some(path) = path {
            self.outcome = None;
            return Some(Change::PreviewPi(path));
        }
        if import && let Some(Outcome::Preview(plan)) = self.outcome.take() {
            return Some(Change::ImportPi(plan));
        }
        match &self.outcome {
            Some(Outcome::Preview(plan)) => render_report(ui, plan.report()),
            Some(Outcome::Imported(report)) => render_report(ui, report),
            None | Some(Outcome::Picked(_)) => {}
        }
        None
    }
}

fn render_report(ui: &mut Ui, report: &PiImportReport) {
    if report.profiles.is_empty() {
        layout::note(ui, "No compatible profiles to import.");
    }
    for profile in &report.profiles {
        layout::caption(ui, &profile.id);
        let wire = match profile.wire {
            ApiWire::OpenAiChat => "OpenAI Chat Completions",
            ApiWire::AnthropicMessages => "Anthropic Messages",
            ApiWire::GeminiGenerateContent => "Gemini GenerateContent",
        };
        layout::note(ui, &format!("{} · {wire}", profile.endpoint));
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
