//! One external DAP session per workspace, with generation-scoped requests.
mod view;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tiny_core::lsp::dap::Session;

#[derive(Default, PartialEq, Eq)]
enum Configuration {
    #[default]
    Waiting,
    Sending,
    Ready,
}

pub(crate) struct Debugger {
    pub open: bool,
    command: String,
    arguments: String,
    attach: bool,
    session: Option<Session>,
    root: PathBuf,
    pending: BTreeMap<u64, (String, u64)>,
    epoch: u64,
    thread: Option<i64>,
    frames: Vec<Value>,
    variables: Vec<Value>,
    breakpoints: BTreeMap<PathBuf, BTreeSet<u32>>,
    configuration: Configuration,
    status: String,
}
impl std::fmt::Debug for Debugger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Debugger")
    }
}
impl Default for Debugger {
    fn default() -> Self {
        Self {
            open: false,
            command: "python3 -m debugpy.adapter".into(),
            arguments: String::new(),
            attach: false,
            session: None,
            root: PathBuf::new(),
            pending: BTreeMap::new(),
            epoch: 0,
            thread: None,
            frames: Vec::new(),
            variables: Vec::new(),
            breakpoints: BTreeMap::new(),
            configuration: Configuration::Waiting,
            status: "Ready".into(),
        }
    }
}
impl Debugger {
    fn request(&mut self, command: &str, arguments: &Value) {
        let Some(session) = &mut self.session else {
            return;
        };
        match session.request(command, arguments) {
            Ok(id) => {
                self.pending.insert(id, (command.into(), self.epoch));
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    fn poll(&mut self) {
        while let Some(event) = self.session.as_ref().and_then(Session::poll) {
            match event {
                Ok(value) => self.message(&value),
                Err(error) => {
                    self.status = error;
                    self.session = None;
                    self.invalidate();
                }
            }
        }
    }
    fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.thread = None;
        self.frames.clear();
        self.variables.clear();
    }
    fn message(&mut self, value: &Value) {
        match value["type"].as_str() {
            Some("event") => self.event(value),
            Some("response") => {
                let Some(id) = value["request_seq"].as_u64() else {
                    return;
                };
                let Some((command, epoch)) = self.pending.remove(&id) else {
                    return;
                };
                if epoch != self.epoch {
                    return;
                }
                if value["success"] != true {
                    self.status = format!(
                        "{command}: {}",
                        value["message"].as_str().unwrap_or("request failed")
                    );
                    return;
                }
                self.response(&command, &value["body"]);
            }
            Some("request") => {
                if let Some(session) = &mut self.session {
                    let _ = session.reject(value);
                }
            }
            _ => {}
        }
    }
    fn event(&mut self, value: &Value) {
        match value["event"].as_str() {
            Some("initialized") => {
                self.configuration = Configuration::Sending;
                for path in self.breakpoints.keys().cloned().collect::<Vec<_>>() {
                    self.send_breakpoints(&path);
                }
                self.finish_configuration();
            }
            Some("stopped") => {
                self.invalidate();
                self.thread = value["body"]["threadId"].as_i64();
                self.status = "Paused".into();
                if let Some(thread) = self.thread {
                    self.request("stackTrace", &json!({"threadId":thread}));
                } else {
                    self.request("threads", &json!({}));
                }
            }
            Some("continued") => {
                self.invalidate();
                self.status = "Running".into();
            }
            Some("terminated" | "exited") => {
                self.session = None;
                self.invalidate();
                self.status = "Finished".into();
            }
            Some("output") => {
                if let Some(output) = value["body"]["output"].as_str() {
                    output.trim().clone_into(&mut self.status);
                }
            }
            _ => {}
        }
    }
    fn response(&mut self, command: &str, body: &Value) {
        match command {
            "initialize" => match serde_json::from_str::<Value>(&self.arguments) {
                Ok(args) if args.is_object() => {
                    self.request(if self.attach { "attach" } else { "launch" }, &args);
                }
                _ => {
                    self.status = "Launch/attach arguments must be a JSON object".into();
                    self.session = None;
                }
            },
            "setBreakpoints" => self.finish_configuration(),
            "threads" => {
                self.thread = body["threads"][0]["id"].as_i64();
                if let Some(thread) = self.thread {
                    self.request("stackTrace", &json!({"threadId":thread}));
                }
            }
            "stackTrace" => {
                self.frames = body["stackFrames"].as_array().cloned().unwrap_or_default();
                if let Some(id) = self.frames.first().and_then(|f| f["id"].as_i64()) {
                    self.inspect_frame(id);
                }
            }
            "scopes" => {
                for scope in body["scopes"].as_array().into_iter().flatten() {
                    if let Some(reference) = scope["variablesReference"].as_i64() {
                        self.inspect_variables(reference);
                    }
                }
            }
            "variables" => {
                self.variables
                    .extend(body["variables"].as_array().into_iter().flatten().cloned());
            }
            _ => {}
        }
    }
    fn inspect_frame(&mut self, id: i64) {
        self.epoch = self.epoch.wrapping_add(1);
        self.variables.clear();
        self.request("scopes", &json!({"frameId":id}));
    }
    fn inspect_variables(&mut self, reference: i64) {
        if reference > 0 {
            self.request("variables", &json!({"variablesReference":reference}));
        }
    }
    fn send_breakpoints(&mut self, path: &PathBuf) {
        if self.configuration == Configuration::Waiting {
            return;
        }
        let points: Vec<_> = self
            .breakpoints
            .get(path)
            .into_iter()
            .flatten()
            .map(|line| json!({"line":line}))
            .collect();
        self.request(
            "setBreakpoints",
            &json!({"source":{"path":path},"breakpoints":points}),
        );
    }
    fn finish_configuration(&mut self) {
        if self.configuration == Configuration::Sending
            && !self.pending.values().any(|(c, _)| c == "setBreakpoints")
        {
            self.configuration = Configuration::Ready;
            self.request("configurationDone", &json!({}));
        }
    }
}

#[cfg(test)]
mod tests;
