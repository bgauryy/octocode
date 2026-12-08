use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tiny_plugin::{ViewItem, ViewNode};

use super::{
    Guest, JobTicket, PluginWorker, Rejection, ToolFailure, WORKER_QUEUE_CAPACITY, WorkerJob,
    WorkerReply, await_tool,
};
use crate::app::Msg;

/// An upper bound for things that happen at once; a test never waits this long when it passes.
const LONG: Duration = Duration::from_secs(10);

/// A guest that reports every call as it starts and blocks on `hold` commands and tools until
/// the test releases it.
struct Scripted {
    seen: Sender<String>,
    release: Receiver<()>,
}

impl Scripted {
    fn note(&self, call: String) {
        let _ = self.seen.send(call);
    }
}

impl Guest for Scripted {
    fn run(&mut self, command: &str, _context: &str) -> Result<String> {
        self.note(format!("run {command}"));
        match command {
            "hold" => {
                let _ = self.release.recv_timeout(LONG);
                Ok("held".to_owned())
            }
            "boom" => bail!("boom"),
            _ => Ok(command.to_owned()),
        }
    }

    fn run_on(&mut self, command: &str, context: &str, _: Option<&str>) -> Result<String> {
        self.run(command, context)
    }

    fn view(&mut self, id: &str) -> Result<Vec<ViewItem>> {
        self.note(format!("view {id}"));
        Ok(Vec::new())
    }

    fn view_nodes(&mut self, id: &str) -> Result<Vec<ViewNode>> {
        self.note(format!("nodes {id}"));
        Ok(Vec::new())
    }

    fn event(&mut self, kind: &str, payload_json: &str) -> Result<String> {
        self.note(format!("event {kind} {payload_json}"));
        Ok(String::new())
    }

    fn agent_tool(&mut self, tool_name: &str, _arguments: &Value) -> Result<String> {
        self.note(format!("tool {tool_name}"));
        if tool_name == "hold" {
            let _ = self.release.recv_timeout(LONG);
        }
        Ok("{\"done\":true}".to_owned())
    }

    fn notification(&mut self, key: &str, button: &str) -> Result<String> {
        self.note(format!("notice {key} {button}"));
        Ok(String::new())
    }
}

struct Rig {
    worker: PluginWorker,
    seen: Receiver<String>,
    release: Sender<()>,
    ui: Receiver<Msg>,
}

fn rig(generation: u64) -> Rig {
    let (seen_tx, seen) = channel();
    let (release, release_rx) = channel();
    let (ui_tx, ui) = channel();
    let guest = Scripted {
        seen: seen_tx,
        release: release_rx,
    };
    let worker = PluginWorker::spawn(
        "p".into(),
        generation,
        guest,
        ui_tx,
        crate::look::typeface::test_context(),
    );
    Rig {
        worker,
        seen,
        release,
        ui,
    }
}

fn command(name: &str) -> WorkerJob {
    WorkerJob::RunCommand {
        command: name.into(),
        context: String::new(),
        title: name.into(),
    }
}

fn tool(name: &str, ticket: &JobTicket) -> (WorkerJob, Receiver<Result<String>>) {
    let (reply, answer) = channel();
    let job = WorkerJob::AgentTool {
        tool_name: name.into(),
        arguments: json!({}),
        ticket: ticket.clone(),
        reply,
    };
    (job, answer)
}

impl Rig {
    /// Blocks the worker inside a `hold` command and returns once the guest is in it.
    fn hold(&self) {
        self.worker.send(command("hold")).unwrap();
        assert_eq!(self.seen.recv_timeout(LONG).unwrap(), "run hold");
    }

    /// The next command output the worker sends, with the generation it carries.
    fn next_output(&self) -> (u64, String) {
        loop {
            if let Msg::PluginWork {
                generation,
                reply: WorkerReply::Output { title, .. },
                ..
            } = self.ui.recv_timeout(LONG).expect("a reply")
            {
                return (generation, title);
            }
        }
    }
}

#[test]
fn a_full_queue_refuses_work_visibly_and_still_delivers_the_last_snapshot() {
    let rig = rig(7);
    rig.hold();
    let extra = 5;
    let results: Vec<_> = (0..WORKER_QUEUE_CAPACITY + extra)
        .map(|i| rig.worker.send(command(&format!("c{i}"))))
        .collect();
    let refused = results
        .iter()
        .filter(|r| **r == Err(Rejection::Busy))
        .count();
    assert_eq!(refused, extra, "exactly the jobs past capacity are refused");
    assert!(results[..WORKER_QUEUE_CAPACITY].iter().all(Result::is_ok));
    // Snapshots keep coming while the queue is full; their wake cannot enter it.
    for i in 0..100 {
        rig.worker
            .send_coalesced("editor:selection-changed", format!("{i}"));
    }
    let stats = rig.worker.stats();
    assert_eq!(stats.accepted, 1 + WORKER_QUEUE_CAPACITY as u64);
    assert_eq!(stats.rejected, extra as u64);

    // Input stops; the worker catches up.
    rig.release.send(()).unwrap();
    let mut outputs = Vec::new();
    for _ in 0..=WORKER_QUEUE_CAPACITY {
        let (generation, title) = rig.next_output();
        assert_eq!(generation, 7, "every reply carries the worker's generation");
        outputs.push(title);
    }
    assert_eq!(outputs[0], "hold");
    assert_eq!(outputs.last().map(String::as_str), Some("c63"));
    let events: Vec<String> = rig
        .seen
        .try_iter()
        .filter(|call| call.starts_with("event "))
        .collect();
    assert_eq!(
        events.last().map(String::as_str),
        Some("event editor:selection-changed 99"),
        "the newest snapshot arrives without further input: {events:?}"
    );
    assert!(events.len() <= 2, "snapshots coalesce: {events:?}");
    assert_eq!(
        rig.worker.stats().executed,
        1 + WORKER_QUEUE_CAPACITY as u64
    );
}

