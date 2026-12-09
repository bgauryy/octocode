//! The UI thread's side: answering a request from the open editors, saving, tabs,
//! diagnostics, headless `LSP`, and notifications on the `Active` workspace.

use std::path::Path;
use std::time::Instant;

use anyhow::{Result, bail};
use eframe::egui;
use serde_json::{Value, json};
use tiny_core::agent::window::{check_revision, file_revision};
use tiny_core::git::DiffKind;
use tiny_core::notify::{Level, Notification, Source};

use super::bridge::shown;
use super::{Call, Request};
use crate::app::{Action, App, Selected, Tab};
use crate::shell::notify_view::NeverChoices;

/// Answers a request on the UI thread. One the connection gave up on is dropped unanswered.
pub(crate) fn handle(app: &mut App, request: Request) {
    if !request.ticket.take() {
        return;
    }
    match request.call {
        // Both depend on the installed plugins, which the CLI may just have changed.
        call @ (Call::Context { .. } | Call::PluginTool(_)) => app.after_plugin_rescan(call),
        call => handle_call(app, call),
    }
}

/// Answers a call whose request was taken.
pub(crate) fn handle_call(app: &mut App, call: Call) {
    match call {
        Call::Text { full, reply } => {
            let text = editor_at(app, &full).and_then(|index| match &app.tabs[index] {
                Tab::Editor(editor) => Some((editor.text.clone(), editor.dirty)),
                _ => None,
            });
            let _ = reply.send(text);
        }
        Call::Unsaved { reply } => {
            let unsaved = app
                .tabs
                .iter()
                .filter_map(|tab| match tab {
                    Tab::Editor(editor) if editor.dirty => {
                        Some((editor.path.clone(), editor.text.clone()))
                    }
                    _ => None,
                })
                .collect();
            let _ = reply.send(unsaved);
        }
        Call::Edit {
            full,
            shown: label,
            edit,
            reply,
        } => {
            let result = editor_at(app, &full).map(|index| {
                let Tab::Editor(editor) = &app.tabs[index] else {
                    unreachable!("editor_at returns editor tabs")
                };
                let cur_rev = file_revision(editor.text.as_bytes());
                check_revision(&cur_rev, edit.expected_revision.as_deref(), &label)?;
                let text = edit.apply(&editor.text)?;
                replace_and_save(app, index, &label, text)
            });
            let _ = reply.send(result);
        }
        Call::Write {
            full,
            shown: label,
            content,
            expected_revision,
            reply,
        } => {
            let result = editor_at(app, &full).map(|index| {
                let Tab::Editor(editor) = &app.tabs[index] else {
                    unreachable!("editor_at returns editor tabs")
                };
                let cur_rev = file_revision(editor.text.as_bytes());
                if editor.dirty && expected_revision.as_deref() != Some(cur_rev.as_str()) {
                    bail!(
                        "refusing to overwrite unsaved user edits in `{label}` without matching `expectedRevision` (`{cur_rev}`). Read `{label}` first or use `edit`"
                    );
                }
                check_revision(&cur_rev, expected_revision.as_deref(), &label)?;
                replace_and_save(app, index, &label, content)
            });
            let _ = reply.send(result);
        }
        Call::Wrote { created } => {
            if created {
                app.files_changed();
            }
        }
        Call::Context { reply } => {
            let _ = reply.send(context(app));
        }
        Call::Diagnostics { query, reply } => {
            let _ = reply.send(app.answer_agent_diagnostics(&query));
        }
        Call::Lsp { query, reply } => {
            let _ = reply.send(app.prepare_agent_lsp(&query));
        }
        Call::Open {
            full,
            shown: label,
            line,
            diff,
            reply,
        } => {
            let _ = reply.send(open(app, &full, &label, line, diff));
        }
        Call::Notify {
            notice,
            client,
            posted,
            answer,
        } => post_agent_notice(app, notice, client, &posted, answer),
        Call::WithdrawNotice(key) => {
            app.notifications.center.dismiss(&key);
            app.agent.answered(&key, None);
        }
        Call::PluginTool(call) => app.start_agent_plugin_tool(call),
        Call::Record(event) => app.agent.activity.record(event),
    }
}

