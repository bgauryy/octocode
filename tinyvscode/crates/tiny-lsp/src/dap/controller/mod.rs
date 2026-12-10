//! Workspace session tree: target inspection stays isolated; child sessions share root approval.
mod retirement;
mod target;
use crate::dap::Session;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};
pub use target::Target;

#[derive(Debug)]
pub struct Debugger {
    targets: Vec<Target>,
    selected: usize,
    wake: ArcWake,
}
struct ArcWake(Arc<dyn Fn() + Send + Sync>);
impl std::fmt::Debug for ArcWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Wake")
    }
}
impl Default for Debugger {
    fn default() -> Self {
        let target = Target {
            command: "javascript".into(),
            ..Target::default()
        };
        Self {
            targets: vec![target],
            selected: 0,
            wake: ArcWake(Arc::new(|| {})),
        }
    }
}
impl std::ops::Deref for Debugger {
    type Target = Target;
    fn deref(&self) -> &Target {
        &self.targets[self.selected]
    }
}
impl std::ops::DerefMut for Debugger {
    fn deref_mut(&mut self) -> &mut Target {
        &mut self.targets[self.selected]
    }
}
impl Debugger {
    /// Return to the user launch configuration after child targets have finished.
    pub fn select_launch_configuration(&mut self) {
        if !self.is_active() {
            self.selected = 0;
        }
    }
    pub fn is_active(&self) -> bool {
        self.targets.iter().any(|target| target.session.is_some())
    }
    pub fn reset(&mut self, root: PathBuf) {
        *self = Self::default();
        self.root = root;
    }
    pub fn start(&mut self, root: PathBuf, trusted: bool, wake: Arc<dyn Fn() + Send + Sync>) {
        if self.targets.iter().any(|t| t.session.is_some()) {
            self.status = "Stop the current session before starting another".into();
            return;
        }
        let target = std::mem::take(&mut self.targets[0]);
        self.targets = vec![target];
        self.selected = 0;
        self.wake = ArcWake(wake.clone());
        self.targets[0].start(root, trusted, wake);
    }
    pub fn poll(&mut self) {
        let mut requests = Vec::new();
        for (index, target) in self.targets.iter_mut().enumerate() {
            let was_paused = target.status == "Paused";
            target.poll();
            if !was_paused && target.status == "Paused" {
                self.selected = index;
            }
            requests.extend(
                std::mem::take(&mut target.reverse)
                    .into_iter()
                    .map(|v| (index, v)),
            );
        }
        for (parent, request) in requests {
            let result = self.start_child(parent, &request);
            if let Some(session) = &mut self.targets[parent].session {
                let _ = session.respond(
                    &request,
                    result.as_ref().err().map(ToString::to_string).as_deref(),
                );
            }
            if let Err(error) = result {
                self.targets[parent].status = error.to_string();
            }
        }
        self.retire_completed();
    }
    fn start_child(&mut self, parent: usize, request: &Value) -> Result<()> {
        let source = &self.targets[parent];
        // A child inherits the existing transport endpoint, never a supplied executable or host.
        let endpoint = source
            .session
            .as_ref()
            .and_then(Session::endpoint)
            .ok_or_else(|| anyhow::anyhow!("This adapter has no child-session endpoint"))?;
        let args = &request["arguments"];
        let id = args["configuration"]["__pendingTargetId"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Unsupported child session configuration"))?;
        let mode = args["request"].as_str().unwrap_or("");
        ensure!(matches!(mode, "launch" | "attach"), "Invalid child request");
        let mut child = Target {
            command: format!("tcp://{endpoint}"),
            arguments: json!({"__pendingTargetId":id,"type":"pwa-node","name":args["configuration"]["name"]}).to_string(),
            attach: mode == "attach", breakpoints: self.targets[0].breakpoints.clone(),
            ..Target::default()
        };
        child.start(source.root.clone(), true, self.wake.0.clone());
        ensure!(child.session.is_some(), "{}", child.status);
        self.targets.push(child);
        Ok(())
    }
    pub fn stop(&mut self) {
        for target in self.targets.iter_mut().rev() {
            target.stop();
        }
    }
    pub fn send_breakpoints(&mut self, path: &PathBuf) {
        let lines = self.breakpoints.get(path).cloned().unwrap_or_default();
        for target in &mut self.targets {
            target.breakpoints.insert(path.clone(), lines.clone());
            target.send_breakpoints(path);
        }
    }
    pub fn target_summaries(&self) -> Value {
        json!(
            self.targets
                .iter()
                .map(|t| json!({"sessionId":t.session_id,"status":t.status,
            "generation":t.epoch,"active":t.session.is_some(),"name":serde_json::from_str::<Value>(&t.arguments).ok().and_then(|v| v["name"].as_str().map(str::to_owned)).unwrap_or_else(|| t.command.clone())}))
                .collect::<Vec<_>>()
        )
    }
    pub fn select(&mut self, id: u64) -> bool {
        if let Some(index) = self.targets.iter().position(|t| t.session_id == id) {
            self.selected = index;
            true
        } else {
            false
        }
    }
    pub fn tool(
        &mut self,
        args: &Value,
        root: PathBuf,
        trusted: bool,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Value> {
        ensure!(trusted, "Debugging requires a trusted workspace");
        self.poll();
        self.wake = ArcWake(wake.clone());
        if args["action"] == "start" {
            ensure!(
                !self.targets.iter().any(|t| t.session.is_some()),
                "A debugger is already active"
            );
            let points = self.targets[0].breakpoints.clone();
            self.targets = vec![Target {
                breakpoints: points,
                ..Target::default()
            }];
            self.selected = 0;
        } else if let Some(id) = args["sessionId"].as_u64() {
            ensure!(self.select(id), "Stale debug session; read status");
        }
        let changed_path = if args["action"] == "breakpoints" {
            args["path"]
                .as_str()
                .map(|path| root.join(path).canonicalize())
                .transpose()?
        } else {
            None
        };
        let mut result = self.targets[self.selected].tool(args, root, trusted, wake)?;
        if args["action"] == "stop" {
            self.stop();
        }
        if let Some(path) = changed_path {
            let lines = self.breakpoints.get(&path).cloned().unwrap_or_default();
            self.propagate_breakpoints(&path, &lines);
        }
        result["targets"] = self.target_summaries();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relaunch_retains_the_root_configuration_instead_of_a_child_endpoint() {
        let mut debug = Debugger {
            targets: vec![
                Target {
                    command: "javascript".into(),
                    arguments: json!({"program":"main.js"}).to_string(),
                    ..Target::default()
                },
                Target {
                    command: "tcp://127.0.0.1:1".into(),
                    ..Target::default()
                },
            ],
            selected: 1,
            ..Debugger::default()
        };
        debug.start(PathBuf::new(), false, Arc::new(|| {}));
        assert_eq!(debug.command, "javascript");
        assert_eq!(
            serde_json::from_str::<Value>(&debug.arguments).unwrap()["program"],
            "main.js"
        );
        assert_eq!(debug.targets.len(), 1);
    }
}
