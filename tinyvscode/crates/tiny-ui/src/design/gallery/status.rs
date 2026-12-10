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
    actions(ui, theme);
    ui.add_space(design::UNIT);
    design::banner(
        ui,
        (icons::ERROR, theme.removed),
        "Connection Error",
        "The agent's process ended.",
        None,
    );
    super::section(ui, "Disclosure and choices");
    choices(ui);
    design::meta_line(
        ui,
        &[
            ("1,240", "tokens"),
            ("412", "in"),
            ("828", "out"),
            ("1/42", "cache"),
        ],
    );
    ui.horizontal(|ui| {
        let tones = (theme.weak_text, theme.modified, theme.removed);
        for (share, label) in [
            (Some(0.09), "18k / 200k"),
            (Some(0.8), "160k / 200k"),
            (Some(0.95), "190k / 200k"),
            (None, "48.2k used"),
        ] {
            design::context_meter(ui, share, label, f32::INFINITY, tones, "Context");
        }
    });
    super::state(ui, "status-tabs", 0_usize, |ui, selected| {
        ui.horizontal_wrapped(|ui| {
            for (index, (label, count)) in
                [("Activity", 4), ("Problems", 0)].into_iter().enumerate()
            {
                if design::counted_tab(ui, label, count, index == *selected, label).clicked() {
                    *selected = index;
                }
            }
        });
    });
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

fn actions(ui: &mut Ui, theme: &Theme) {
    super::state(ui, "status-apply", false, |ui, applied| {
        ui.horizontal_wrapped(|ui| {
            let tones = (theme.accent, theme.added);
            if design::morph_pill(
                ui,
                ui.make_persistent_id("apply"),
                *applied,
                ("Apply Diff", "Applied"),
                tones,
            )
            .clicked()
                || (*applied && design::button(ui, "Reset diff").clicked())
            {
                *applied = !*applied;
            }
        });
    });
    super::state(ui, "status-retry", false, |ui, resolved| {
        if *resolved {
            design::status_pill(ui, icons::CHECK, "Request completed", theme.added);
        } else if design::banner(
            ui,
            (icons::WARNING, theme.modified),
            "Request interrupted",
            "The agent stopped before it said how the last call ended.",
            Some("Retry Action"),
        )
        .is_some_and(|response| response.clicked())
        {
            *resolved = true;
        }
    });
}

fn choices(ui: &mut Ui) {
    super::state(ui, "status-disclosure", [true, false], |ui, open| {
        for (index, (glyph, title, detail, body)) in [
            (
                icons::SEARCH,
                "LSP/AST lookup",
                "3 results",
                "src/status.rs · src/main.rs · README.md",
            ),
            (
                icons::MORE,
                "bash hook check",
                "",
                "The workspace hook checked the command.",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if design::disclosure_row(ui, glyph, (title, detail), open[index]).clicked() {
                open[index] = !open[index];
            }
            if open[index] {
                design::panel::empty(ui, body);
            }
        }
    });
    super::state(ui, "status-segment", 0_usize, |ui, selected| {
        ui.horizontal_wrapped(|ui| {
            if let Some(choice) = design::segmented(ui, &["Chat", "Activity"], *selected) {
                *selected = choice;
            }
            ui.add_enabled_ui(false, |ui| design::segmented(ui, &["Unified", "Split"], 1));
        });
    });
}
