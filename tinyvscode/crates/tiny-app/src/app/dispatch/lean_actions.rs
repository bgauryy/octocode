//! Execution of Lean VS Code actions: `Cmd+D` multi-cursor, `tasks.json` + test runner,
//! File Timeline diffs, live HTML/SVG preview, stack profile switching, and editor toggles.

use std::path::Path;
use std::time::Instant;

use tiny_config::ConfigFile;

use crate::editor::imports::collect_workspace_import_updates;
use crate::editor::timeline::{TimelineEntry, TimelineSource, local_snapshot_diff};
use crate::shell::web::WebTab;

use super::super::App;
use super::super::actions::Action;
use super::super::tabs::Tab;
use super::super::tasks_runner::{best_test_command, discover_tasks};

pub(crate) fn is_live_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "html" | "htm" | "svg"))
}

pub(crate) fn render_live_html(path: &Path, raw: &str) -> String {
    let base_href = path
        .parent()
        .map(|p| format!("{}/", tiny_lsp::uri(p).trim_end_matches('/')))
        .unwrap_or_default();
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        return format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><base href=\"{base_href}\">\
             <style>html,body{{margin:0;padding:16px;background:#18181b;display:flex;justify-content:center;align-items:center;min-height:100vh}}</style>\
             </head><body>{raw}</body></html>"
        );
    }
    let base_tag = format!("<base href=\"{base_href}\">");
    if let Some(head_idx) = raw.to_ascii_lowercase().find("<head>") {
        let insert_at = head_idx + "<head>".len();
        let mut out = String::with_capacity(raw.len() + base_tag.len());
        out.push_str(&raw[..insert_at]);
        out.push_str(&base_tag);
        out.push_str(&raw[insert_at..]);
        out
    } else {
        format!("{base_tag}{raw}")
    }
}

