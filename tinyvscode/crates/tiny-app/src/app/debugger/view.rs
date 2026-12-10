//! Debug controls, stack and variables; all process I/O stays in tiny-lsp's DAP worker.
use super::Debugger;
use crate::app::{Action, App, tabs::Tab};
use eframe::egui::{self, Context};
use std::sync::Arc;
use tiny_ui::{design, icons};

impl App {
    pub(crate) fn show_debugger(&mut self, ctx: &Context) {
        let mut debug = std::mem::take(&mut self.ui_state.debugger);
        if debug.root != self.root || self.restricted {
            debug.reset(self.root.clone());
        }
        let was_paused = debug.status == "Paused";
        debug.poll();
        if !was_paused && debug.status == "Paused" {
            debug.pane = 1;
        }
        let mut open = debug.open;
        if open {
            let width = design::OVERLAY_WIDTH.min(ctx.content_rect().width() - 4.0 * design::UNIT);
            egui::Window::new("Run and Debug")
                .id(egui::Id::unique("workspace-debugger"))
                .title_bar(false)
                .frame(design::overlay_frame(&ctx.global_style()))
                .default_pos(egui::pos2(
                    (ctx.content_rect().width() - width) / 2.0,
                    design::OVERLAY_TOP,
                ))
                .default_width(width)
                .default_height(design::OVERLAY_WIDTH)
                .show(ctx, |ui| {
                    design::title_bar(ui, "Run and Debug", |ui| {
                        if ui
                            .add(design::IconButton::new(
                                icons::CLOSE,
                                "Close debugger panel",
                            ))
                            .clicked()
                        {
                            open = false;
                        }
                    });
                    ui.horizontal(|ui| {
                        design::status_pill(
                            ui,
                            icons::ACTIVE_DOT,
                            &debug.status,
                            ui.visuals().hyperlink_color,
                        );
                        ui.weak("Workspace debugger");
                    });
                    ui.add_space(2.0 * design::UNIT);
                    if let Some(pane) =
                        design::segmented(ui, &["Launch", "Inspect", "Output", "Help"], debug.pane)
                    {
                        debug.pane = pane;
                    }
                    if debug.pane == 0 && !debug.is_active() {
                        self.debug_start_button(ui, &mut debug);
                    }
                    Self::debug_transport_controls(ui, &mut debug);
                    ui.add_space(2.0 * design::UNIT);
                    tiny_ui::scroll::vertical()
                        .id_salt("debug-body")
                        .max_height(ctx.content_rect().height() * 0.65)
                        .auto_shrink([false, true])
                        .show(ui, |ui| match debug.pane {
                            1 => {
                                self.debug_breakpoints(ui, &mut debug);
                                debug.inspect_ui(ui, &mut self.actions);
                            }
                            2 => debug.output_ui(ui),
                            3 => self.debug_help(ui),
                            _ => {
                                self.debug_setup(ui, &mut debug);
                                self.debug_breakpoint_button(ui, &mut debug);
                            }
                        });
                });
        }
        debug.open = open;
        self.ui_state.debugger = debug;
    }

