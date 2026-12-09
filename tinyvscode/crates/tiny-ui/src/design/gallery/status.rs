//! Specimens of the status controls: status pills in every tone, the banners, the morphing
//! action pill at rest and landed, a disclosure row open and shut, the segmented choice in
//! its states, a telemetry line and the agent's live marks.

use egui::Ui;

use super::super::{self as design, loader};
use crate::icons;
use crate::theme::Theme;

pub(super) fn specimens(ui: &mut Ui, theme: &Theme) {
    super::section(ui, "Status");
    ui.horizontal_wrapped(|ui| {
        design::status_pill(ui, icons::CHECK, "Completed", theme.added);
        design::status_pill(ui, icons::MORE, "Running", theme.accent);
        design::status_pill(ui, icons::WARNING, "Interrupted", theme.modified);
        design::status_pill(ui, icons::ERROR, "Failed", theme.removed);
        design::status_pill(ui, "", "Agent", theme.ai);
    });
    ui.horizontal(|ui| {
        let tones = (theme.accent, theme.added);
        design::morph_pill(
            ui,
            ui.make_persistent_id("apply"),
            false,
            ("Apply Diff", "Applied"),
            tones,
        );
        design::morph_pill(
            ui,
            ui.make_persistent_id("applied"),
            true,
            ("Apply Diff", "Applied"),
            tones,
        );
    });
    design::banner(
        ui,
        (icons::WARNING, theme.modified),
        "Request interrupted — outcome unknown",
        "The agent stopped before it said how the last call ended.",
        Some("Retry Action"),
    );
    ui.add_space(design::UNIT);
    design::banner(
        ui,
        (icons::ERROR, theme.removed),
        "Connection Error",
        "The agent's process ended.",
        None,
    );
    super::section(ui, "Disclosure and choices");
    design::disclosure_row(ui, icons::SEARCH, ("LSP/AST lookup", "3 results"), true);
    design::disclosure_row(ui, icons::MORE, ("bash hook check", ""), false);
    ui.horizontal(|ui| {
        design::segmented(ui, &["Chat", "Activity"], 0);
        ui.add_enabled_ui(false, |ui| design::segmented(ui, &["Unified", "Split"], 1));
    });
    design::meta_line(
        ui,
        &[
            ("1,240", "tokens"),
            ("412", "in"),
            ("828", "out"),
            ("1/42", "cache"),
        ],
    );
    super::section(ui, "Rail");
    ui.horizontal(|ui| {
        let inks = (theme.link, theme.text, theme.weak_text);
        for (icon, active) in [
            (icons::FILES, true),
            (icons::SEARCH, false),
            (icons::BRANCH, false),
        ] {
            let side = egui::Vec2::splat(design::RAIL);
            let (rect, response) = ui.allocate_exact_size(side, egui::Sense::hover());
            let ink = design::rail_item(ui, rect, &response, active, inks);
            let galley = design::label_galley(ui, icon, design::RAIL_ICON, ink, f32::INFINITY);
            design::paint_centered(ui, rect.center(), galley, ink);
        }
    });
    super::section(ui, "Agent at work");
    ui.horizontal(|ui| {
        loader::thinking_wave(ui, design::ICON, theme.shimmer(), true);
        ui.label("Streaming / Thinking");
        loader::thinking_wave(ui, design::ICON, theme.shimmer(), false);
    });
    loader::stream_bar(ui, theme.shimmer(), Some(0.62));
    ui.add_space(design::UNIT);
    loader::stream_bar(ui, theme.shimmer(), None);
}
