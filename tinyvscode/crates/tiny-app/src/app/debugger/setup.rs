//! In-context setup: bundled adapter, optional downloads and language-specific launch tips.
use super::Debugger;
use crate::app::{Action, App, tabs::Tab};
use eframe::egui;
use serde_json::json;
use tiny_ui::design;
impl App {
    pub(super) fn prepare_debug_config(&self, debug: &mut Debugger) {
        if !debug.arguments.is_empty() {
            return;
        }
        let program = self.tabs.get(self.focused_tab_index()).and_then(Tab::path);
        if !debug.initialized {
            let extension = program.and_then(|p| p.extension()).and_then(|s| s.to_str());
            debug.command = match extension {
                Some("py") => "python3 -m debugpy.adapter",
                Some("rs" | "c" | "cpp") => tiny_core::lsp::dap::packages::rust_command(),
                _ => "javascript",
            }
            .into();
            debug.initialized = true;
        }
        let source_needs_build = program
            .and_then(|p| p.extension())
            .and_then(|s| s.to_str())
            .is_some_and(|ext| matches!(ext, "rs" | "c" | "cpp" | "ts" | "tsx" | "jsx"));
        let program = if source_needs_build { None } else { program };
        let args = if debug.attach {
            json!({})
        } else {
            json!({"program":program,"cwd":self.root})
        };
        debug.arguments = serde_json::to_string_pretty(&args).unwrap_or_default();
    }
    pub(super) fn debug_setup(&mut self, ui: &mut egui::Ui, debug: &mut Debugger) {
        ui.add_enabled_ui(!debug.is_active(), |ui| {
            if !debug.configure {
                ui.weak("Open a program, set a breakpoint with F9, then press F5.");
                if design::button(ui, "Configure launch…").clicked() {
                    debug.configure = true;
                }
                return;
            }
            debug.select_launch_configuration();

            let previous = debug.command.clone();
            egui::ComboBox::from_id_salt("debug-adapter")
                .width(ui.available_width())
                .selected_text(adapter_label(&debug.command))
                .show_ui(ui, |ui| {
                    for (command, label) in [
                        ("javascript", "JavaScript / TypeScript"),
                        ("python3 -m debugpy.adapter", "Python · debugpy"),
                        (
                            tiny_core::lsp::dap::packages::rust_command(),
                            "Rust · system LLDB",
                        ),
                        ("codelldb", "Rust / C++ · CodeLLDB"),
                    ] {
                        ui.selectable_value(&mut debug.command, command.into(), label);
                    }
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
            if previous != debug.command {
                debug.arguments.clear();
                self.prepare_debug_config(debug);
            }
            if ui
                .checkbox(&mut debug.attach, "Attach to a running process")
                .changed()
            {
                debug.arguments.clear();
                self.prepare_debug_config(debug);
            }
            program_field(ui, debug);
            setup_tips(ui, &debug.command, debug.attach);
            egui::CollapsingHeader::new("Adapter and launch JSON").show(ui, |ui| {
                ui.text_edit_singleline(&mut debug.command);
                tiny_ui::scroll::vertical()
                    .id_salt("debug-json")
                    .max_height(150.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut debug.arguments)
                                .desired_width(f32::INFINITY)
                                .font(egui::TextStyle::Monospace),
                        );
                    });
            });
            if design::button(ui, "Done").clicked() {
                debug.configure = false;
            }
        });
    }
    pub(super) fn debug_start_button(&mut self, ui: &mut egui::Ui, _debug: &mut Debugger) {
        if ui
            .add_enabled_ui(!self.restricted, |ui| {
                design::primary_button(
                    ui,
                    "Run and Debug · F5",
                    self.theme.on_accent(),
                    ui.available_width(),
                )
            })
            .inner
            .clicked()
        {
            self.actions.push(Action::DebugStartContinue);
        }
    }
    pub(super) fn debug_help(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Debug with confidence").size(design::TITLE));
        ui.weak("Set a breakpoint → Start → Inspect → Step.");
        ui.add_space(2.0 * design::UNIT);
        for (heading, body) in [
            (
                "JavaScript / TypeScript",
                "The adapter is bundled; install Node.js on PATH. For TypeScript, compile with sourceMap: true, choose the emitted .js program and set outFiles to its output glob in Adapter and launch JSON. Breakpoints belong in the original .ts file.",
            ),
            (
                "Rust / C++",
                "Build with debug symbols. Program is the compiled executable, not the source file. Use system LLDB or opt into CodeLLDB below.",
            ),
            (
                "Attach to a running program",
                "Node: start with --inspect and set port: 9229 in the attach JSON. Python: use tcp://127.0.0.1:PORT for an existing debugpy server. Native adapters need their process ID settings.",
            ),
        ] {
            egui::CollapsingHeader::new(heading).show(ui, |ui| {
                ui.label(body);
            });
        }
        egui::CollapsingHeader::new("Debugging tips").show(ui, |ui| {
            ui.label("Breakpoints: place the editor cursor on an executable line and use Toggle at cursor or press F9. Wait for Verified before continuing.");
            ui.label("Step over runs the current line. Step into enters a call. Step out returns to its caller.");
            ui.label("Select a stack frame to inspect its scopes; expand variables to see child values. The Debug Console retains recent program output.");
            ui.label("Node subprocesses appear as separate targets. Select the paused target to inspect it. Stop closes the session group.");
            ui.label("Tiny Agent can use the same debug tool. Execution controls require approval; status reads do not.");
            ui.label("Add another language: tinyeditor --debuggers add recipe.json, then --debuggers install NAME. Select package:NAME as the adapter. Registration alone downloads nothing.");
        });
        ui.add_space(2.0 * design::UNIT);
        design::card(ui).show(ui, |ui| {
            ui.label(egui::RichText::new("Optional language adapters").strong());
            self.debug_downloads(ui);
        });
    }
    fn debug_downloads(&mut self, ui: &mut egui::Ui) {
        ui.label("Optional adapters download only when you choose to install them.");
        if ui
            .add_enabled(
                !self.restricted,
                egui::Button::new("Download CodeLLDB (optional)"),
            )
            .clicked()
            && let Ok(exe) = std::env::current_exe()
        {
            self.actions.push(Action::RunTaskCommand {
                name: "Download CodeLLDB".into(),
                command: tiny_core::lsp::join_command(&[
                    &exe.to_string_lossy(),
                    "--debuggers",
                    "install",
                    "codelldb",
                ]),
            });
        }
        if ui
            .add_enabled(
                !self.restricted,
                egui::Button::new("Install debugpy (Python)"),
            )
            .clicked()
        {
            self.actions.push(Action::RunTaskCommand {
                name: "Install debugpy".into(),
                command: "python3 -m pip install --user debugpy".into(),
            });
        }
    }
}
fn adapter_label(command: &str) -> &str {
    match command {
        "javascript" => "JavaScript / TypeScript",
        "python3 -m debugpy.adapter" => "Python · debugpy",
        "codelldb" => "Rust / C++ · CodeLLDB",
        "xcrun lldb-dap" | "lldb-dap" => "Rust / native · system LLDB",
        other => other,
    }
}
fn setup_tips(ui: &mut egui::Ui, command: &str, attach: bool) {
    if command == "javascript" {
        ui.horizontal(|ui| {
            design::tag_label(
                ui,
                "Built in",
                (ui.visuals().selection.bg_fill, ui.visuals().text_color()),
            );
            ui.weak("Requires Node.js on PATH");
        });
        if attach {
            ui.weak("Start Node with --inspect; set its port in Adapter and launch JSON.");
        } else {
            ui.weak(
                "TypeScript: compile sourceMap files first, then choose the emitted JavaScript.",
            );
        }
    } else if command.contains("lldb") {
        ui.weak("Build with debug symbols; select the compiled executable.");
    } else if command.contains("debugpy") {
        ui.weak("Use a Python environment with debugpy installed. See Help for setup.");
    } else {
        ui.weak("Use this adapter's launch settings. See Help for optional packages.");
    }
}

fn program_field(ui: &mut egui::Ui, debug: &mut Debugger) {
    if debug.attach {
        return;
    }
    let Ok(mut args) = serde_json::from_str::<serde_json::Value>(&debug.arguments) else {
        ui.label("Fix the JSON in Adapter and launch JSON before starting.");
        return;
    };
    if !args.is_object() {
        return;
    }
    let mut program = args["program"].as_str().unwrap_or_default().to_owned();
    ui.label("Program to debug");
    if ui
        .add(
            egui::TextEdit::singleline(&mut program)
                .hint_text("Absolute path to JavaScript, Python, or a compiled executable")
                .desired_width(f32::INFINITY),
        )
        .changed()
    {
        args["program"] = json!(program);
        debug.arguments = serde_json::to_string_pretty(&args).unwrap_or_default();
    }
    if program.is_empty() {
        ui.label("Open a source file first, or enter the program path here.");
    }
}