fn post_agent_notice(
    app: &mut App,
    notice: tiny_core::agent::window::Notice,
    client: String,
    posted: &std::sync::mpsc::Sender<String>,
    answer: std::sync::mpsc::Sender<Option<String>>,
) {
    let key = format!("agent.{}", app.agent.next);
    app.agent.next += 1;
    let mut notification =
        Notification::new(&key, notice.title, Level::Info, Source::Agent(client)).sticky();
    notification.body = notice.body;
    for button in notice.buttons {
        notification = notification.button(button.id, button.label, true);
    }
    app.notifications
        .center
        .post(notification, &NeverChoices(None));
    app.agent.waiting.insert(key.clone(), answer);
    let _ = posted.send(key);
}

fn editor_at(app: &App, full: &Path) -> Option<usize> {
    crate::app::editor_index(&app.tabs, full)
}

/// Puts `text` in the editor of tab `index` as one undo step, snapshots the pre-edit buffer
/// to Timeline off-thread, enforces [`crate::editor::files::MAX_EDITOR_BYTES`], and saves it.
fn replace_and_save(app: &mut App, index: usize, label: &str, text: String) -> Result<String> {
    if text.len() as u64 > crate::editor::files::MAX_EDITOR_BYTES {
        bail!(
            "`{label}` would grow to {} bytes, exceeding the 16 MiB open-editor tab limit",
            text.len()
        );
    }
    let Some(Tab::Editor(editor)) = app.tabs.get_mut(index) else {
        bail!("the tab of {label} closed");
    };
    if editor.disk_changed {
        bail!(
            "{label} changed on disk under the user's unsaved edits; nothing was changed. Ask the user to \
             choose between them in the window, then try again"
        );
    }
    let had_unsaved = editor.dirty;
    if editor.text.len() <= crate::editor::timeline::MAX_SNAPSHOT_BYTES {
        crate::editor::timeline::record_local_save_async(
            app.home.clone(),
            editor.path.clone(),
            editor.text.clone(),
        );
    }
    let next_rev = file_revision(text.as_bytes());
    editor.text = text;
    editor.changed(Instant::now());
    if !app.save_tab(index, false) {
        bail!(
            "the change is in the open tab of {label}, which could not be saved (the window says why); \
             the tab keeps it unsaved"
        );
    }
    if !had_unsaved {
        return Ok(format!("revision={next_rev}"));
    }
    app.notify(
        format!("An agent changed {label}; your unsaved edits in it were saved with the change"),
        false,
    );
    Ok(format!(
        "The tab's unsaved edits were saved with it (revision={next_rev})."
    ))
}

fn context(app: &App) -> Value {
    let roots = app.agent.roots_snapshot();
    let tabs: Vec<Value> = app
        .tabs
        .iter()
        .map(|tab| {
            let (kind, unsaved) = match tab {
                Tab::Editor(editor) => ("editor", editor.dirty),
                Tab::Viewer(_) => ("viewer", false),
                Tab::Web(_) => ("web", false),
                Tab::Diff => ("diff", false),
                Tab::Commit(_) => ("commit", false),
                Tab::MultiReview(_) => ("review", false),
                Tab::Output { .. } => ("output", false),
                Tab::Chat => ("chat", false),
                Tab::Settings(_) => ("settings", false),
                Tab::Welcome => ("welcome", false),
            };
            let rel = tab.path().and_then(|p| {
                roots
                    .relative_shown(p)
                    .or_else(|| crate::editor::fileops::relative_to(&app.root, p).map(shown))
            });
            json!({ "kind": kind, "path": rel, "unsaved": unsaved })
        })
        .collect();
    let plugins: Vec<Value> = app
        .plugins
        .iter()
        .filter(|p| p.is_enabled())
        .filter_map(|p| {
            let ctx = p.manifest.agent.context.as_ref()?;
            Some(json!({
                "id": p.id,
                "name": p.name(),
                "summary": ctx.summary,
            }))
        })
        .collect();
    let root_entries: Vec<Value> = roots
        .entries
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "path": shown(&e.path),
                "restricted": e.restricted,
            })
        })
        .collect();
    let terminals: Vec<Value> = app
        .terminals
        .iter()
        .enumerate()
        .map(|(idx, tab)| {
            let (prog_status, last_exit, shell_phase) = tab.terminal.program_status_snapshot();
            let cwd_rel = roots
                .relative_shown(tab.terminal.cwd())
                .unwrap_or_else(|| shown(tab.terminal.cwd()));
            json!({
                "id": tab.id,
                "active": idx == app.active_terminal,
                "title": tab.terminal.smart_title(tab.custom_title.as_deref(), &tab.title),
                "cwd": cwd_rel,
                "exited": tab.terminal.exited(),
                "foregroundProcess": tab.terminal.foreground_process(),
                "shellState": shell_phase,
                "lastExitCode": last_exit,
                "programStatus": prog_status.map(|r| r.to_json()),
            })
        })
        .collect();
    let tasks: Vec<Value> = crate::app::tasks_runner::discover_tasks(&app.root, &app.config.tasks)
        .into_iter()
        .map(|t| json!({"name": t.name, "command": t.command, "source": t.source, "isTest": t.is_test}))
        .collect();
    json!({
        "root": shown(&app.root),
        "roots": root_entries,
        "tabs": tabs,
        "activeTab": (app.active_tab < app.tabs.len()).then_some(app.active_tab),
        "selectedChange": app.selected.as_ref().map(|selected| json!({
            "path": shown(&selected.change.path),
            "staged": matches!(selected.kind, DiffKind::Staged),
        })),
        "restricted": app.restricted,
        "plugins": plugins,
        "tasks": tasks,
        "leases": active_leases_json(app, &roots),
        "terminals": terminals,
    })
}

