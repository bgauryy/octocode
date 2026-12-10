//! Live bundled js-debug coverage; run explicitly with Node.js on PATH.
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tiny_lsp::dap::controller::Debugger;

struct Flow {
    debugger: Debugger,
    events: mpsc::Receiver<()>,
    _scratch: tempfile::TempDir,
}
impl Flow {
    fn start(typescript: bool) -> (Self, PathBuf, u32) {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-javascript");
        std::fs::create_dir_all(&base).expect("live adapter test fixture");
        let scratch = tempfile::Builder::new()
            .prefix("workspace-")
            .tempdir_in(base)
            .expect("live adapter test fixture");
        let root = scratch
            .path()
            .canonicalize()
            .expect("live adapter test fixture");
        let program = root.join("main.js");
        let mut javascript = "let count = 41;\ncount += 1;\nconsole.log(count);\n".to_owned();
        let (source, line) = if typescript {
            let source = root.join("main.ts");
            let text =
                "type Count = number;\nlet count: Count = 41;\ncount += 1;\nconsole.log(count);\n";
            std::fs::write(&source, text).expect("live adapter test fixture");
            // Generated lines 1..3 map to original lines 2..4; the type is erased.
            std::fs::write(
                root.join("main.js.map"),
                json!({
                    "version":3,"file":"main.js","sourceRoot":"",
                    "sources":["main.ts"],"sourcesContent":[text],"names":[],
                    "mappings":"AACA;AACA;AACA"
                })
                .to_string(),
            )
            .expect("live adapter test fixture");
            javascript.push_str("//# sourceMappingURL=main.js.map\n");
            (source, 3)
        } else {
            (program.clone(), 2)
        };
        std::fs::write(&program, javascript).expect("live adapter test fixture");
        // Require the mapped module: breakpoints must bind before its first execution.
        let launch = if typescript {
            let entry = root.join("entry.cjs");
            std::fs::write(&entry, "require('./main.js');\n").expect("live adapter test fixture");
            entry
        } else {
            program
        };
        let mut debugger = Debugger::default();
        debugger.arguments = json!({
            "type":"pwa-node","request":"launch","name":"Live JS/TS test",
            "program":launch,"cwd":root,"console":"internalConsole",
            "sourceMaps":true,"outFiles":[root.join("*.js")]
        })
        .to_string();
        debugger.breakpoints.insert(source.clone(), [line].into());
        let (send, events) = mpsc::channel();
        debugger.start(
            root,
            true,
            Arc::new(move || {
                let _ = send.send(());
            }),
        );
        (
            Self {
                debugger,
                events,
                _scratch: scratch,
            },
            source,
            line,
        )
    }
    #[expect(
        clippy::panic,
        reason = "live integration test reports the failed adapter state"
    )]
    fn until(&mut self, reason: &str, done: impl Fn(&Debugger) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.debugger.poll();
            if done(&self.debugger) {
                return;
            }
            assert!(
                reason == "all sessions stop" || self.debugger.session.is_some(),
                "{reason}: {}; output {:?}",
                self.debugger.status,
                self.debugger.output
            );
            self.events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| {
                    panic!(
                        "{reason}: {error}; {}; targets: {}",
                        self.debugger.status,
                        self.debugger.target_summaries()
                    )
                });
        }
    }
}

fn exercise(typescript: bool) {
    let (mut flow, source, line) = Flow::start(typescript);
    flow.until("breakpoint and locals", |d| {
        d.can_resume()
            && d.variables
                .iter()
                .any(|v| v["name"] == "count" && v["value"] == "41")
    });
    assert!(
        flow.debugger
            .target_summaries()
            .as_array()
            .expect("live adapter test fixture")
            .len()
            >= 2,
        "js-debug must have started a child target"
    );
    assert_eq!(flow.debugger.frames[0]["source"]["path"], json!(source));
    assert_eq!(flow.debugger.frames[0]["line"], line);
    assert!(
        flow.debugger.verified[&source]
            .iter()
            .any(|b| b["verified"] == true)
    );
    flow.debugger.resume("next");
    flow.until("step updates locals", |d| {
        d.can_resume()
            && d.variables
                .iter()
                .any(|v| v["name"] == "count" && v["value"] == "42")
    });
    assert_eq!(flow.debugger.frames[0]["source"]["path"], json!(source));
    assert_eq!(flow.debugger.frames[0]["line"], line + 1);
    flow.debugger.stop();
    flow.until("all sessions stop", |d| {
        d.target_summaries()
            .as_array()
            .expect("live adapter test fixture")
            .iter()
            .all(|t| t["active"] == false)
    });
}

#[test]
#[ignore = "requires Node.js on PATH; exercises bundled Microsoft adapter"]
fn javascript_child_session_breakpoint_locals_step_and_stop() {
    exercise(false);
}

#[test]
#[ignore = "requires Node.js on PATH; exercises bundled Microsoft adapter"]
fn typescript_source_map_breakpoint_locals_step_and_stop() {
    exercise(true);
}
