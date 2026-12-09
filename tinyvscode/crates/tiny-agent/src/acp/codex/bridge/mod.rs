mod approval;
pub(super) mod display;
mod models;
mod usage;
use super::sessions::{Sessions, ThreadLock, replay};
use crate::rpc;
use anyhow::{Context, Result, ensure};
use models::Selection;
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf};

#[derive(PartialEq, Eq)]
pub(super) enum To {
    Editor,
    Server,
}
pub(super) type Output = Vec<(To, Value)>;
enum Pending {
    Thread(Value),
    Resume(Value, String, Option<ThreadLock>, Option<Selection>),
    List(Value),
    Turn(String),
    Interrupt,
}
struct Turn {
    id: Value,
    remote: Option<String>,
    cancel: bool,
    usage: usage::Meter,
}
struct Bound {
    last_usage: Option<usage::Totals>,
    _lock: ThreadLock,
    selection: Selection,
}

pub(super) struct Bridge {
    root: PathBuf,
    model: String,
    pub(super) catalog: std::collections::BTreeMap<String, String>,
    secret: zeroize::Zeroizing<String>,
    next: u64,
    initialized: bool,
    requests: HashMap<u64, Pending>,
    sessions: Sessions,
    threads: HashMap<String, Bound>,
    turns: HashMap<String, Turn>,
    approvals: approval::ApprovalBook,
}
fn reply(id: &Value, result: Value) -> Output {
    vec![(To::Editor, rpc::response(id.clone(), result))]
}
fn fail(id: &Value, msg: &str) -> Output {
    vec![(
        To::Editor,
        rpc::error_response(id.clone(), &rpc::RpcError::new(rpc::INTERNAL_ERROR, msg)),
    )]
}

impl Bridge {
    pub(super) fn new(root: PathBuf, model: &str, secret: String, sessions: Sessions) -> Self {
        Self {
            root,
            model: model.into(),
            catalog: std::collections::BTreeMap::new(),
            secret: zeroize::Zeroizing::new(secret),
            next: 5,
            initialized: false,
            requests: HashMap::new(),
            sessions,
            threads: HashMap::new(),
            turns: HashMap::new(),
            approvals: approval::ApprovalBook::default(),
        }
    }

    pub(super) fn credential(&self) -> &str {
        &self.secret
    }

    fn ask(&mut self, pending: Pending, method: &str, params: &Value) -> Output {
        let id = self.next;
        self.next += 1;
        self.requests.insert(id, pending);
        vec![(To::Server, json!({"id":id,"method":method,"params":params}))]
    }