    fn debug_transport_controls(ui: &mut egui::Ui, debug: &mut Debugger) {
        if let Some(targets) = debug.target_summaries().as_array().filter(|t| t.len() > 1) {
            ui.horizontal_wrapped(|ui| {
                for target in targets {
                    let id = target["sessionId"].as_u64().unwrap_or(0);
                    if ui
                        .selectable_label(
                            debug.session_id == id,
                            format!(
                                "{} · {}",
                                target["name"].as_str().unwrap_or("Target"),
                                target["status"].as_str().unwrap_or("")
                            ),
                        )
                        .clicked()
                    {
                        debug.select(id);
                    }
                }
            });
        }
        if !debug.is_active() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (label, command) in [
                ("Continue", "continue"),
                ("Step over", "next"),
                ("Step into", "stepIn"),
                ("Step out", "stepOut"),
            ] {
                if ui
                    .add_enabled(debug.can_resume(), egui::Button::new(label))
                    .clicked()
                {
                    debug.resume(command);
                }
            }
            if ui
                .add_enabled(debug.is_active(), egui::Button::new("Stop"))
                .clicked()
            {
                debug.stop();
            }
        });
    }
    fn debug_breakpoint_button(&mut self, ui: &mut egui::Ui, debug: &mut Debugger) {
        if ui.button("Toggle breakpoint at editor cursor").clicked()
            && let Some(Tab::Editor(editor)) = self.tabs.get(self.focused_tab_index())
        {
            let path = editor.path.clone();
            let line = editor.buf.char_to_line(editor.cursor.unwrap_or(0));
            let lines = debug.breakpoints.entry(path.clone()).or_default();
            if !lines.insert(line) {
                lines.remove(&line);
            }
            debug.send_breakpoints(&path);
        }
    }
    fn debug_breakpoints(&mut self, ui: &mut egui::Ui, debug: &mut Debugger) {
        ui.label(egui::RichText::new("BREAKPOINTS").size(design::SMALL));
        self.debug_breakpoint_button(ui, debug);
        for (path, lines) in &debug.breakpoints {
            if !lines.is_empty() {
                ui.label(format!("{}: requested {lines:?}", path.display()));
                if let Some(points) = debug.verified.get(path) {
                    for point in points {
                        ui.label(format!(
                            "  {} line {} {}",
                            if point["verified"] == true {
                                "Verified"
                            } else {
                                "Unverified"
                            },
                            point["line"],
                            point["message"].as_str().unwrap_or("")
                        ));
                    }
                } else {
                    ui.label("  Pending adapter verification");
                }
            }
        }
    }
}
impl Debugger {
    pub(super) fn start(&mut self, ctx: &Context, root: std::path::PathBuf, trusted: bool) {
        let ctx = ctx.clone();
        self.state
            .start(root, trusted, Arc::new(move || ctx.request_repaint()));
    }
    fn inspect_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(2.0 * design::UNIT);
        ui.label(egui::RichText::new("CALL STACK").size(design::SMALL));
        if self.frames.is_empty() {
            ui.weak("Pause at a breakpoint to inspect stack frames and variables.");
        }

        let mut selected = None;
        for frame in &self.frames {
            if ui
                .button(frame["name"].as_str().unwrap_or("Frame"))
                .clicked()
            {
                selected = frame["id"].as_i64();
                if let (Some(path), Some(line)) =
                    (frame["source"]["path"].as_str(), frame["line"].as_u64())
                    && let Ok(line) = u32::try_from(line)
                {
                    actions.push(Action::OpenFileAt(path.into(), line));
                }
            }
        }
        if let Some(id) = selected {
            self.inspect_frame(id);
        }
        ui.add_space(2.0 * design::UNIT);
        ui.label(egui::RichText::new("VARIABLES").size(design::SMALL));
        let mut requests = Vec::new();
        for scope in &self.scopes {
            let reference = scope["variablesReference"].as_i64().unwrap_or(0);
            egui::CollapsingHeader::new(scope["name"].as_str().unwrap_or("Scope"))
                .id_salt(("debug-scope", reference))
                .default_open(true)
                .show(ui, |ui| {
                    variable_children(
                        ui,
                        &self.children,
                        reference,
                        &mut Vec::new(),
                        &mut requests,
                    );
                });
        }
        for reference in requests {
            self.inspect_variables(reference);
        }
    }
    fn output_ui(&self, ui: &mut egui::Ui) {
        if self.output.is_empty() {
            ui.weak("Debuggee output appears here when the program runs.");
        }
        ui.label(format!(
            "Output ({} older entries discarded)",
            self.output_dropped
        ));
        tiny_ui::scroll::vertical()
            .id_salt("debug-output")
            .max_height(160.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for output in &self.output {
                    ui.monospace(format!(
                        "[{}] {}",
                        output["category"].as_str().unwrap_or("console"),
                        output["output"].as_str().unwrap_or("")
                    ));
                }
            });
    }
}

fn variable_children(
    ui: &mut egui::Ui,
    children: &std::collections::BTreeMap<i64, Vec<serde_json::Value>>,
    reference: i64,
    ancestors: &mut Vec<i64>,
    requests: &mut Vec<i64>,
) {
    if reference <= 0 {
        return;
    }
    if ancestors.contains(&reference) {
        ui.label("Recursive reference");
        return;
    }
    let Some(values) = children.get(&reference) else {
        ui.label("Loading…");
        if !requests.contains(&reference) {
            requests.push(reference);
        }
        return;
    };
    ancestors.push(reference);
    for (index, value) in values.iter().enumerate() {
        let label = format!(
            "{}: {} = {}",
            value["name"].as_str().unwrap_or(""),
            value["type"].as_str().unwrap_or(""),
            value["value"].as_str().unwrap_or("")
        );
        let child = value["variablesReference"].as_i64().unwrap_or(0);
        if child > 0 {
            egui::CollapsingHeader::new(label)
                .id_salt((ancestors.clone(), index))
                .show(ui, |ui| {
                    variable_children(ui, children, child, ancestors, requests);
                });
        } else {
            ui.label(label);
        }
    }
    ancestors.pop();
}