#[test]
fn view_refreshes_collapse_and_need_no_queue_slot() {
    let rig = rig(1);
    rig.hold();
    for _ in 0..WORKER_QUEUE_CAPACITY {
        rig.worker.send(command("fill")).unwrap();
    }
    for _ in 0..10 {
        rig.worker.refresh_view("panel".into(), true);
    }
    rig.release.send(()).unwrap();
    let mut nodes = 0;
    let mut outputs = 0;
    while outputs <= WORKER_QUEUE_CAPACITY {
        match rig.ui.recv_timeout(LONG).expect("a reply") {
            Msg::PluginWork {
                reply: WorkerReply::Nodes { view, .. },
                ..
            } => {
                assert_eq!(view, "panel");
                nodes += 1;
            }
            Msg::PluginWork {
                reply: WorkerReply::Output { .. },
                ..
            } => outputs += 1,
            _ => {}
        }
    }
    while let Ok(msg) = rig.ui.recv_timeout(Duration::from_millis(50)) {
        if matches!(
            msg,
            Msg::PluginWork {
                reply: WorkerReply::Nodes { .. },
                ..
            }
        ) {
            nodes += 1;
        }
    }
    assert_eq!(nodes, 1, "ten asks for one view render it once");
}

#[test]
fn a_tool_withdrawn_before_it_starts_never_runs() {
    let rig = rig(1);
    rig.hold();
    let ticket = JobTicket::default();
    let (job, answer) = tool("write", &ticket);
    rig.worker.send(job).unwrap();
    let err = await_tool(&answer, &ticket, Duration::from_millis(20)).unwrap_err();
    assert_eq!(
        err.downcast_ref::<ToolFailure>(),
        Some(&ToolFailure::NotStarted {
            waited: Duration::from_millis(20)
        })
    );
    // Release the worker and let it pass the withdrawn job.
    rig.release.send(()).unwrap();
    rig.worker.send(command("after")).unwrap();
    while rig.next_output().1 != "after" {}
    let calls: Vec<String> = rig.seen.try_iter().collect();
    assert!(!calls.iter().any(|c| c.starts_with("tool ")), "{calls:?}");
    let stats = rig.worker.stats();
    assert_eq!(stats.abandoned, 1);
    assert_eq!(stats.executed, 2, "hold and after only");
}

#[test]
fn a_tool_that_overruns_after_starting_reports_an_unknown_outcome() {
    let rig = rig(1);
    let ticket = JobTicket::default();
    let (job, answer) = tool("hold", &ticket);
    rig.worker.send(job).unwrap();
    assert_eq!(rig.seen.recv_timeout(LONG).unwrap(), "tool hold");
    let err = await_tool(&answer, &ticket, Duration::from_millis(20)).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<ToolFailure>(),
        Some(ToolFailure::Unknown { .. })
    ));
    rig.release.send(()).unwrap();
}

#[test]
fn a_stopped_worker_runs_nothing_more_and_says_so() {
    let rig = rig(1);
    rig.hold();
    let ticket = JobTicket::default();
    let (job, answer) = tool("write", &ticket);
    rig.worker.send(job).unwrap();
    rig.worker.stop();
    rig.release.send(()).unwrap();
    let err = await_tool(&answer, &ticket, LONG).unwrap_err();
    assert_eq!(
        err.downcast_ref::<ToolFailure>(),
        Some(&ToolFailure::Stopped { started: false })
    );
    assert_eq!(rig.worker.send(command("late")), Err(Rejection::Stopped));
    let calls: Vec<String> = rig.seen.try_iter().collect();
    assert!(!calls.iter().any(|c| c.starts_with("tool ")), "{calls:?}");
}

#[test]
fn every_tool_failure_reads_differently() {
    let waited = Duration::from_secs(15);
    let texts: Vec<String> = [
        ToolFailure::Busy,
        ToolFailure::NotStarted { waited },
        ToolFailure::Unknown { waited },
        ToolFailure::Stopped { started: false },
        ToolFailure::Stopped { started: true },
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    for (i, a) in texts.iter().enumerate() {
        for b in &texts[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(ToolFailure::from(Rejection::Busy), ToolFailure::Busy);
}

#[test]
fn repeated_guest_errors_fault_the_worker_and_empty_drains_do_not_reset_the_count() {
    let rig = rig(3);
    for _ in 0..5 {
        rig.worker.send(command("boom")).unwrap();
    }
    loop {
        if let Msg::PluginWork {
            generation,
            reply: WorkerReply::Faulted(error),
            ..
        } = rig.ui.recv_timeout(LONG).expect("a reply")
        {
            assert_eq!(generation, 3);
            assert!(error.contains("boom"), "{error}");
            break;
        }
    }
}
