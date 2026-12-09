//! Debug controls, stack and variables; all process I/O stays in tiny-lsp's DAP worker.
use super::Debugger;
use crate::app::{Action, App, tabs::Tab};
use eframe::egui::{self, Context};
use serde_json::json;
use std::sync::Arc;
use tiny_core::lsp::dap::Session;

impl App {
    pub(crate) fn show_debugger(&mut self, ctx: &Context) {
        let mut debug = std::mem::take(&mut self.ui_state.debugger);
        if debug.root != self.root || self.restricted {
            debug.session = None;
            debug.pending.clear();
            debug.invalidate();
            debug.root.clone_from(&self.root);
        }
        debug.poll();
        let mut open = debug.open;
        if open {
            egui::Window::new("Debugger")
                .open(&mut open)
                .default_width(600.0)
                .show(ctx, |ui| {
                    self.debug_controls(ui, &mut debug);
                    debug.inspect_ui(ui, &mut self.actions);
                });
        }
        debug.open = open;
        self.ui_state.debugger = debug;
    }

    fn debug_controls(&mut self, ui: &mut egui::Ui, debug: &mut Debugger) {
        ui.label(&debug.status);
        ui.add_enabled_ui(debug.session.is_none(), |ui| {
            egui::ComboBox::from_label("Adapter")
                .selected_text(&debug.command)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut debug.command,
                        "python3 -m debugpy.adapter".into(),
                        "Python (debugpy)",
                    );
                    for plugin in self.plugins.iter().filter(|p| p.is_enabled()) {
                        for adapter in &plugin.manifest.adapters {
                            ui.selectable_value(
                                &mut debug.command,
                                adapter.command.clone(),
                                &adapter.name,
                            );
                        }
                    }
                });
            ui.text_edit_singleline(&mut debug.command);
            if ui
                .checkbox(&mut debug.attach, "Attach to an existing process")
                .changed()
            {
                debug.arguments.clear();
            }
            if debug.arguments.is_empty() {
                let program = self.tabs.get(self.focused_tab_index()).and_then(Tab::path);
                debug.arguments = if debug.attach {
                    json!({"connect":{"host":"127.0.0.1","port":5678}})
                } else {
                    json!({"program":program,"cwd":self.root,"console":"internalConsole"})
                }
                .to_string();
            }
            ui.label("Launch / attach arguments (JSON)");
            ui.text_edit_multiline(&mut debug.arguments);
            if ui
                .add_enabled(!self.restricted, egui::Button::new("Start debugging"))
                .clicked()
            {
                debug.start(ui.ctx(), self.root.clone(), !self.restricted);
            }
            if ui
                .add_enabled(!self.restricted, egui::Button::new("Install debugpy"))
                .clicked()
            {
                self.actions.push(Action::RunTaskCommand {
                    name: "Install debugpy".into(),
                    command: "python3 -m pip install --user debugpy".into(),
                });
            }
        });
        if self.restricted {
            ui.label("Trust this folder to start a debug adapter.");
        }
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
        for (path, lines) in &debug.breakpoints {
            if !lines.is_empty() {
                ui.label(format!("{}: {lines:?}", path.display()));
            }
        }
        ui.horizontal(|ui| {
            for (label, command) in [
                ("Continue", "continue"),
                ("Step over", "next"),
                ("Step into", "stepIn"),
                ("Step out", "stepOut"),
            ] {
                if ui
                    .add_enabled(debug.thread.is_some(), egui::Button::new(label))
                    .clicked()
                {
                    debug.request(command, &json!({"threadId":debug.thread}));
                    debug.invalidate();
                }
            }
            if ui
                .add_enabled(debug.session.is_some(), egui::Button::new("Stop"))
                .clicked()
            {
                debug.request("disconnect", &json!({"terminateDebuggee":!debug.attach}));
                debug.session = None;
                debug.invalidate();
                debug.status = "Stopped".into();
            }
        });
    }
}
impl Debugger {
    fn start(&mut self, ctx: &Context, root: std::path::PathBuf, trusted: bool) {
        if serde_json::from_str::<serde_json::Value>(&self.arguments).is_err() {
            self.status = "Invalid launch/attach JSON".into();
            return;
        }
        let ctx = ctx.clone();
        match Session::start(
            &self.command,
            root,
            trusted,
            Arc::new(move || ctx.request_repaint()),
        ) {
            Ok(session) => {
                self.session = Some(session);
                self.pending.clear();
                self.configuration = super::Configuration::Waiting;
                self.invalidate();
                self.status = "Starting…".into();
                self.request(
                    "initialize",
                    &json!({"clientID":"tinyeditor", "adapterID":"debugpy",
                    "pathFormat":"path", "linesStartAt1":true, "columnsStartAt1":true,
                    "supportsRunInTerminalRequest":false, "supportsVariableType":true}),
                );
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    fn inspect_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.label("Call stack");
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
        ui.label("Variables");
        let mut expand = None;
        tiny_ui::list::virtual_list(
            ui,
            egui::Id::unique("debug-variables"),
            tiny_ui::design::ROW,
            self.variables.len(),
            None,
            None,
            |ui, range| {
                for index in range {
                    let value = &self.variables[index];
                    let label = format!(
                        "{} = {}",
                        value["name"].as_str().unwrap_or(""),
                        value["value"].as_str().unwrap_or("")
                    );
                    if ui.selectable_label(false, label).clicked() {
                        expand = value["variablesReference"].as_i64();
                    }
                }
            },
        );
        if let Some(reference) = expand {
            self.variables.clear();
            self.inspect_variables(reference);
        }
    }
}
