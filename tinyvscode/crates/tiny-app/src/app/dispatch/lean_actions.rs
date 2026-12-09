//! Execution of Lean VS Code actions: `Cmd+D` multi-cursor, `tasks.json` + test runner,
//! File Timeline diffs, live HTML/SVG preview, stack profile switching, and editor toggles.

use std::path::{Path, PathBuf};
use std::time::Instant;

use tiny_core::config::ConfigFile;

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
        .map(|p| format!("{}/", tiny_core::lsp::uri(p).trim_end_matches('/')))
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
    /// Runs an editing operation on the focused editor; a comment toggle in a file whose
    /// language has no comment markers says so.
    fn run_edit_op(&mut self, op: crate::editor::edit_ops::Op) {
        use crate::editor::edit_ops::Op;
        let index = self.focused_tab_index();
        let Some(Tab::Editor(editor)) = self.tabs.get_mut(index) else {
            return;
        };
        if crate::editor::edit_ops::keys::run(&self.ctx, editor, op) {
            return;
        }
        let language = editor.language.as_deref();
        let missing = match op {
            Op::ToggleLineComment => {
                language.is_none_or(|l| l.line_comment().is_none() && l.block_comment().is_none())
            }
            Op::ToggleBlockComment => language.is_none_or(|l| l.block_comment().is_none()),
            _ => false,
        };
        if missing {
            self.notify(
                "This file's language has no comment markers for that",
                false,
            );
        }
    }

    pub(super) fn run_lean_action(&mut self, action: Action) {
        match action {
            Action::AddNextOccurrence => {
                if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) {
                    crate::editor::multi_cursor::add_next_occurrence(&self.ctx, editor);
                }
            }
            Action::Edit(op) => self.run_edit_op(op),
            Action::Format { selection } => self.format_focused(selection),
            Action::Fold(op) => self.fold_focused(op),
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
            Action::ToggleInlayHints => {
                self.config.inlay_hints ^= true;
                self.notify_editor_toggle("Inlay Hints", self.config.inlay_hints);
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
                let open_text =
                    super::super::tabs::editor_ref(&self.tabs, path).map(|ed| ed.text.clone());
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
        let profile_dir = match tiny_core::config::create_profile(&self.base_home, raw_name) {
            Ok(dir) => dir,
            Err(err) => return self.fail(err),
        };
        let clean =
            tiny_core::config::sanitize_profile_name(raw_name).unwrap_or_else(|_| "default".into());
        if let Some(store) = self.store.clone()
            && !self.workspace_spec.is_empty()
        {
            let (key, clean) = (self.workspace_spec.storage_key(), clean.clone());
            self.spawn(move || {
                super::super::msg::Msg::Quiet(store.set_workspace_profile(&key, &clean))
            });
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

    /// Rewrites the imports that named `from` to name `to`: the walk, the reads and the writes of
    /// files no tab has open run on a worker; open tabs take their new text when it is back.
    pub(crate) fn rewrite_imports_after_rename(&mut self, from: &Path, to: &Path) {
        if !self.config.update_imports_on_rename {
            return;
        }
        let roots: Vec<_> = self
            .all_workspace_roots()
            .into_iter()
            .map(|(p, _, _)| p)
            .collect();
        let open: Vec<_> = self
            .tabs
            .iter()
            .filter_map(Tab::path)
            .map(Path::to_path_buf)
            .collect();
        let (excludes, from, to) = (
            self.config.exclude_globs.clone(),
            from.to_owned(),
            to.to_owned(),
        );
        self.spawn(move || {
            let mut written = 0usize;
            let mut for_tabs = Vec::new();
            for (path, text) in collect_workspace_import_updates(&roots, &excludes, &from, &to) {
                if open.contains(&path) {
                    for_tabs.push((path, text));
                } else if crate::editor::files::write_file(&path, text.as_bytes()).is_ok() {
                    written += 1;
                }
            }
            super::super::msg::Msg::ImportsRewritten { written, for_tabs }
        });
    }

    /// Puts rewritten imports into open tabs; one with unsaved edits keeps them and is counted.
    pub(in crate::app) fn on_imports_rewritten(
        &mut self,
        written: usize,
        for_tabs: Vec<(PathBuf, String)>,
    ) {
        let (mut updated, mut kept) = (written, 0usize);
        let now = Instant::now();
        for (path, text) in for_tabs {
            let tab = super::super::tabs::editor_mut(&mut self.tabs, &path);
            match tab {
                Some(ed) if ed.dirty => kept += 1,
                Some(ed) => {
                    ed.text = text;
                    ed.changed(now);
                    let _ = ed.save(false);
                    updated += 1;
                }
                None => {
                    if crate::editor::files::write_file(&path, text.as_bytes()).is_ok() {
                        updated += 1;
                    }
                }
            }
        }
        if updated + kept == 0 {
            return;
        }
        let msg = if kept > 0 {
            format!(
                "Updated imports in {updated} file(s); {kept} open file(s) with unsaved edits were \
                 left as they are"
            )
        } else {
            format!("Updated imports in {updated} file(s)")
        };
        self.notify(msg, kept > 0);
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
