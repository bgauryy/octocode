//! Findings: the first MCP use had its own activation path, and queue pressure lost work
//! silently.

use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::json;

use super::super::super::msg::Msg;
use super::rig;
use crate::host::worker::{JobTicket, ToolFailure, WORKER_QUEUE_CAPACITY, WorkerReply};

#[test]
fn a_command_a_tool_call_and_startup_together_share_one_activation() {
    let mut rig = rig(&[("plugin-radar", "radar")]);
    rig.grant_without_starting("radar");
    let index = rig.index("radar");

    rig.app
        .run_plugin(index, "radar.scan".into(), "Radar scan".into());
    let ticket = JobTicket::default();
    let (reply, answer) = channel();
    rig.app
        .queue_agent_tool("radar", "scan_markers", json!({}), ticket.clone(), reply)
        .expect("the call is accepted");
    rig.app.activate_startup_plugins();

    let radar = rig.plugin("radar");
    assert!(radar.activating, "one activation is in flight");
    assert!(radar.worker.is_none(), "no worker is made on the UI thread");
    assert_eq!(
        radar.pending.len(),
        2,
        "the command and the call wait for it"
    );

    let activated = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.apply(activated);
    let generation = rig.plugin("radar").generation;
    assert!(rig.plugin("radar").worker.is_some());

    let output = rig.wait_for(|msg| {
        matches!(
            msg,
            Msg::PluginWork {
                reply: WorkerReply::Output { .. },
                ..
            }
        )
    });
    assert!(
        matches!(&output, Msg::PluginWork { generation: g, .. } if *g == generation),
        "the command ran on the one instance"
    );
    rig.apply(output);
    // The command was queued first; the window keeps answering host calls while the tool runs.
    let tool = rig.answer_of(&answer);
    assert!(ticket.started(), "the call ran");
    if let Err(err) = &tool {
        assert!(
            err.downcast_ref::<ToolFailure>().is_none(),
            "the call ran: {err:#}"
        );
    }
    rig.settle(Duration::from_millis(200));
    assert_eq!(rig.activations, 1, "one guest instance");
    let stats = rig
        .plugin("radar")
        .worker
        .as_ref()
        .map(crate::host::worker::PluginWorker::stats);
    assert!(
        stats.is_some_and(|s| s.executed >= 2 && s.rejected == 0),
        "{stats:?}"
    );
}

#[test]
fn work_past_capacity_before_activation_is_refused_visibly_and_the_rest_runs() {
    let mut rig = rig(&[("plugin-radar", "radar")]);
    rig.grant_without_starting("radar");
    let index = rig.index("radar");
    let extra = 3;
    for i in 0..WORKER_QUEUE_CAPACITY + extra {
        rig.app
            .run_plugin(index, "radar.scan".into(), format!("scan {i}"));
    }
    let radar = rig.plugin("radar");
    assert_eq!(radar.pending.len(), WORKER_QUEUE_CAPACITY);
    assert_eq!(radar.rejected, extra as u64);
    assert!(rig.noticed("did not run"), "the refusal is shown");

    // A tool call past capacity is refused with a busy answer, not a timeout.
    let (reply, _answer) = channel();
    let err = rig
        .app
        .queue_agent_tool(
            "radar",
            "scan_markers",
            json!({}),
            JobTicket::default(),
            reply,
        )
        .unwrap_err();
    assert_eq!(err.downcast_ref::<ToolFailure>(), Some(&ToolFailure::Busy));

    let activated = rig.wait_for(|msg| matches!(msg, Msg::PluginActivated { .. }));
    rig.apply(activated);
    let mut outputs = 0;
    while outputs < WORKER_QUEUE_CAPACITY {
        let output = rig.wait_for(|msg| {
            matches!(
                msg,
                Msg::PluginWork {
                    reply: WorkerReply::Output { .. },
                    ..
                }
            )
        });
        rig.apply(output);
        outputs += 1;
    }
    let stats = rig
        .plugin("radar")
        .worker
        .as_ref()
        .map(crate::host::worker::PluginWorker::stats);
    assert!(
        stats.is_some_and(|s| s.accepted == WORKER_QUEUE_CAPACITY as u64 && s.rejected == 0),
        "{stats:?}"
    );
}

#[test]
fn non_read_only_agent_tool_is_blocked_in_restricted_workspace() {
    let mut rig = rig(&[("plugin-radar", "radar"), ("plugin-workbench", "workbench")]);
    rig.grant_without_starting("radar");
    rig.grant_without_starting("workbench");
    rig.app.restricted = true;

    // `plugin-workbench` declares a mutating (`read_only = false`) MCP tool (`apply_patch` / `upsert_note`).
    let mutating_tool = rig
        .plugin("workbench")
        .manifest
        .agent
        .tool
        .iter()
        .find(|t| !t.read_only)
        .expect("workbench has a non-read_only tool")
        .name
        .clone();
    let (reply, _answer) = channel();
    let err = rig
        .app
        .queue_agent_tool(
            "workbench",
            &mutating_tool,
            json!({}),
            JobTicket::default(),
            reply,
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("restricted_workspace"),
        "expected restricted_workspace rejection for mutating tool, got: {err}"
    );

    // Meanwhile a `read_only = true` tool (`radar` `scan_markers`) remains allowed.
    let (ro_reply, _ro_answer) = channel();
    rig.app
        .queue_agent_tool(
            "radar",
            "scan_markers",
            json!({}),
            JobTicket::default(),
            ro_reply,
        )
        .expect("read_only tool remains allowed in restricted workspace");
}

#[test]
fn wasm_eval_base64_decoder_rejects_oversized_input_before_allocating_unbounded() {
    let oversized = "AAAA".repeat((tiny_core::plugin::MAX_EVAL_WASM_BYTES / 3) + 16);
    let err = crate::agent::lsp_tools::decode_base64(&oversized)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("exceeds"),
        "expected byte-cap rejection, got: {err}"
    );
}
