//! Docked Run and Debug view and bottom Debug Console; DAP state stays UI-free.
use super::Debugger;
use crate::app::{Action, App, BottomView, SideView, tabs::Tab};
use eframe::egui::{self, Context};
use std::sync::Arc;
use tiny_ui::design;

impl App {
    pub(crate) fn open_debug_sidebar(&mut self) {
        self.show_sidebar = true;
        self.active_rail_plugin = None;
        self.side_view = SideView::Debug;
    }
    pub(crate) fn poll_debugger(&mut self) {
        let mut debug = std::mem::take(&mut self.ui_state.debugger);
        if debug.root != self.root || self.restricted {
            debug.reset(self.root.clone());
            debug.initialized = false;
        }
        debug.poll();
        if debug.thread.is_none() {
            debug.followed_frame = None;
        } else if let Some(frame) = debug.frames.first() {
            let key = (
                debug.session_id,
                debug.epoch,
                frame["id"].as_i64().unwrap_or(0),
            );
            if debug.followed_frame != Some(key) {
                if let (Some(path), Some(line)) =
                    (frame["source"]["path"].as_str(), frame["line"].as_u64())
                    && let Ok(line) = u32::try_from(line)
                {
                    self.actions.push(Action::OpenFileAt(path.into(), line));
                }
                debug.followed_frame = Some(key);
                self.open_debug_sidebar();
            }
        }
        self.ui_state.debugger = debug;
    }
    pub(crate) fn debug_sidebar(&mut self, ui: &mut egui::Ui) {
        let mut debug = std::mem::take(&mut self.ui_state.debugger);
        self.prepare_debug_config(&mut debug);
        design::padded(ui, |ui| {
            if debug.is_active() {
                Self::debug_transport_controls(ui, &mut debug);
            } else {
                self.debug_start_button(ui, &mut debug);
            }
            ui.label(egui::RichText::new(&debug.status).small().weak());
            if design::button(ui, "Debug Console").clicked() {
                self.actions.push(Action::ShowDebugConsole);
            }
            tiny_ui::scroll::vertical()
                .id_salt("debug-sidebar")
                .show(ui, |ui| {
                    if debug.help {
                        self.debug_help(ui);
                    }
                    if debug.configure || !debug.is_active() {
                        self.debug_setup(ui, &mut debug);
                    }
                    egui::CollapsingHeader::new("VARIABLES")
                        .default_open(true)
                        .show(ui, |ui| {
                            tiny_ui::scroll::vertical()
                                .id_salt("debug-vars")
                                .max_height(ui.available_height() * 0.5)
                                .show(ui, |ui| debug.variables_ui(ui));
                        });
                    egui::CollapsingHeader::new("CALL STACK")
                        .default_open(true)
                        .show(ui, |ui| {
                            tiny_ui::scroll::vertical()
                                .id_salt("debug-stack")
                                .max_height(ui.available_height() * 0.5)
                                .show(ui, |ui| debug.stack_ui(ui, &mut self.actions));
                        });
                    egui::CollapsingHeader::new("BREAKPOINTS")
                        .default_open(true)
                        .show(ui, |ui| {
                            self.debug_breakpoints(ui, &mut debug);
                        });
                });
        });
        self.ui_state.debugger = debug;
    }
    pub(crate) fn open_debug_console(&mut self) {
        self.show_terminal = true;
        self.bottom_view = BottomView::DebugConsole;
    }
    pub(crate) fn debug_console(&mut self, ui: &mut egui::Ui) {
        let debug = std::mem::take(&mut self.ui_state.debugger);
        design::padded(ui, |ui| debug.output_ui(ui));
        self.ui_state.debugger = debug;
    }
    pub(crate) fn debug_start_or_continue(&mut self) {
        self.open_debug_sidebar();
        let mut debug = std::mem::take(&mut self.ui_state.debugger);
        if debug.is_active() {
            debug.resume("continue");
        } else {
            debug.select_launch_configuration();
            self.prepare_debug_config(&mut debug);
            let missing = serde_json::from_str::<serde_json::Value>(&debug.arguments)
                .ok()
                .is_some_and(|args| args.get("program").is_some_and(serde_json::Value::is_null));
            if missing && !debug.attach {
                debug.configure = true;
                debug.status = "Choose a program in launch settings".into();
                self.ui_state.debugger = debug;
                return;
            }
            debug.start(&self.ctx, self.root.clone(), !self.restricted);
            self.show_terminal = true;
            self.bottom_view = BottomView::DebugConsole;
        }
        self.ui_state.debugger = debug;
    }
    pub(crate) fn debug_control(&mut self, command: &str) {
        if command == "stop" {
            self.ui_state.debugger.stop();
        } else {
            self.ui_state.debugger.resume(command);
        }
    }
    pub(crate) fn debug_toggle_breakpoint(&mut self) {
        if let Some(Tab::Editor(editor)) = self.tabs.get(self.focused_tab_index()) {
            let path = editor.path.clone();
            let line = editor.buf.char_to_line(editor.cursor.unwrap_or(0));
            self.debug_breakpoint_at(&path, line);
        }
    }
    pub(crate) fn debug_breakpoint_at(&mut self, path: &std::path::PathBuf, line: u32) {
        let lines = self
            .ui_state
            .debugger
            .breakpoints
            .entry(path.clone())
            .or_default();
        if !lines.insert(line) {
            lines.remove(&line);
        }
        self.ui_state.debugger.send_breakpoints(path);
    }
    fn debug_transport_controls(ui: &mut egui::Ui, debug: &mut Debugger) {
        use design::debug_controls::{Control, button};
        if let Some(targets) = debug.target_summaries().as_array().filter(|t| t.len() > 1) {
            egui::ComboBox::from_id_salt("debug-target")
                .selected_text(
                    targets
                        .iter()
                        .find(|t| t["sessionId"].as_u64() == Some(debug.session_id))
                        .and_then(|t| t["name"].as_str())
                        .unwrap_or("Debug target"),
                )
                .show_ui(ui, |ui| {
                    for target in targets {
                        let id = target["sessionId"].as_u64().unwrap_or(0);
                        if ui
                            .selectable_label(
                                debug.session_id == id,
                                target["name"].as_str().unwrap_or("Target"),
                            )
                            .clicked()
                        {
                            debug.select(id);
                        }
                    }
                });
        }
        ui.horizontal(|ui| {
            for (control, command, tip) in [
                (Control::Continue, "continue", "Continue (F5)"),
                (Control::Over, "next", "Step over (F10)"),
                (Control::Into, "stepIn", "Step into (F11)"),
                (Control::Out, "stepOut", "Step out (Shift+F11)"),
            ] {
                if ui
                    .add_enabled_ui(debug.can_resume(), |ui| button(ui, control, tip))
                    .inner
                    .on_hover_text(tip)
                    .clicked()
                {
                    debug.resume(command);
                }
            }
            if button(ui, Control::Stop, "Stop (Shift+F5)")
                .on_hover_text("Stop (Shift+F5)")
                .clicked()
            {
                debug.stop();
            }
        });
    }
    fn debug_breakpoints(&mut self, ui: &mut egui::Ui, debug: &mut Debugger) {
        if design::button(ui, "Toggle at cursor · F9").clicked() {
            self.actions.push(Action::DebugToggleBreakpoint);
        }
        for (path, lines) in &debug.breakpoints {
            if lines.is_empty() {
                continue;
            }
            let name = path.strip_prefix(&self.root).unwrap_or(path);
            for (index, line) in lines.iter().enumerate() {
                let point = debug.verified.get(path).and_then(|p| p.get(index));
                let state = match point.and_then(|p| p["verified"].as_bool()) {
                    Some(true) => "Verified",
                    Some(false) => "Unverified",
                    None => "Pending verification",
                };
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(false, format!("{}:{line}", name.display()))
                        .clicked()
                    {
                        self.actions.push(Action::OpenFileAt(path.clone(), *line));
                    }
                    ui.small(state)
                        .on_hover_text(point.and_then(|p| p["message"].as_str()).unwrap_or(state));
                    if ui
                        .add(design::IconButton::new(
                            tiny_ui::icons::CLOSE,
                            "Remove breakpoint",
                        ))
                        .clicked()
                    {
                        self.actions
                            .push(Action::DebugBreakpointAt(path.clone(), *line));
                    }
                });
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
    fn stack_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        if self.frames.is_empty() {
            ui.weak("Pause at a breakpoint to inspect stack frames and variables.");
        }

        let mut selected = None;
        for frame in &self.frames {
            if ui
                .selectable_label(
                    self.followed_frame
                        .is_some_and(|(_, _, id)| Some(id) == frame["id"].as_i64()),
                    format!(
                        "{} · {}:{}",
                        frame["name"].as_str().unwrap_or("Frame"),
                        frame["source"]["name"]
                            .as_str()
                            .and_then(|p| std::path::Path::new(p).file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or(""),
                        frame["line"]
                    ),
                )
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
            self.followed_frame = self
                .frames
                .first()
                .and_then(|f| f["id"].as_i64())
                .map(|first| (self.session_id, self.epoch, first));
        }
    }
    fn variables_ui(&mut self, ui: &mut egui::Ui) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        if self.scopes.is_empty() {
            ui.weak("Variables appear when execution pauses.");
        }
        let mut requests = Vec::new();
        for (index, scope) in self.scopes.iter().enumerate() {
            let reference = scope["variablesReference"].as_i64().unwrap_or(0);
            egui::CollapsingHeader::new(scope["name"].as_str().unwrap_or("Scope"))
                .id_salt(("debug-scope", reference))
                .default_open(index == 0)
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
            .max_height(ui.available_height())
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
        let full = value["value"].as_str().unwrap_or("");
        let label = format!(
            "{}: {}",
            value["name"].as_str().unwrap_or(""),
            full.replace('\n', " ")
        );
        let child = value["variablesReference"].as_i64().unwrap_or(0);
        if child > 0 {
            egui::CollapsingHeader::new(label)
                .id_salt((ancestors.clone(), index))
                .show(ui, |ui| {
                    variable_children(ui, children, child, ancestors, requests);
                });
        } else {
            ui.add(egui::Label::new(label).truncate())
                .on_hover_text(format!("{}\n{full}", value["type"].as_str().unwrap_or("")));
        }
    }
    ancestors.pop();
}
