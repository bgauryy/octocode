//! Interactive user notices and structured multiple-choice `ask` prompts for [`super::Window`].

/// The `notify` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: Option<String>,
    /// Ids are unique, not empty and never [`DISMISSED`].
    pub buttons: Vec<Button>,
}

/// A notification button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub id: String,
    pub label: String,
}

/// What `notify` returns when the user closed the notification without choosing.
pub const DISMISSED: &str = "dismissed";

/// Reserved choice identifier indicating the user cancelled/dismissed an `ask` prompt.
pub const CANCELLED: &str = "cancelled";

/// Reserved option identifier used when the user types a free-form custom answer to `ask`.
pub const CUSTOM_OPTION_ID: &str = "__custom__";

/// One structured option in an [`AskPrompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

/// Structured multiple-choice question presented to the user via the `ask` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskPrompt {
    pub title: Option<String>,
    pub question: String,
    pub options: Vec<AskChoice>,
}

/// User's response to an [`AskPrompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskOutcome {
    Answered { id: String, label: String },
    Custom { text: String },
    Cancelled,
}

impl AskPrompt {
    /// Converts this structured question into a [`Notice`] for [`super::Window`] hosts
    /// that present prompts through their notification banner/dialog surface.
    #[must_use]
    pub fn to_notice(&self) -> Notice {
        let mut body = self.question.clone();
        let details: Vec<String> = self
            .options
            .iter()
            .filter_map(|opt| {
                let desc = opt.description.as_deref()?.trim();
                (!desc.is_empty()).then(|| format!("• {}: {desc}", opt.label))
            })
            .collect();
        if !details.is_empty() {
            body.push_str("\n\n");
            body.push_str(&details.join("\n"));
        }
        Notice {
            title: self
                .title
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or("Agent question")
                .to_owned(),
            body: Some(body),
            buttons: self
                .options
                .iter()
                .map(|opt| Button {
                    id: opt.id.clone(),
                    label: opt.label.clone(),
                })
                .collect(),
        }
    }
}