fn active_leases_json(app: &App, roots: &tiny_core::bridge::roots::WorkspaceRoots) -> Vec<Value> {
    app.agent
        .changesets
        .active_leases()
        .into_iter()
        .map(|(full, owner, secs)| {
            let rel = roots
                .relative_shown(&full)
                .or_else(|| crate::editor::fileops::relative_to(&app.root, &full).map(shown))
                .unwrap_or_else(|| shown(&full));
            json!({"path": rel, "owner": owner, "expiresInSecs": secs})
        })
        .collect()
}

fn typing(app: &App) -> bool {
    app.terminal_focused || app.ctx.memory(egui::Memory::focused).is_some()
}

fn open(app: &mut App, full: &Path, name: &str, line: Option<usize>, diff: bool) -> Result<String> {
    if diff {
        if app.repo.is_none() {
            bail!("the open folder is not a git repository; open {name} without `diff`");
        }
        let rel = crate::editor::fileops::relative_to(&app.root, full).unwrap_or(Path::new(name));
        let Some((kind, change)) =
            [DiffKind::Unstaged, DiffKind::Staged]
                .into_iter()
                .find_map(|kind| {
                    app.status
                        .find(rel, kind)
                        .map(|change| (kind, change.clone()))
                })
        else {
            bail!("{name} has no change to show; open it without `diff`");
        };
        if typing(app) {
            app.notify(
                format!("An agent asks you to look at the diff of {name}"),
                false,
            );
            return Ok(
                "The user is typing, so the diff was not brought forward; a notice in the window \
                 names it."
                    .to_owned(),
            );
        }
        app.actions.push(Action::Select(Selected { change, kind }));
        return Ok(String::new());
    }
    let line = line.map(|line| u32::try_from(line).unwrap_or(u32::MAX));
    if typing(app) {
        app.open_text(full, line, false);
        app.notify(format!("An agent opened {name} in a tab"), false);
        return Ok("The user is typing, so it opened in a background tab.".to_owned());
    }
    app.open_text(full, line, true);
    Ok(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_tab_agent_write_rejects_over_16_mib_without_mutating_buffer() {
        let home = tempfile::TempDir::new().unwrap();
        let ws = tempfile::TempDir::new().unwrap();
        let file = ws.path().join("lib.rs");
        std::fs::write(&file, "pub fn ok() {}\n").unwrap();

        let mut app = App::for_test(home.path().to_path_buf(), ws.path().to_path_buf(), true);
        app.open_text(&file, None, true);
        super::super::revert::tests::pump_until(&mut app, |a| !a.tabs.is_empty());
        assert_eq!(app.tabs.len(), 1);

        let oversized =
            "x".repeat(usize::try_from(crate::editor::files::MAX_EDITOR_BYTES).unwrap() + 1);
        let (reply, rx) = std::sync::mpsc::channel();
        handle_call(
            &mut app,
            Call::Write {
                full: file.clone(),
                shown: "lib.rs".into(),
                content: oversized,
                expected_revision: None,
                reply,
            },
        );
        let err = rx
            .recv()
            .unwrap()
            .expect("matched open tab")
            .unwrap_err()
            .to_string();
        assert!(err.contains("16 MiB"), "unexpected error: {err}");
        let Tab::Editor(ed) = &app.tabs[0] else {
            panic!("expected editor tab");
        };
        assert_eq!(ed.text, "pub fn ok() {}\n");
        assert!(!ed.dirty);
    }
}
