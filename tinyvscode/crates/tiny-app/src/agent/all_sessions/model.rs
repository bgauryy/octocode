//! The rows of the Sessions list and their order, apart from drawing: every open chat of
//! every kind first (what waits for the person, then what runs, then the rest), then the
//! saved conversations, then the archive.

/// What a row is doing, in the order the Open group shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Status {
    NeedsDecision,
    Running,
    Failed,
    Idle,
    /// A saved conversation with no open tab.
    Saved,
}

/// What a click on a row reaches.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    /// An open CLI session, by its id.
    Cli(u64),
    /// A saved CLI conversation, by its entry id.
    Saved(String),
    /// A Tiny Agent chat: `profile` `None` is the chat on show; `generation` names a parked
    /// chat of that profile.
    Agent {
        profile: Option<String>,
        generation: Option<u64>,
    },
    /// The provider's own history of the profile on show.
    AgentHistory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub target: Target,
    /// The provider's mark, or an empty string.
    pub icon: &'static str,
    pub title: String,
    /// `CLI`, `API`, `ACP`, `Codex`.
    pub kind: &'static str,
    /// The CLI or profile name.
    pub source: String,
    pub status: Status,
    /// The status in words: `Running`, `Thinking…`, `Needs your decision`, `Ready`.
    pub detail: String,
    /// Unix seconds of its last activity; 0 when unknown.
    pub updated: u64,
    pub archived: bool,
}

impl Row {
    /// The name a scripted click finds the row by.
    pub(crate) fn button(&self) -> String {
        format!("session-row:{}", self.title)
    }

    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [self.title.as_str(), self.source.as_str(), self.kind]
                .iter()
                .any(|text| text.to_lowercase().contains(query))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Open,
    Recent,
    Archived,
}

impl Group {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Recent => "Recent",
            Self::Archived => "Archived",
        }
    }
}

/// Splits `rows` into the three groups, each in its order, keeping those that match `query`
/// (case-insensitive, in title, CLI or profile, and kind). Empty groups are left out.
pub(crate) fn grouped(rows: Vec<Row>, query: &str) -> Vec<(Group, Vec<Row>)> {
    let query = query.trim().to_lowercase();
    let (mut open, mut recent, mut archived) = (Vec::new(), Vec::new(), Vec::new());
    for row in rows.into_iter().filter(|row| row.matches(&query)) {
        if row.archived {
            archived.push(row);
        } else if row.status == Status::Saved || row.target == Target::AgentHistory {
            recent.push(row);
        } else {
            open.push(row);
        }
    }
    open.sort_by(|a, b| {
        urgency(a.status)
            .cmp(&urgency(b.status))
            .then_with(|| b.updated.cmp(&a.updated))
    });
    // The link to the provider's history goes last.
    recent.sort_by_key(|row| {
        (
            row.target == Target::AgentHistory,
            std::cmp::Reverse(row.updated),
        )
    });
    archived.sort_by_key(|row| std::cmp::Reverse(row.updated));
    [
        (Group::Open, open),
        (Group::Recent, recent),
        (Group::Archived, archived),
    ]
    .into_iter()
    .filter(|(_, rows)| !rows.is_empty())
    .collect()
}

/// What needs the person comes first, then what runs; the rest keep their recency.
fn urgency(status: Status) -> u8 {
    match status {
        Status::NeedsDecision => 0,
        Status::Running => 1,
        _ => 2,
    }
}

/// A Tiny Agent chat's status words, as its connection reports them, mapped to a status.
pub(crate) fn agent_status(words: &str) -> Status {
    match words {
        "Needs your decision" => Status::NeedsDecision,
        "Running" | "Compacting" | "Stopping" => Status::Running,
        _ => Status::Idle,
    }
}
