use egui::{Key, RichText, Ui};
use tiny_ui::{
    design::{self, debug_controls},
    icons,
    theme::Theme,
};

use super::{action, edit, primary, publish, row, tab};

pub(in crate::agent::design_lab) const TEST_OUTPUT: &str = "$ cargo test status\n   Compiling tiny-app\n    Running status tests\ntest status::table_remains_default ... ok";

pub(in crate::agent::design_lab) fn terminal_output(ui: &mut Ui, theme: &Theme, output: &str) {
    design::well(ui)
        .fill(theme.terminal.background)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(output)
                    .monospace()
                    .color(theme.terminal.foreground),
            );
        });
    if action(ui, "Copy output") {
        ui.ctx().copy_text(output.to_owned());
    }
}

pub(super) struct Terminal {
    command: String,
    output: String,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            command: String::new(),
            output: TEST_OUTPUT.into(),
        }
    }
}

impl Terminal {
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        design::status_pill(ui, icons::CHECK, "Shell ready", theme.added);
        terminal_output(ui, theme, &self.output);
        let input = edit(ui, "Sample terminal command", &mut self.command);
        let enter = (input.has_focus() || input.lost_focus())
            && ui.input(|state| state.key_pressed(Key::Enter));
        ui.horizontal_wrapped(|ui| {
            if primary(ui, theme, "Run command") || enter {
                self.run();
            }
            if action(ui, "Clear output") {
                self.output = "Output cleared".into();
            }
        });
        design::panel::note(ui, "Try help or cargo test status");
    }

    fn run(&mut self) {
        let command = std::mem::take(&mut self.command);
        let command = command.trim();
        self.output = match command {
            "" => return,
            "help" => "$ help\nAvailable sample commands: help, cargo test status, clear".into(),
            "cargo test status" => TEST_OUTPUT.into(),
            "clear" => "Output cleared".into(),
            _ => format!("$ {command}\nCommand unavailable in the sample terminal"),
        };
    }
}

#[derive(Default)]
pub(super) struct Problems {
    errors_only: bool,
    selected: Option<usize>,
}

impl Problems {
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        const DIAGNOSTICS: [(&str, &str, &str); 2] = [
            (
                "Unexpected argument",
                "src/status.rs:18",
                "The status formatter takes one argument.",
            ),
            (
                "Unused import",
                "src/main.rs:42",
                "Remove the unused import of std::path::Path.",
            ),
        ];
        ui.horizontal_wrapped(|ui| {
            if tab(ui, "All problems", !self.errors_only) {
                self.errors_only = false;
            }
            if tab(ui, "Errors only", self.errors_only) {
                self.errors_only = true;
                if self.selected == Some(1) {
                    self.selected = None;
                }
            }
            design::status_pill(ui, icons::ERROR, "1 error", theme.removed);
            design::status_pill(ui, icons::WARNING, "1 warning", theme.modified);
        });
        for (index, (name, path, _)) in DIAGNOSTICS.iter().enumerate() {
            if (!self.errors_only || index == 0)
                && row(ui, name, path, self.selected == Some(index))
            {
                self.selected = Some(index);
            }
        }
        if let Some(index) = self.selected {
            design::panel::note(ui, DIAGNOSTICS[index].2);
        }
    }
}

#[derive(Default)]
pub(super) struct Settings {
    wrapping: bool,
    line_numbers: bool,
}

impl Settings {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        design::panel::heading(ui, "Editor");
        for (name, detail, value) in [
            (
                "Word wrap",
                "Display long lines across the viewport",
                &mut self.wrapping,
            ),
            (
                "Line numbers",
                "Show the editor gutter",
                &mut self.line_numbers,
            ),
        ] {
            let response = ui.checkbox(value, name);
            publish(ui, name, response);
            design::panel::note(ui, detail);
        }
        design::well(ui).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let code = if self.line_numbers {
                "18  pub fn status(changes: &[Change]) -> String {"
            } else {
                "pub fn status(changes: &[Change]) -> String {"
            };
            let label = egui::Label::new(RichText::new(code).monospace());
            ui.add(if self.wrapping {
                label.wrap()
            } else {
                label.truncate()
            });
        });
    }
}

pub(super) struct Debugger {
    paused_line: Option<usize>,
    breakpoint: bool,
    finished: bool,
}

impl Default for Debugger {
    fn default() -> Self {
        Self {
            paused_line: None,
            breakpoint: true,
            finished: false,
        }
    }
}

impl Debugger {
    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) {
        use debug_controls::Control;

        ui.horizontal_wrapped(|ui| {
            if let Some(line) = self.paused_line {
                design::status_pill(ui, icons::INFO, "Paused", theme.modified);
                for (control, label) in [
                    (Control::Continue, "Continue"),
                    (Control::Over, "Step over"),
                    (Control::Stop, "Stop debugging"),
                ] {
                    let response = debug_controls::button(ui, control, label);
                    if publish(ui, label, response).clicked() {
                        self.paused_line = match control {
                            Control::Over if line < 20 => Some(line + 1),
                            _ => None,
                        };
                        self.finished = self.paused_line.is_none();
                    }
                }
            } else {
                let status = if self.finished {
                    "Session ended"
                } else {
                    "Ready to debug"
                };
                design::status_pill(ui, "", status, theme.accent);
                if primary(ui, theme, "Start debugging") {
                    self.paused_line = self.breakpoint.then_some(18);
                    self.finished = !self.breakpoint;
                }
            }
        });
        design::panel::heading(ui, "Breakpoints");
        let breakpoint = ui.checkbox(&mut self.breakpoint, "src/status.rs:18");
        publish(ui, "Status breakpoint", breakpoint);
        design::panel::heading(ui, "Call stack");
        if let Some(line) = self.paused_line {
            design::panel::note(ui, &format!("status · src/status.rs:{line}"));
            design::panel::note(ui, "main · src/main.rs:42");
        } else {
            design::panel::empty(ui, "No paused threads");
        }
    }
}