    pub(super) fn editor(&mut self, m: &Value) -> Result<Output> {
        ensure!(m.is_object(), "Invalid ACP message");
        let id = &m["id"];
        let p = &m["params"];
        let thread = p["sessionId"].as_str().unwrap_or_default();
        let Some(method) = m["method"].as_str() else {
            return Ok(self.approval_response(m));
        };
        if method == "initialize" {
            if p["protocolVersion"] != 1 || self.initialized {
                return Ok(fail(id, "Unsupported ACP initialization"));
            }
            self.initialized = true;
            return Ok(reply(
                id,
                json!({"protocolVersion":1,"agentInfo":{"name":"Codex (API key)","version":env!("CARGO_PKG_VERSION")},"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{}}},"authMethods":[]}),
            ));
        }
        if !self.initialized {
            return Ok(fail(id, "Initialize first"));
        }
        let rows = match method {
            "session/new" | "session/load" | "session/list" => self.session(id, method, p)?,
            "session/set_config_option" => self.set_model(id, thread, p),
            "session/prompt" => {
                if !self.threads.contains_key(thread) || self.busy(thread) {
                    return Ok(fail(id, "Unknown or busy Codex thread"));
                }
                let Some(blocks) = p["prompt"].as_array() else {
                    return Ok(fail(id, "Missing text prompt"));
                };
                if blocks.is_empty()
                    || blocks
                        .iter()
                        .any(|b| b["type"] != "text" || !b["text"].is_string())
                {
                    return Ok(fail(id, "Only text prompts are supported"));
                }
                if blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .any(|text| text.contains(self.secret.as_str()))
                {
                    return Ok(fail(id, "The prompt contains the provider credential"));
                }
                let input: Vec<_> = blocks
                    .iter()
                    .map(|b| json!({"type":"text","text":b["text"]}))
                    .collect();
                self.turns.insert(
                    thread.into(),
                    Turn {
                        id: id.clone(),
                        remote: None,
                        cancel: false,
                        usage: usage::Meter::new(self.threads[thread].last_usage),
                    },
                );
                let mut params = json!({"threadId":thread,"input":input});
                let chosen = &self.threads[thread].selection.current;
                if !chosen.is_empty() {
                    params["model"] = json!(chosen);
                }
                self.ask(Pending::Turn(thread.into()), "turn/start", &params)
            }
            "session/cancel" => self.cancel(thread),
            _ if id.is_null() => Vec::new(),
            _ => fail(id, "Unsupported ACP method"),
        };
        Ok(rows)
    }

    fn session(&mut self, id: &Value, method: &str, p: &Value) -> Result<Output> {
        if p["cwd"]
            .as_str()
            .and_then(|s| std::fs::canonicalize(s).ok())
            .as_ref()
            != Some(&self.root)
        {
            return Ok(fail(id, "Session cwd must match the trusted workspace"));
        }
        if method == "session/list" {
            return Ok(self.ask(
                Pending::List(id.clone()),
                "thread/list",
                &json!({"cwd":self.root,"modelProviders":["openai"],"cursor":p["cursor"]}),
            ));
        }
        let mut params = json!({"modelProvider":"openai","cwd":self.root,"sandbox":"read-only","approvalPolicy":"on-request","config":self.sessions.config(&p["mcpServers"])?});
        if method == "session/new" {
            if !self.model.is_empty() {
                params["model"] = json!(self.model);
            }
            return Ok(self.ask(Pending::Thread(id.clone()), "thread/start", &params));
        }
        let key = p["sessionId"].as_str().unwrap_or_default();
        if self.busy(key) || !self.sessions.bound(key) {
            return Ok(fail(id, "Unknown or busy Codex thread"));
        }
        let lock = if self.threads.contains_key(key) {
            None
        } else {
            let Ok(file) = self.sessions.lock(key, false) else {
                return Ok(fail(id, "Codex chat is active in another client"));
            };
            Some(file)
        };
        let Ok(selection) = self.resume_choice(key) else {
            return Ok(fail(id, "Could not restore the selected Codex model"));
        };
        if let Some(choice) = &selection {
            params["model"] = json!(choice.current);
        }
        params["threadId"] = json!(key);
        Ok(self.ask(
            Pending::Resume(id.clone(), key.to_owned(), lock, selection),
            "thread/resume",
            &params,
        ))
    }

    fn cancel(&mut self, thread: &str) -> Output {
        let Some(turn) = self.turns.get_mut(thread) else {
            return Vec::new();
        };
        turn.cancel = true;
        let Some(remote) = turn.remote.clone() else {
            return Vec::new();
        };
        self.ask(
            Pending::Interrupt,
            "turn/interrupt",
            &json!({"threadId":thread,"turnId":remote}),
        )
    }

    fn list_reply(&self, acp: &Value, r: &Value) -> Output {
        let Some(threads) = r["data"].as_array() else {
            return fail(acp, "Could not list Codex threads");
        };
        let rows: Vec<_> = threads
            .iter()
            .filter_map(|thread| {
                let id = thread["id"].as_str()?;
                let cwd = std::path::Path::new(thread["cwd"].as_str()?);
                if !self.sessions.bound(id) || cwd != self.root {
                    return None;
                }
                let title = thread["name"]
                    .as_str()
                    .or_else(|| thread["preview"].as_str())
                    .unwrap_or("Codex chat");
                let mut row = json!({"sessionId":id,"cwd":cwd,"title":title});
                if let Some(time) = thread["updatedAt"]
                    .as_u64()
                    .and_then(crate::acp::updated_at)
                {
                    row["updatedAt"] = json!(time);
                }
                Some(row)
            })
            .collect();
        let mut result = json!({"sessions":rows});
        if let Some(next) = r["nextCursor"].as_str() {
            result["nextCursor"] = json!(next);
        }
        reply(acp, result)
    }

    fn ack(&mut self, id: u64, m: &Value) -> Result<Output> {
        let Some(pending) = self.requests.remove(&id) else {
            return Ok(Vec::new());
        };
        let r = &m["result"];
        Ok(match pending {
            Pending::Thread(acp) => {
                let Some(key) = r
                    .pointer("/thread/id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(fail(&acp, "Codex did not create the thread"));
                };
                let model = r["model"].as_str().unwrap_or(&self.model);
                if !self.model.is_empty() && model != self.model {
                    return Ok(fail(&acp, "Codex did not start with the requested model"));
                }
                let Ok(binding) = self.sessions.lock(key, true) else {
                    return Ok(fail(&acp, "Could not bind the new Codex thread"));
                };
                let options = self.options(model);
                self.threads.insert(
                    key.into(),
                    Bound {
                        last_usage: Some(usage::Totals::ZERO),
                        _lock: binding,
                        selection: Selection::confirmed(model),
                    },
                );
                reply(&acp, json!({"sessionId":key,"configOptions":options}))
            }
            Pending::Resume(acp, key, lock, selected) => {
                if r["thread"]["id"] != key
                    || r["thread"]["cwd"].as_str().map(std::path::Path::new)
                        != Some(self.root.as_path())
                    || r["thread"]["modelProvider"] != "openai"
                {
                    return Ok(fail(
                        &acp,
                        "Codex did not resume the bound workspace thread",
                    ));
                }
                let model = r["model"].as_str().unwrap_or(&self.model);
                if selected.as_ref().is_some_and(|s| s.current != model) {
                    return Ok(fail(&acp, "Codex did not restore the selected model"));
                }
                let options = self.options(model);
                let selection = selected.unwrap_or_else(|| Selection::confirmed(model));
                if let Some(lock) = lock {
                    self.threads.insert(
                        key.clone(),
                        Bound {
                            last_usage: None,
                            _lock: lock,
                            selection,
                        },
                    );
                } else if let Some(bound) = self.threads.get_mut(&key) {
                    bound.selection = selection;
                }
                let mut rows = replay(&r["thread"], &key, &self.secret);
                rows.extend(reply(&acp, json!({"configOptions":options})));
                rows
            }
            Pending::List(acp) => self.list_reply(&acp, r),
            Pending::Turn(thread) => {
                let Some(remote) = r.pointer("/turn/id").and_then(Value::as_str) else {
                    let turn = self
                        .turns
                        .remove(&thread)
                        .context("Missing pending Codex turn")?;
                    let mut out = self.settle_model(&thread, false)?;
                    out.extend(fail(&turn.id, "Codex refused to start the turn"));
                    return Ok(out);
                };
                self.settle_model(&thread, true)?;
                let turn = self
                    .turns
                    .get_mut(&thread)
                    .context("Missing pending Codex turn")?;
                turn.remote = Some(remote.into());
                if turn.cancel {
                    self.cancel(&thread)
                } else {
                    Vec::new()
                }
            }
            Pending::Interrupt => Vec::new(),
        })
    }

    pub(super) fn server(&mut self, m: &Value) -> Result<Output> {
        let Some(method) = m["method"].as_str() else {
            return if let Some(id) = m["id"].as_u64() {
                self.ack(id, m)
            } else {
                Ok(Vec::new())
            };
        };
        let p = &m["params"];
        if method == "account/updated" {
            ensure!(p["authMode"] == "apikey", "Codex API-key account changed");
            return Ok(Vec::new());
        }
        let thread = p["threadId"].as_str().unwrap_or_default();
        if m.get("id").is_some() {
            return Ok(self.approval(method, thread, p, &m["id"]));
        }
        let Some(turn) = self.turns.get(thread) else {
            return Ok(Vec::new());
        };
        let Some(remote) = turn.remote.as_deref() else {
            return Ok(Vec::new());
        };
        let rows = match method {
            method
                if !turn.cancel
                    && p["turnId"] == remote
                    && (method.starts_with("item/") || method == "turn/plan/updated") =>
            {
                display::live(method, p, &self.secret)
                    .map_or_else(Vec::new, |update| vec![display::notify(thread, &update)])
            }
            "thread/tokenUsage/updated" if p["turnId"] == remote => {
                self.turns
                    .get_mut(thread)
                    .expect("matching turn")
                    .usage
                    .observe(&p["tokenUsage"]);
                Vec::new()
            }
            "turn/completed" if p["turn"]["id"] == remote => self.complete(thread, p),
            _ => Vec::new(),
        };
        Ok(rows)
    }
}
