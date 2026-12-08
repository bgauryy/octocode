//! `OSC 7501` (`Program Status Protocol`) and `OSC 133` shell-command lifecycle state per pane.
//!
//! Reference: <https://www.superlogical.com/rex/docs/build/program-status>
//! - `ESC ] 7501 ; ? ST` -> terminal replies `ESC ] 7501 ; 1 ST`
//! - `ESC ] 7501 ; <colon-separated k=v> ST` -> bounded (`<= 16`) active status records
//! - `OSC 133;A` (`PromptStart`) or process exit drops `working` and `blocked` records while
//!   preserving `done` and `error` until user input or explicit `state=clear`.

use serde_json::{Value, json};

use super::decode::decode_base64;

const MAX_PROGRAM_RECORDS: usize = 16;
const MAX_ID_BYTES: usize = 64;
const MAX_META_BYTES: usize = 64;
const MAX_MSG_BYTES: usize = 512;

/// Reported program state from `OSC 7501`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

impl ProgramState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Done => "done",
            Self::Blocked => "blocked",
            Self::Error => "error",
        }
    }

    fn priority(self) -> u8 {
        match self {
            Self::Blocked => 5,
            Self::Error => 4,
            Self::Working => 3,
            Self::Done => 2,
            Self::Idle => 1,
        }
    }
}

/// One active `OSC 7501` status record inside a terminal pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramRecord {
    pub id: String,
    pub state: ProgramState,
    pub kind: Option<String>,
    pub app: Option<String>,
    pub progress: Option<u8>,
    pub msg: Option<String>,
}

impl ProgramRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "state": self.state.as_str(),
            "kind": self.kind,
            "app": self.app,
            "progress": self.progress,
            "decodedMsg": self.msg,
        })
    }
}

/// Parsed `OSC 7501` sequence action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Osc7501Action {
    QueryCapability,
    Clear { id: String },
    Upsert(ProgramRecord),
}

/// Shell command lifecycle derived from `OSC 133;A/B/C/D`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellPhase {
    #[default]
    Unknown,
    IdlePrompt,
    CommandInput,
    CommandRunning,
    Finished(Option<i32>),
}

impl ShellPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::IdlePrompt => "idle_prompt",
            Self::CommandInput => "command_input",
            Self::CommandRunning => "running",
            Self::Finished(_) => "finished",
        }
    }
}

/// Bounded per-pane `OSC 7501` + `OSC 133` state tracker.
#[derive(Clone, Debug, Default)]
pub struct PaneProgramStatus {
    records: Vec<ProgramRecord>,
    pub phase: ShellPhase,
    pub last_exit_code: Option<i32>,
}

impl PaneProgramStatus {
    pub fn apply_osc7501(&mut self, action: Osc7501Action) {
        match action {
            Osc7501Action::QueryCapability => {}
            Osc7501Action::Clear { id } => {
                if id.is_empty() {
                    self.records.clear();
                } else {
                    let prefix = format!("{id}/");
                    self.records
                        .retain(|r| r.id != id && !r.id.starts_with(&prefix));
                }
            }
            Osc7501Action::Upsert(record) => {
                if let Some(existing) = self.records.iter_mut().find(|r| r.id == record.id) {
                    *existing = record;
                    return;
                }
                if self.records.len() >= MAX_PROGRAM_RECORDS {
                    let evict_idx = self
                        .records
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, r)| r.state.priority())
                        .map_or(0, |(idx, _)| idx);
                    self.records.remove(evict_idx);
                }
                self.records.push(record);
            }
        }
    }

    /// `OSC 133;A` (`PromptStart`): drops transient `working`/`blocked` records per spec.
    pub fn on_prompt_start(&mut self) {
        self.phase = ShellPhase::IdlePrompt;
        self.drop_transient();
    }

    pub fn on_command_input(&mut self) {
        self.phase = ShellPhase::CommandInput;
    }

    pub fn on_command_start(&mut self) {
        self.phase = ShellPhase::CommandRunning;
    }

    pub fn on_command_finished(&mut self, code: Option<i32>) {
        self.last_exit_code = code;
        self.phase = ShellPhase::Finished(code);
    }

    pub fn on_process_exit(&mut self) {
        self.drop_transient();
    }

    /// Clears `done` and `error` attention badges once the user types into the terminal.
    pub fn on_user_input(&mut self) {
        self.records
            .retain(|r| !matches!(r.state, ProgramState::Done | ProgramState::Error));
    }

    /// Full terminal reset (`RIS`, `ESC c`).
    pub fn reset_all(&mut self) {
        self.records.clear();
        self.phase = ShellPhase::Unknown;
    }

    pub fn dominant(&self) -> Option<&ProgramRecord> {
        self.records.iter().max_by_key(|r| r.state.priority())
    }

    #[cfg(test)]
    pub fn records(&self) -> &[ProgramRecord] {
        &self.records
    }

    fn drop_transient(&mut self) {
        self.records
            .retain(|r| !matches!(r.state, ProgramState::Working | ProgramState::Blocked));
    }
}

/// Parses the body after `7501;`. Unknown keys or unknown states are ignored cleanly per spec.
pub fn parse_osc7501(payload: &[u8]) -> Option<Osc7501Action> {
    let text = std::str::from_utf8(payload).ok()?.trim();
    if text == "?" {
        return Some(Osc7501Action::QueryCapability);
    }
    let mut state_raw: Option<&str> = None;
    let mut id = String::new();
    let mut kind: Option<String> = None;
    let mut app: Option<String> = None;
    let mut progress: Option<u8> = None;
    let mut msg: Option<String> = None;

    for pair in text.split(':') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        match k.trim() {
            "state" => state_raw = Some(v.trim()),
            "id" => {
                let clean = sanitize_id(v.trim())?;
                id = clean;
            }
            "kind" => kind = clean_meta(v),
            "app" => app = clean_meta(v),
            "progress" => {
                progress = v.trim().parse::<u8>().ok().filter(|&p| p <= 100);
            }
            "msg" => {
                msg = decode_msg_b64(v.trim());
            }
            _ => {}
        }
    }

    match state_raw? {
        "clear" => Some(Osc7501Action::Clear { id }),
        other => {
            let state = match other {
                "idle" => ProgramState::Idle,
                "working" => ProgramState::Working,
                "done" => ProgramState::Done,
                "blocked" => ProgramState::Blocked,
                "error" => ProgramState::Error,
                _ => return None,
            };
            Some(Osc7501Action::Upsert(ProgramRecord {
                id,
                state,
                kind,
                app,
                progress,
                msg,
            }))
        }
    }
}

fn sanitize_id(raw: &str) -> Option<String> {
    if raw.len() > MAX_ID_BYTES {
        return None;
    }
    if raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
    {
        Some(raw.trim_matches('/').to_owned())
    } else {
        None
    }
}

fn clean_meta(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let capped: String = trimmed
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_META_BYTES)
        .collect();
    (!capped.is_empty()).then_some(capped)
}

fn decode_msg_b64(b64: &str) -> Option<String> {
    if b64.is_empty() || b64.len() > MAX_MSG_BYTES * 2 {
        return None;
    }
    let mut bytes = decode_base64(b64.as_bytes())?;
    if bytes.len() > MAX_MSG_BYTES {
        bytes.truncate(MAX_MSG_BYTES);
    }
    let decoded = String::from_utf8_lossy(&bytes);
    let clean: String = decoded
        .chars()
        .filter(|&c| c == ' ' || !c.is_control())
        .collect();
    (!clean.trim().is_empty()).then_some(clean)
}
