//! The UI thread's side: answering a request from the open editors, saving, tabs and
//! notifications.

use std::path::Path;
use std::time::Instant;

use anyhow::{Result, bail};
use eframe::egui;
use serde_json::{Value, json};
use tiny_git::DiffKind;
use tiny_notify::{Level, Notification, Source};

use super::bridge::shown;
use super::{Call, Request};
use crate::app::{Action, App, Selected, Tab};
use crate::shell::notify_view::NeverChoices;

/// Answers a request on the UI thread. One the connection gave up on is dropped unanswered.
pub(crate) fn handle(app: &mut App, request: Request) {
    if !request.ticket.take() {
        return;
    }
    // A send fails only when the connection is gone; then nobody needs the answer.
    match request.call {
        Call::Text { relative, reply } => {
            let full = app.root.join(relative);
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
                        let relative =
                            crate::editor::fileops::relative_to(&app.root, &editor.path)?;
                        Some((relative.to_owned(), editor.text.clone()))
                    }
                    _ => None,
                })
                .collect();
            let _ = reply.send(unsaved);
        }
        Call::Edit {
            relative,
            edit,
            reply,
        } => {
            let full = app.root.join(&relative);
            let result = editor_at(app, &full).map(|index| {
                let Tab::Editor(editor) = &app.tabs[index] else {
                    unreachable!("editor_at returns editor tabs")
                };
                let text = edit.apply(&editor.text)?;
                replace_and_save(app, index, &relative, text)
            });
            let _ = reply.send(result);
        }
        Call::Write {
            relative,
            content,
            reply,
        } => {
            let full = app.root.join(&relative);
            let result =
                editor_at(app, &full).map(|index| replace_and_save(app, index, &relative, content));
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
        Call::Open {
            relative,
            line,
            diff,
            reply,
        } => {
            let _ = reply.send(open(app, &relative, line, diff));
        }
        Call::Notify {
            notice,
            client,
            posted,
            answer,
        } => {
            let key = format!("agent.{}", app.agent.next);
            app.agent.next += 1;
            // Sticky: a question waits for its answer.
            let mut notification =
                Notification::new(&key, notice.title, Level::Info, Source::Agent(client)).sticky();
            notification.body = notice.body;
            for button in notice.buttons {
                notification = notification.button(button.id, button.label, true);
            }
            // Agent notifications have no "Don't ask again", so no store is asked.
            app.notifications
                .center
                .post(notification, &NeverChoices(None));
            app.agent.waiting.insert(key, answer);
            let _ = posted.send(());
        }
        Call::PluginTool(call) => app.start_agent_plugin_tool(call),
        Call::Record(event) => app.agent.activity.record(event),
    }
}

/// The tab of the editor holding `full`.
fn editor_at(app: &App, full: &Path) -> Option<usize> {
    app.tabs
        .iter()
        .position(|tab| matches!(tab, Tab::Editor(editor) if editor.path == full))
}

/// Puts `text` in the editor of tab `index` as one undo step and saves it. The user's unsaved
/// edits in it are saved too, and a notice says so.
fn replace_and_save(app: &mut App, index: usize, relative: &Path, text: String) -> Result<String> {
    let Some(Tab::Editor(editor)) = app.tabs.get_mut(index) else {
        bail!("the tab of {} closed", shown(relative));
    };
    if editor.disk_changed {
        bail!(
            "{} changed on disk under the user's unsaved edits; nothing was changed. Ask the user to \
             choose between them in the window, then try again",
            shown(relative)
        );
    }
    let had_unsaved = editor.dirty;
    editor.text = text;
    editor.changed(Instant::now());
    if !app.save_tab(index, false) {
        bail!(
            "the change is in the open tab of {}, which could not be saved (the window says why); \
             the tab keeps it unsaved",
            shown(relative)
        );
    }
    if !had_unsaved {
        return Ok(String::new());
    }
    app.notify(
        format!(
            "An agent changed {}; your unsaved edits in it were saved with the change",
            shown(relative)
        ),
        false,
    );
    Ok("The tab's unsaved edits were saved with it.".to_owned())
}

/// What the user sees: root, tabs, the tab on show, the selected change, restricted mode.
fn context(app: &App) -> Value {
    let relative = |path: &Path| crate::editor::fileops::relative_to(&app.root, path).map(shown);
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
                Tab::Output { .. } => ("output", false),
                Tab::Welcome => ("welcome", false),
            };
            json!({ "kind": kind, "path": tab.path().and_then(relative), "unsaved": unsaved })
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
    json!({
        "root": shown(&app.root),
        "tabs": tabs,
        "activeTab": (app.active_tab < app.tabs.len()).then_some(app.active_tab),
        "selectedChange": app.selected.as_ref().map(|selected| json!({
            "path": shown(&selected.change.path),
            "staged": matches!(selected.kind, DiffKind::Staged),
        })),
        "restricted": app.restricted,
        "plugins": plugins,
    })
}

/// Whether the user is typing: some widget or the terminal has the keyboard.
fn typing(app: &App) -> bool {
    app.terminal_focused || app.ctx.memory(egui::Memory::focused).is_some()
}

/// Shows a file as text, or its diff, without taking the keyboard.
fn open(app: &mut App, relative: &Path, line: Option<usize>, diff: bool) -> Result<String> {
    let name = shown(relative);
    if diff {
        if app.repo.is_none() {
            bail!("the open folder is not a git repository; open {name} without `diff`");
        }
        let Some((kind, change)) =
            [DiffKind::Unstaged, DiffKind::Staged]
                .into_iter()
                .find_map(|kind| {
                    app.status
                        .find(relative, kind)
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
    let full = app.root.join(relative);
    let line = line.map(|line| u32::try_from(line).unwrap_or(u32::MAX));
    if typing(app) {
        app.open_text(&full, line, false);
        app.notify(format!("An agent opened {name} in a tab"), false);
        return Ok("The user is typing, so it opened in a background tab.".to_owned());
    }
    app.open_text(&full, line, true);
    Ok(String::new())
}
