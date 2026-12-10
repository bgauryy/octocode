//! Real subprocess/pipe transport with a deterministic adapter, not a live debugpy claim.
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tiny_lsp::dap::controller::Debugger;

struct Flow {
    debugger: Debugger,
    events: mpsc::Receiver<()>,
    _scratch: tempfile::TempDir,
}
impl Flow {
    fn start(options: &str, attach: bool, trusted: bool) -> Self {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-behavior");
        std::fs::create_dir_all(&base).expect("create debugger fixture directory");
        let scratch = tempfile::tempdir_in(base).expect("isolated debugger fixture");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/dap/fixture.py");
        let mut debugger = Debugger::default();
        debugger.command = format!("python3 '{}' {options}", fixture.display());
        debugger.arguments = "{}".into();
        debugger.attach = attach;
        debugger
            .breakpoints
            .insert(scratch.path().join("main.py"), [2].into());
        let (send, events) = mpsc::channel();
        debugger.start(
            scratch.path().into(),
            trusted,
            Arc::new(move || {
                let _ = send.send(());
            }),
        );
        Self {
            debugger,
            events,
            _scratch: scratch,
        }
    }
    #[expect(
        clippy::panic,
        reason = "integration test reports the failed adapter state"
    )]
    fn until(&mut self, predicate: impl Fn(&Debugger) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.debugger.poll();
            if predicate(&self.debugger) {
                break;
            }
            self.events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("{error}: {}", self.debugger.status));
        }
    }
}

#[test]
fn launch_and_attach_configure_breakpoints_inspect_step_and_disconnect() {
    for attach in [false, true] {
        for options in ["", "--no-config-done"] {
            let mut flow = Flow::start(options, attach, true);
            flow.until(|d| !d.variables.is_empty());
            assert_eq!(flow.debugger.variables[0]["value"], "42");
            assert!(
                flow.debugger
                    .verified
                    .values()
                    .any(|b| b.iter().any(|b| b["verified"] == true))
            );
            assert!(flow.debugger.can_resume());
            let epoch = flow.debugger.epoch;
            flow.debugger.resume("next");
            assert!(
                !flow.debugger.can_resume(),
                "double step must be blocked while pending"
            );
            flow.until(|d| d.epoch > epoch && !d.variables.is_empty());
            assert_eq!(flow.debugger.frames[0]["name"], "main");
            flow.debugger.stop();
            flow.until(|d| d.session.is_none());
            assert!(!flow.debugger.can_resume());
        }
    }
}

#[test]
fn rejected_step_preserves_paused_inspection_and_allows_retry() {
    let mut flow = Flow::start("--reject-step", false, true);
    flow.until(|d| !d.variables.is_empty());
    let frames = flow.debugger.frames.clone();
    let variables = flow.debugger.variables.clone();
    flow.debugger.resume("next");
    flow.until(|d| d.status.contains("Step refused"));
    assert_eq!(flow.debugger.frames, frames);
    assert_eq!(flow.debugger.variables, variables);
    assert!(flow.debugger.can_resume());
    flow.debugger.stop();
    flow.until(|d| d.session.is_none());
}

#[test]
fn restricted_workspace_cannot_start_adapter_or_gain_debug_controls() {
    let flow = Flow::start("", false, false);
    assert!(flow.debugger.session.is_none());
    assert!(!flow.debugger.can_resume());
    assert!(flow.debugger.status.contains("restricted"));
}
