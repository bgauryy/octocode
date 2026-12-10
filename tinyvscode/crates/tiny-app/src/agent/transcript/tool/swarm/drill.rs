//! A worker opened: what it was asked (plan, goals, measures, references) and its latest
//! calls, each a compact line with its tool, what it did, how it ended and how long it took.
use egui::{Label, RichText, Ui};
use tiny_core::agent::acp::SwarmWorker;
use tiny_ui::{design, icons};

use super::Tones;

pub(super) fn show(ui: &mut Ui, worker: &SwarmWorker, tones: Tones) {
    ui.spacing_mut().item_spacing.y = design::UNIT / 2.0;
    if let Some(brief) = &worker.brief {
        for (label, text) in [
            ("Plan", brief.plan.as_str()),
            ("Goals", brief.goals.as_str()),
        ] {
            if !text.is_empty() {
                line(ui, label, text, tones.muted);
            }
        }
        for (label, items) in [("Measures", &brief.kpis), ("References", &brief.references)] {
            if !items.is_empty() {
                line(ui, label, &items.join(" · "), tones.muted);
            }
        }
        ui.add_space(design::UNIT);
    }
    if worker.trail.is_empty() {
        ui.label(RichText::new("No calls yet").small().color(tones.muted));
        return;
    }
    for step in &worker.trail {
        ui.horizontal(|ui| {
            let (glyph, tone) = if step.status == "failed" {
                (icons::ERROR, tones.error)
            } else {
                (icons::CHECK, tones.done)
            };
            ui.label(RichText::new(glyph).small().color(tone));
            ui.label(RichText::new(&step.tool).small().monospace());
            #[expect(
                clippy::cast_precision_loss,
                reason = "milliseconds of a call, far below f64's exact range"
            )]
            let secs = step.elapsed_ms as f64 / 1000.0;
            ui.label(
                RichText::new(super::super::super::clock::label(secs))
                    .small()
                    .monospace()
                    .color(tones.muted),
            );
            ui.add(Label::new(RichText::new(&step.summary).small().color(tones.muted)).truncate());
        });
    }
}

/// A labelled line of the brief, wrapped.
fn line(ui: &mut Ui, label: &str, text: &str, muted: egui::Color32) {
    ui.add(
        Label::new(
            RichText::new(format!("{label}: {text}"))
                .small()
                .color(muted),
        )
        .wrap(),
    );
}
