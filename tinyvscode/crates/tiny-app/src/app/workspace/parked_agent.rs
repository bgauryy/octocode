//! `MCP` request handler for `Warm` ([`ParkedWorkspace`]) slots, ensuring background agents
//! read unsaved buffers, enforce `expectedRevision` / dirty-tab guards, and query warm `LSP`
//! diagnostics without `3 s` timeouts while the user works in another workspace.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Instant;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tiny_core::agent::window::{check_revision, file_revision};
use tiny_core::git::DiffKind;
use tiny_core::notify::{Level, Notification, Source};

use super::ParkedWorkspace;
use crate::agent::roots::WorkspaceRoots;
use crate::agent::{Call, Request};
use crate::app::Tab;
use crate::app::server_worker::LspJob;
use crate::host::worker::ToolCall;
use crate::shell::notify_view::{NeverChoices, Notifications};
use crate::shell::watch::Poke;

pub(super) struct ParkedAgentEnv<'a> {
    pub home: &'a Path,
    pub config_lsp: &'a BTreeMap<String, String>,
    pub catalog: &'a tiny_core::lsp::catalog::Catalog,
    pub notifications: &'a mut Notifications,
    pub active_waiting: &'a mut HashMap<String, Sender<Option<String>>>,
    pub next_notify_seq: &'a mut u64,
    pub notices: &'a mut Vec<String>,
    pub deferred_plugin_tools: &'a mut Vec<ToolCall>,
}

pub(super) fn handle_parked(
    env: &mut ParkedAgentEnv<'_>,
    parked: &mut ParkedWorkspace,
    request: Request,
) {
    if !request.ticket.take() {
        return;
    }
    let roots = parked.agent.roots_snapshot();
    match request.call {
        Call::Text { full, reply } => {
            let text = parked_editor_at(parked, &full).and_then(|idx| match &parked.tabs[idx] {
                Tab::Editor(ed) => Some((ed.text.clone(), ed.dirty)),
                _ => None,
            });
            let _ = reply.send(text);
        }
        Call::Unsaved { reply } => {
            let unsaved = parked
                .tabs
                .iter()
                .filter_map(|tab| match tab {
                    Tab::Editor(ed) if ed.dirty => Some((ed.path.clone(), ed.text.clone())),
                    _ => None,
                })
                .collect();
            let _ = reply.send(unsaved);
        }
        Call::Edit {
            full,
            shown,
            edit,
            reply,
        } => {
            let _ = reply.send(parked_edit_tab(env, parked, &full, &shown, &edit));
        }
        Call::Write {
            full,
            shown,
            content,
            expected_revision,
            reply,
        } => {
            let _ = reply.send(parked_write_tab(
                env,
                parked,
                &full,
                &shown,
                content,
                expected_revision.as_deref(),
            ));
        }
        Call::Wrote { created } => {
            parked.tree_stale |= created;
            if let Some(poller) = &parked.poller {
                let _ = poller.send(Poke::Now);
            }
        }
        Call::Context { reply } => {
            let _ = reply.send(parked_context(parked, &roots));
        }
        Call::Diagnostics { query, reply } => {
            let _ = reply.send(parked.answer_agent_diagnostics(
                &roots,
                env.catalog,
                env.config_lsp,
                &query,
            ));
        }
        Call::Debug { reply, .. } => {
            let _ = reply.send(Err(anyhow::anyhow!(
                "Activate this workspace before debugging"
            )));
        }
        Call::Lsp { query, reply } => {
            let _ =
                reply.send(parked.prepare_agent_lsp(&roots, env.catalog, env.config_lsp, &query));
        }
        Call::Open { shown, reply, .. } => {
            env.notices.push(format!(
                "[{}] An agent asked to view {shown}",
                parked.spec.display_name()
            ));
            let _ = reply.send(Ok(
                "Workspace is parked in the background; posted a notice.".to_owned(),
            ));
        }
        Call::Notify {
            notice,
            client,
            posted,
            answer,
        } => post_parked_notice(env, parked, notice, client, &posted, answer),
        Call::WithdrawNotice(key) => {
            env.notifications.center.dismiss(&key);
            env.active_waiting.remove(&key);
        }
        Call::PluginTool(call) => env.deferred_plugin_tools.push(call),
        Call::Record(ev) => parked.agent.activity.record(ev),
    }
}

fn post_parked_notice(
    env: &mut ParkedAgentEnv<'_>,
    parked: &ParkedWorkspace,
    notice: tiny_core::agent::window::Notice,
    client: String,
    posted: &Sender<String>,
    answer: Sender<Option<String>>,
) {
    let key = format!("agent.{}", *env.next_notify_seq);
    *env.next_notify_seq += 1;
    let title = format!("[{}] {}", parked.spec.display_name(), notice.title);
    let mut notification =
        Notification::new(&key, title, Level::Info, Source::Agent(client)).sticky();
    notification.body = notice.body;
    for button in notice.buttons {
        notification = notification.button(button.id, button.label, true);
    }
    env.notifications
        .center
        .post(notification, &NeverChoices(None));
    env.active_waiting.insert(key.clone(), answer);
    let _ = posted.send(key);
}

