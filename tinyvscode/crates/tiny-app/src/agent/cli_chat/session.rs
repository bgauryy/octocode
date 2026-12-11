//! One CLI conversation: its provider (fixed once it has a turn, since only that CLI can
//! resume it), its turns, and what the running turn is doing right now.
use std::time::Instant;

use tiny_core::agent::cli::headless::tally::Tally;
use tiny_core::agent::cli::headless::{Credential, Event, Provider, Run};

/// What the running turn shows while the person waits. A headless CLI streams no reasoning,
/// only its output, so the wait itself is what the line describes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    /// Started; nothing back from the CLI yet.
    Thinking,
    /// The CLI said it started a step: a tool, a command, an edit.
    Working(String),
    /// Reply text is streaming in.
    Responding,
    /// Stop was pressed; the process is being reaped.
    Stopping,
}

impl Phase {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Idle => String::new(),
            Self::Thinking => "Thinking…".into(),
            Self::Working(step) => format!("Working · {step}…"),
            Self::Responding => "Responding…".into(),
            Self::Stopping => "Stopping…".into(),
        }
    }
}

/// How a turn ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Outcome {
    #[default]
    Running,
    Done,
    Stopped,
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Turn {
    pub prompt: String,
    pub reply: String,
    pub view: crate::markdown::view::MdView,
    /// Everything the CLI printed that is not reply text: its events and stderr.
    pub details: String,
    /// Steps the CLI reported, in order.
    pub steps: Vec<String>,
    pub outcome: Outcome,
    pub seconds: Option<u64>,
    /// Tokens (and cost, where the CLI states one) and the context gauge the CLI reported.
    pub usage: Tally,
    /// The credential the CLI said it ran on, when it says.
    pub credential: Option<Credential>,
}

pub(crate) struct Session {
    pub id: u64,
    pub provider: Provider,
    pub turns: Vec<Turn>,
    pub draft: String,
    /// The CLI's own conversation id, passed back to resume it.
    pub resume: Option<String>,
    pub run: Option<Run>,
    pub phase: Phase,
    pub started: Option<Instant>,
    /// Its saved conversation's id, once a turn finished ([`super::history`]).
    pub history: Option<String>,
    /// When its last turn started or its conversation was saved, in Unix seconds.
    pub updated: u64,
    /// Messages sent while a turn runs, in order ([`super::queue`]).
    pub queue: std::collections::VecDeque<String>,
    /// A stopped or failed turn pauses the queue until the person resumes it.
    pub queue_held: bool,
}

impl Session {
    pub(crate) fn new(id: u64, provider: Provider) -> Self {
        Self {
            id,
            provider,
            turns: Vec::new(),
            draft: String::new(),
            resume: None,
            run: None,
            phase: Phase::Idle,
            started: None,
            history: None,
            updated: 0,
            queue: std::collections::VecDeque::new(),
            queue_held: false,
        }
    }

    pub(crate) fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Empty and idle: its provider can still change.
    pub(crate) fn fresh(&self) -> bool {
        self.turns.is_empty() && self.resume.is_none() && self.history.is_none() && !self.running()
    }

    /// The tab's title, at most `chars` long: the first line of its first prompt, or a new
    /// chat with its CLI.
    pub(crate) fn title(&self, chars: usize) -> String {
        let Some(first) = self.turns.first() else {
            return if chars < 20 {
                self.provider.name().to_owned()
            } else {
                format!("New {} chat", self.provider.name())
            };
        };
        let line = first.prompt.lines().next().unwrap_or_default().trim();
        let mut title: String = line.chars().take(chars).collect();
        if line.chars().count() > chars {
            title.push('…');
        }
        title
    }

    pub(crate) fn begin(&mut self, prompt: String, run: Run) {
        // A CLI that counts the whole conversation reports this turn as the change since the last.
        let usage = Tally::after(self.turns.last().map(|turn| &turn.usage));
        self.turns.push(Turn {
            prompt,
            usage,
            ..Turn::default()
        });
        self.run = Some(run);
        self.phase = Phase::Thinking;
        self.started = Some(Instant::now());
        self.updated = super::history::now();
    }

    pub(crate) fn stop(&mut self) {
        if let Some(run) = &self.run {
            run.cancel();
            self.phase = Phase::Stopping;
        }
    }

    /// Applies one event of the running turn. Returns whether the turn finished.
    pub(crate) fn apply(&mut self, event: Event) -> bool {
        let stopping = self.phase == Phase::Stopping;
        let Some(turn) = self.turns.last_mut() else {
            return false;
        };
        match event {
            Event::Text(text) => {
                turn.reply.push_str(&text);
                if !stopping {
                    self.phase = Phase::Responding;
                }
            }
            Event::Session(id) => self.resume = Some(id),
            event @ (Event::Usage(_) | Event::Window { .. }) => {
                turn.usage.take(&event);
            }
            Event::Credential(credential) => turn.credential = Some(credential),
            Event::Detail(line) => {
                turn.details.push_str(&line);
                turn.details.push('\n');
            }
            Event::Activity(step) => {
                if !stopping {
                    self.phase = Phase::Working(step.clone());
                }
                turn.steps.push(step);
            }
            Event::Error(error) => {
                if !matches!(turn.outcome, Outcome::Failed(_)) {
                    turn.outcome = Outcome::Failed(error);
                }
            }
            Event::Finished { success, cancelled } => {
                turn.outcome = match (&turn.outcome, cancelled, success) {
                    (_, true, _) => Outcome::Stopped,
                    (Outcome::Failed(_), ..) => turn.outcome.clone(),
                    (_, _, true) => Outcome::Done,
                    _ => Outcome::Failed("The CLI exited with an error.".into()),
                };
                self.finish();
                return true;
            }
        }
        false
    }

    /// The turn ended: its reader closed or it reported the end.
    pub(crate) fn finish(&mut self) {
        if let Some(turn) = self.turns.last_mut() {
            turn.seconds = self.started.map(|at| at.elapsed().as_secs());
            if turn.outcome == Outcome::Running {
                turn.outcome = Outcome::Failed("The CLI stopped without finishing.".into());
            }
        }
        self.run = None;
        self.phase = Phase::Idle;
        self.started = None;
        let done = self
            .turns
            .last()
            .is_none_or(|turn| turn.outcome == Outcome::Done);
        self.queue_held = !done && !self.queue.is_empty();
    }

    /// The whole conversation as text, for Copy.
    pub(crate) fn transcript(&self) -> String {
        let mut text = String::new();
        for turn in &self.turns {
            text.push_str("You: ");
            text.push_str(&turn.prompt);
            text.push_str("\n\n");
            text.push_str(self.provider.name());
            text.push_str(": ");
            text.push_str(&turn.reply);
            text.push_str("\n\n");
        }
        text
    }
}
