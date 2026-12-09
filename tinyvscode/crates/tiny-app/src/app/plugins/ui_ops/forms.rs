//! Plugin HTML form tabs (CSP-locked) and plugin requests to run a terminal command.

use serde_json::json;

use super::super::super::App;
use super::super::super::tabs::Tab;
use crate::host::forms::{parse_form_submission, wrap_plugin_form_html};
use crate::shell::web::WebTab;

impl App {
    pub(crate) fn on_plugin_terminal(&mut self, plugin: String, command: String) {
        if self.restricted {
            self.notify(
                format!("Plugin {plugin} may not run commands in restricted mode"),
                true,
            );
        } else {
            self.ask_terminal = Some((plugin, command));
        }
    }

    pub(crate) fn on_plugin_open_form(&mut self, plugin_id: &str, title: &str, html: String) {
        if !crate::shell::web::EMBEDDED {
            return self.notify("This build has no embedded web view for plugin forms", true);
        }
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| matches!(t, Tab::Web(w) if w.plugin_form.as_deref() == Some(plugin_id)))
        {
            if let Tab::Web(web) = &mut self.tabs[idx] {
                web.set_page(html);
            }
            self.active_tab = idx;
            return;
        }
        self.open_tab(Tab::Web(WebTab::plugin_form(plugin_id, title, html)));
    }

    pub(crate) fn open_plugin_default_form(
        &mut self,
        plugin_id: &str,
        form_override: Option<&str>,
    ) {
        let Some(p) = self.plugins.iter().find(|p| p.id == plugin_id) else {
            return;
        };
        let Some(rel) = form_override.map(str::to_owned).or_else(|| p.form_path()) else {
            return;
        };
        let full = p.dir.join(&rel);
        let title = format!("{} Settings", p.name);
        if std::fs::metadata(&full)
            .is_ok_and(|m| m.len() > tiny_core::plugin::MAX_OUTPUT_BYTES as u64)
        {
            return self.notify(format!("Could not open {rel}: form exceeds 4 MiB"), true);
        }
        match std::fs::read_to_string(&full) {
            Ok(raw) => self.on_plugin_open_form(plugin_id, &title, wrap_plugin_form_html(&raw)),
            Err(err) => self.notify(format!("Could not open {rel}: {err}"), true),
        }
    }

    /// Drains any `tinyplugin://submit?...` URLs captured by open `WebTab::plugin_form` tabs.
    pub(crate) fn drain_plugin_form_submissions(&mut self) {
        let mut events = Vec::new();
        for tab in &mut self.tabs {
            if let Tab::Web(web) = tab {
                events.extend(web.take_plugin_submissions());
            }
        }
        for (plugin_id, url) in events {
            if let Some((form_id, values)) = parse_form_submission(&url) {
                let delivered = self.send_plugin_ui_event(
                    &plugin_id,
                    "ui:form-submitted",
                    &json!({ "form": form_id, "values": values }),
                );
                if delivered {
                    self.notify(format!("Saved `{plugin_id}` settings"), false);
                }
            }
        }
    }
}