impl App {
    pub(super) fn run_lean_action(&mut self, action: Action) {
        match action {
            Action::AddNextOccurrence => {
                if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) {
                    crate::editor::multi_cursor::add_next_occurrence(&self.ctx, editor);
                }
            }
            Action::RunTaskCommand { name, command } => {
                self.run_in_terminal(name, command);
            }
            Action::RunTests => {
                let active_file = self
                    .tabs
                    .get(self.active_tab)
                    .and_then(Tab::path)
                    .map(Path::to_path_buf);
                match best_test_command(&self.root, &self.config.tasks, active_file.as_deref()) {
                    Some((name, command)) => self.run_in_terminal(name, command),
                    None => self.notify(
                        "No test runner detected (add `test = \"...\"` under `[tasks]` or `.vscode/tasks.json`)",
                        true,
                    ),
                }
            }
            Action::OpenTimelineEntry { path, entry } => {
                self.open_timeline_entry(&path, entry);
            }
            Action::SwitchProfile(profile_name) => {
                self.switch_stack_profile(&profile_name);
            }
            Action::OpenProcessExplorer => {
                self.open_process_explorer();
            }
            Action::StartPluginBisect => {
                self.start_plugin_bisect();
            }
            Action::BisectStep { bad } => {
                self.step_plugin_bisect(bad);
            }
            Action::StopPluginBisect => {
                self.stop_plugin_bisect();
            }
            Action::ToggleStickyScroll => {
                self.config.sticky_scroll ^= true;
                self.notify_editor_toggle("Sticky Scroll", self.config.sticky_scroll);
            }
            Action::ToggleErrorLens => {
                self.config.error_lens ^= true;
                self.notify_editor_toggle("Inline Error Lens", self.config.error_lens);
            }
            Action::ToggleBracketColorization => {
                self.config.bracket_colorization ^= true;
                self.config.bracket_guides = self.config.bracket_colorization;
                self.notify_editor_toggle(
                    "Bracket Pair Colorization & Guides",
                    self.config.bracket_colorization,
                );
            }
            Action::ToggleLinkedEditing => {
                self.config.linked_editing ^= true;
                self.notify_editor_toggle("Linked Tag Editing", self.config.linked_editing);
            }
            other => self.run_ux_action(other),
        }
    }

    fn notify_editor_toggle(&mut self, label: &str, enabled: bool) {
        self.publish_editor_prefs();
        let state = if enabled { "enabled" } else { "disabled" };
        self.notify(format!("{label} {state}"), false);
    }

    pub(super) fn run_named_task(&mut self, name: &str) {
        if let Some(task) = discover_tasks(&self.root, &self.config.tasks)
            .into_iter()
            .find(|t| t.name == name)
        {
            self.run_in_terminal(task.name, task.command);
        } else {
            self.notify(
                format!("No task named {name} in settings or tasks.json"),
                true,
            );
        }
    }

    pub(crate) fn publish_editor_prefs(&mut self) {
        if let Ok(mut guard) = self.shared_config.write() {
            *guard = self.config.clone();
        }
        let mut prefs = crate::editor::prefs::EditorPrefs::from_config(&self.config);
        prefs.word_wrap = self.ui_state.word_wrap;
        prefs.publish(&self.ctx);
        self.ctx.request_repaint();
    }

    fn open_timeline_entry(&mut self, path: &Path, entry: TimelineEntry) {
        match entry.source {
            TimelineSource::GitCommit { hash, .. } => {
                let Some(repo) = self.repo.clone() else {
                    return;
                };
                let target = path.to_path_buf();
                let subject = entry.label;
                self.spawn(move || {
                    let result = match repo.show_file_diff(&hash, &target) {
                        Ok(diff) if !diff.trim().is_empty() => Ok(diff),
                        _ => repo.show(&hash),
                    };
                    super::super::Msg::Commit {
                        hash,
                        subject,
                        result,
                    }
                });
            }
            TimelineSource::LocalSave { snapshot_path } => {
                let open_text = self.tabs.iter().find_map(|t| match t {
                    Tab::Editor(ed) if ed.path == path => Some(ed.text.clone()),
                    _ => None,
                });
                let target = path.to_path_buf();
                let subject = entry.label;
                self.spawn(move || {
                    let result = std::fs::read_to_string(&snapshot_path)
                        .map_err(anyhow::Error::from)
                        .map(|snap_text| {
                            let current = open_text
                                .or_else(|| std::fs::read_to_string(&target).ok())
                                .unwrap_or_default();
                            local_snapshot_diff(&target, &snap_text, &current)
                        });
                    super::super::Msg::Commit {
                        hash: "local".to_owned(),
                        subject,
                        result,
                    }
                });
            }
        }
    }

    pub(crate) fn switch_stack_profile(&mut self, raw_name: &str) {
        let profile_dir = match tiny_config::create_profile(&self.base_home, raw_name) {
            Ok(dir) => dir,
            Err(err) => return self.fail(err),
        };
        let clean =
            tiny_config::sanitize_profile_name(raw_name).unwrap_or_else(|_| "default".into());
        if let Some(store) = &self.store
            && !self.workspace_spec.is_empty()
        {
            let _ = store.set_workspace_profile(&self.workspace_spec.storage_key(), &clean);
        }
        self.bisect = None;
        for plugin in &mut self.plugins {
            let _ = plugin.retire();
        }
        self.plugins.clear();
        self.lsp = super::super::servers::Servers::default();
        for tab in &mut self.tabs {
            if let Tab::Editor(ed) = tab {
                ed.view.lsp.detach();
            }
        }

        self.active_profile.clone_from(&clean);
        self.home = profile_dir;
        self.config_file = ConfigFile::new(&self.home);
        if let Some(Ok((cfg, unknown))) = self.config_file.poll() {
            self.config = cfg;
            if let Some(msg) = super::super::settings::unknown_keys_notice(&unknown) {
                self.notify(msg, true);
            }
        }
        if let Some(problem) = self.apply_config() {
            self.notify(problem, true);
        }
        self.load_plugins();
        self.notify(
            format!("Switched to isolated stack profile '{clean}'"),
            false,
        );
    }

    pub(crate) fn rewrite_imports_after_rename(&mut self, from: &Path, to: &Path) -> usize {
        if !self.config.update_imports_on_rename {
            return 0;
        }
        let roots: Vec<_> = self
            .all_workspace_roots()
            .into_iter()
            .map(|(p, _, _)| p)
            .collect();
        let updates =
            collect_workspace_import_updates(&roots, &self.config.exclude_globs, from, to);
        let mut applied = 0usize;
        let now = Instant::now();
        for (file_path, new_text) in updates {
            let mut updated_open_tab = false;
            for tab in &mut self.tabs {
                if let Tab::Editor(ed) = tab
                    && ed.path == file_path
                {
                    ed.text.clone_from(&new_text);
                    ed.changed(now);
                    let _ = ed.save(false);
                    updated_open_tab = true;
                }
            }
            if updated_open_tab
                || crate::editor::files::write_file(&file_path, new_text.as_bytes()).is_ok()
            {
                applied += 1;
            }
        }
        applied
    }

    pub(crate) fn open_live_html_preview(&mut self, path: &Path, html: String) {
        let open = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, Tab::Web(web) if web.page_of() == Some(path)));
        let preview_index = if let Some(index) = open {
            if let Tab::Web(web) = &mut self.tabs[index] {
                web.set_page(html);
            }
            index
        } else {
            self.tabs.push(Tab::Web(WebTab::page(path, html)));
            self.tabs.len() - 1
        };
        if preview_index == self.active_tab {
            self.active_tab = preview_index;
        } else {
            self.ui_state.split_tab = Some(preview_index);
        }
    }
}
