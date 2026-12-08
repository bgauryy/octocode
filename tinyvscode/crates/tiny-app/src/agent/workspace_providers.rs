//! Convert reviewed workspace suggestions into personal profiles through the settings writer.
use anyhow::{Result, ensure};
use std::path::Path;
use tiny_config::{PersonalSettings, PiImportPlan, PiImportReport};

pub(crate) fn preview(settings: &PersonalSettings, root: &Path) -> Result<PiImportPlan> {
    let definitions = tiny_agent::workspace_mcp::provider_definitions(root)?;
    settings.preview_workspace_providers(&definitions)
}

pub(crate) fn import(
    settings: &mut PersonalSettings,
    root: &Path,
    reviewed: &str,
) -> Result<PiImportReport> {
    let plan = preview(settings, root)?;
    ensure!(
        plan.review_id() == reviewed,
        "The provider definitions changed. Review the current settings before importing."
    );
    settings.apply_pi_import(plan)
}
