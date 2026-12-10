//! Debugger gutter state supplied by the workspace owner, shared by both editor layouts.
use eframe::egui::{self, Rect, Ui};
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct DebugMarks {
    pub requested: BTreeSet<u32>,
    pub paused: Option<u32>,
    unverified: BTreeSet<u32>,
    pub toggle: Option<u32>,
}
impl DebugMarks {
    pub fn sync(
        &mut self,
        debug: &tiny_core::lsp::dap::controller::Debugger,
        path: &std::path::Path,
    ) {
        self.requested = debug.breakpoints.get(path).cloned().unwrap_or_default();
        self.unverified = self
            .requested
            .iter()
            .enumerate()
            .filter_map(|(index, line)| {
                let verified = debug
                    .verified
                    .get(path)
                    .and_then(|points| points.get(index));
                (!verified.is_some_and(|point| point["verified"] == true)).then_some(*line)
            })
            .collect();
        self.paused = debug
            .frames
            .first()
            .filter(|f| {
                f["source"]["path"]
                    .as_str()
                    .is_some_and(|p| std::path::Path::new(p) == path)
            })
            .and_then(|f| f["line"].as_u64())
            .and_then(|n| u32::try_from(n).ok());
    }

    pub fn row(&mut self, ui: &Ui, rect: Rect, line: u32) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let hit = ui.interact(
            rect,
            ui.scope_id().with(("debug-breakpoint", line)),
            egui::Sense::click(),
        );
        if hit.clicked() {
            self.toggle = Some(line);
        }
        let present = self.requested.contains(&line);
        tiny_ui::design::glyphs::breakpoint(
            ui.painter(),
            rect,
            ui.visuals().error_fg_color,
            present || hit.hovered(),
            !self.unverified.contains(&line),
            self.paused == Some(line),
        );
        hit.on_hover_text(if present {
            "Remove breakpoint (F9)"
        } else {
            "Add breakpoint (F9)"
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_breakpoints_stay_hollow_until_verified() {
        let path = std::path::PathBuf::from("main.ts");
        let mut debug = tiny_core::lsp::dap::controller::Debugger::default();
        debug.breakpoints.insert(path.clone(), [2, 4].into());
        let mut marks = DebugMarks::default();
        marks.sync(&debug, &path);
        assert_eq!(marks.unverified, marks.requested);
        debug
            .verified
            .insert(path.clone(), vec![serde_json::json!({"verified":true})]);
        marks.sync(&debug, &path);
        assert_eq!(marks.unverified, [4].into());
        debug.verified.insert(
            path.clone(),
            vec![
                serde_json::json!({"verified":false}),
                serde_json::json!({"verified":true}),
            ],
        );
        marks.sync(&debug, &path);
        assert_eq!(marks.unverified, [2].into());
    }
    #[test]
    fn margin_click_toggles_the_displayed_source_line_only() {
        let ctx = tiny_ui::typeface::test_context();
        let rect = Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(24.0, 20.0));
        let mut marks = DebugMarks::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| marks.row(ui, rect, 42));
        output.textures_delta.clear();
        assert_eq!(marks.toggle, None);
        for pressed in [true, false] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(rect.center()),
                        egui::Event::PointerButton {
                            pos: rect.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| marks.row(ui, rect, 42),
            );
            output.textures_delta.clear();
        }
        assert_eq!(marks.toggle, Some(42));
    }
}
