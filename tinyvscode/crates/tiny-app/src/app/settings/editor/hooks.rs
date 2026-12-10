//! Explicit, per-profile opt-in; external CLI agents own their own hook configuration.
use egui::Ui;
use tiny_core::config::{AgentKind, AgentProfile, HookEvent, WasmHook};
use tiny_ui::design;

pub(super) fn show(ui: &mut Ui, profile: &mut AgentProfile) {
    if profile.kind != AgentKind::Api {
        return;
    }
    ui.collapsing("Tiny Agent hooks", |ui| {
        ui.label("Check tool calls before or after they run. Applies only to this Tiny Agent profile.");
        ui.label("For shared hooks, install a plugin package and enter its ID and module path. Installing alone does not enable hooks.");
        let mut remove = None;
        for (index, hook) in profile.hooks.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("Hook {}", index + 1));
                    if design::button(ui, "Remove hook").clicked() { remove = Some(index); }
                });
                egui::ComboBox::from_id_salt("event")
                    .selected_text(match hook.event { HookEvent::BeforeTool => "Before tool · can block", HookEvent::AfterTool => "After tool · report only" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut hook.event, HookEvent::BeforeTool, "Before tool · can block");
                        ui.selectable_value(&mut hook.event, HookEvent::AfterTool, "After tool · report only");
                    });
                let mut packaged = hook.plugin.is_some();
                if ui.checkbox(&mut packaged, "Installed plugin module").changed() {
                    hook.plugin = packaged.then(String::new);
                }
                if let Some(id) = &mut hook.plugin {
                    super::layout::caption(ui, "Plugin ID");
                    ui.text_edit_singleline(id);
                }
                super::layout::caption(ui, if packaged { "Module path inside the plugin" } else { "Module path inside the workspace" });
                ui.text_edit_singleline(&mut hook.wasm_path);
                ui.label("Tools: exact routed names, such as write, edit or mcp. No entries means all tools.");
                let mut remove_tool = None;
                for (i, tool) in hook.tools.iter_mut().enumerate() {
                    ui.push_id(i, |ui| ui.horizontal(|ui| {
                        ui.text_edit_singleline(tool);
                        if design::button(ui, "Remove tool").clicked() { remove_tool = Some(i); }
                    }));
                }
                if let Some(i) = remove_tool { hook.tools.remove(i); }
                if design::button(ui, "Add tool filter").clicked() { hook.tools.push(String::new()); }
                if let Err(error) = hook.validate() { ui.label(error.to_string()); }
                ui.add_space(f32::from(design::PAD));
            });
        }
        if let Some(index) = remove { profile.hooks.remove(index); }
        if design::button(ui, "Add hook").clicked() {
            profile.hooks.push(WasmHook { event: HookEvent::BeforeTool, plugin: None, wasm_path: String::new(), tools: vec!["write".into(), "edit".into()] });
        }
        ui.label("Save this profile, then reconnect. Missing or invalid before-hooks block matching tools.");
    });
}

#[cfg(test)]
mod tests;
