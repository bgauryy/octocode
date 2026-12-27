//! What a contract check reports: the issue and the error every step of
//! reading a request returns.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::{Display, Formatter};

/// The rule id prefix of an issue that states what other issues cost (a
/// clasify source field dropped widens its read to the whole file) and is
/// no fault of its own: it is said beside them, and the example that
/// repairs the row repairs only the faults, so the caller's own values
/// stand where the note points.
pub const NOTE_RULE_PREFIX: &str = "note.";

impl ValidationIssue {
    /// Whether this issue is a note on other issues ([`NOTE_RULE_PREFIX`]).
    #[must_use]
    pub fn is_note(&self) -> bool {
        self.rule_id.starts_with(NOTE_RULE_PREFIX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub rule_id: String,
    pub path: Vec<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractValidationError {
    pub issues: Vec<ValidationIssue>,
}

impl ContractValidationError {
    pub(super) fn is_contract_error(&self) -> bool {
        self.issues.iter().any(|issue| {
            issue.rule_id.starts_with("contract.")
                || issue.rule_id.starts_with("schema.unsupported-")
        })
    }
}

impl Display for ContractValidationError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        // Each issue as its repair line reads: where, then what to send.
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            if !issue.path.is_empty() {
                write!(formatter, "{}: ", issue.path.join("."))?;
            }
            formatter.write_str(&issue.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ContractValidationError {}