fn parked_edit_tab(
    env: &mut ParkedAgentEnv<'_>,
    parked: &mut ParkedWorkspace,
    full: &Path,
    shown: &str,
    edit: &tiny_core::agent::window::Edit,
) -> Option<Result<String>> {
    parked_editor_at(parked, full).map(|idx| {
        let Tab::Editor(ed) = &parked.tabs[idx] else {
            unreachable!("parked_editor_at returns editor tabs")
        };
        let cur_rev = file_revision(ed.text.as_bytes());
        check_revision(&cur_rev, edit.expected_revision.as_deref(), shown)?;
        let next_text = edit.apply(&ed.text)?;
        replace_and_save_parked(env, parked, idx, shown, next_text)
    })
}

fn parked_write_tab(
    env: &mut ParkedAgentEnv<'_>,
    parked: &mut ParkedWorkspace,
    full: &Path,
    shown: &str,
    content: String,
    expected_revision: Option<&str>,
) -> Option<Result<String>> {
    parked_editor_at(parked, full).map(|idx| {
        let Tab::Editor(ed) = &parked.tabs[idx] else {
            unreachable!("parked_editor_at returns editor tabs")
        };
        let cur_rev = file_revision(ed.text.as_bytes());
        if ed.dirty && expected_revision != Some(cur_rev.as_str()) {
            bail!(
                "refusing to overwrite unsaved user edits in `{shown}` without matching `expectedRevision` (`{cur_rev}`). Read `{shown}` first or use `edit`"
            );
        }
        check_revision(&cur_rev, expected_revision, shown)?;
        replace_and_save_parked(env, parked, idx, shown, content)
    })
}

fn parked_editor_at(parked: &ParkedWorkspace, full: &Path) -> Option<usize> {
    crate::app::editor_index(&parked.tabs, full)
}

fn replace_and_save_parked(
    env: &mut ParkedAgentEnv<'_>,
    parked: &mut ParkedWorkspace,
    idx: usize,
    shown: &str,
    next_text: String,
) -> Result<String> {
    if next_text.len() as u64 > crate::editor::files::MAX_EDITOR_BYTES {
        bail!(
            "`{shown}` would grow to {} bytes, exceeding the 16 MiB open-editor tab limit",
            next_text.len()
        );
    }
    let Some(Tab::Editor(editor)) = parked.tabs.get_mut(idx) else {
        bail!("the tab of {shown} closed");
    };
    if editor.disk_changed {
        bail!("{shown} changed on disk under the user's unsaved edits; nothing was changed");
    }
    let had_unsaved = editor.dirty;
    let file_path = editor.path.clone();
    if editor.text.len() <= crate::editor::timeline::MAX_SNAPSHOT_BYTES {
        crate::editor::timeline::record_local_save_async(
            env.home.to_path_buf(),
            file_path.clone(),
            editor.text.clone(),
        );
    }
    let next_rev = file_revision(next_text.as_bytes());
    editor.text = next_text;
    editor.changed(Instant::now());
    editor.save(false)?;
    if editor.text.len() <= crate::editor::timeline::MAX_SNAPSHOT_BYTES {
        crate::editor::timeline::record_local_save_async(
            env.home.to_path_buf(),
            file_path.clone(),
            editor.text.clone(),
        );
    }

    if let Some(srv_id) = parked.lsp.documents.get(&file_path)
        && let Some(running) = parked.lsp.running.get(srv_id)
    {
        let sync_text = match &parked.tabs[idx] {
            Tab::Editor(ed) => ed.text.clone(),
            _ => String::new(),
        };
        running.jobs.push(LspJob::Sync {
            path: file_path,
            text: sync_text,
            saved: true,
        });
    }
    if let Some(poller) = &parked.poller {
        let _ = poller.send(Poke::Now);
    }
    if had_unsaved {
        env.notices.push(format!(
            "[{}] An agent changed {shown}; unsaved edits in it were saved with the change",
            parked.spec.display_name()
        ));
        Ok(format!(
            "The tab's unsaved edits were saved with it (revision={next_rev})."
        ))
    } else {
        Ok(format!("revision={next_rev}"))
    }
}

fn parked_context(parked: &ParkedWorkspace, roots: &WorkspaceRoots) -> Value {
    let tabs: Vec<Value> = parked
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
            let rel = tab.path().and_then(|p| roots.relative_shown(p));
            json!({ "kind": kind, "path": rel, "unsaved": unsaved })
        })
        .collect();
    let root_entries: Vec<Value> = roots
        .entries
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "path": e.path.to_string_lossy(),
                "restricted": e.restricted,
            })
        })
        .collect();
    let terminals: Vec<Value> = parked
        .terminals
        .iter()
        .enumerate()
        .map(|(idx, tab)| {
            let (prog_status, last_exit, shell_phase) = tab.terminal.program_status_snapshot();
            let cwd_rel = roots
                .relative_shown(tab.terminal.cwd())
                .unwrap_or_else(|| tab.terminal.cwd().to_string_lossy().into_owned());
            json!({
                "id": tab.id,
                "active": idx == parked.active_terminal,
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
    json!({
        "root": parked.root.to_string_lossy(),
        "roots": root_entries,
        "tabs": tabs,
        "activeTab": (parked.active_tab < parked.tabs.len()).then_some(parked.active_tab),
        "selectedChange": parked.selected.as_ref().map(|sel| json!({
            "path": sel.change.path.to_string_lossy(),
            "staged": matches!(sel.kind, DiffKind::Staged),
        })),
        "restricted": parked.restricted,
        "terminals": terminals,
        "warm": true,
    })
}
