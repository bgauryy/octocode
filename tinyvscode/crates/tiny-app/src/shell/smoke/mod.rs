//! A scripted run for checking the real window without a person: it puts the app in a
//! given state, saves a screenshot of the window as a PNG and exits.
//!
//! Compiled only for tests and with the `scripted` feature (`cargo build -p tiny-app --features
//! scripted`); the shipped binary has [`smoke_off.rs`](../smoke_off.rs) in its place.
//!
//! Driven by environment variables, read once at startup. Give the
//! run its own `TINYEDITOR_HOME` and pass `--trust`, so it neither reads nor changes your
//! settings and can run the folder's shell:
//!
//! | Variable | Meaning |
//! |---|---|
//! | `TINYEDITOR_SMOKE` | Path of the PNG to write. Setting it turns the run on. |
//! | `TINYEDITOR_SMOKE_SELECT` | Repository path whose diff to open |
//! | `TINYEDITOR_SMOKE_STAGED` | Open that diff from Staged Changes |
//! | `TINYEDITOR_SMOKE_SPLIT` | Use the side-by-side view |
//! | `TINYEDITOR_SMOKE_LINES` | Lines to select, as `hunk:line` pairs separated by commas |
//! | `TINYEDITOR_SMOKE_FILE` | Repository path to open in the editor |
//! | `TINYEDITOR_SMOKE_OVERLAY` | `files`, `commands`, `branches`, `themes` or `deleted` |
//! | `TINYEDITOR_SMOKE_QUERY` | Text typed into the overlay |
//! | `TINYEDITOR_SMOKE_VIEW` | Side-bar view to show: `scm`, `files` or `plugins` |
//! | `TINYEDITOR_SMOKE_MOTION` | Leaves motion on (a scripted run stands still otherwise). Before its pictures the run watches the window for [`burst::WATCH`] without waking it, and prints how many frames the window drew by itself (`tinyeditor: smoke: motion: …`) |
//! | `TINYEDITOR_SMOKE_FRAMES` | Pictures to take, [`burst::FRAME_GAP`] apart: the first at `TINYEDITOR_SMOKE`, the others beside it as `<name>.f1.png`, `<name>.f2.png`, … |
//! | `TINYEDITOR_SMOKE_TYPE` | Text typed into the terminal (`\n` presses Enter) |
//! | `TINYEDITOR_SMOKE_MENU` | Right-click menu to open once the state is applied, named as [`crate::shell::menu::scripted_key`] takes it: `file:src/a.rs`, `editor`, `tab:0`, … |
//! | `TINYEDITOR_SMOKE_HOVER` | `<line>:<column>` (1-based, in characters) of the file opened with `TINYEDITOR_SMOKE_FILE`: the hover box of the word there is asked for (again every [`PROBE_EVERY`] until the language server answers), and the picture waits for it, at most [`PROBE_WAIT`] |
//! | `TINYEDITOR_SMOKE_PREVIEW` | `<line>:<column>` as above: the definition preview of the word there, as holding Cmd over it shows |
//! | `TINYEDITOR_SMOKE_COMPLETE` | `<line>:<column>` as above: the caret goes there and suggestions are asked for, as Trigger Suggest does; the picture waits for the list |
//! | `TINYEDITOR_SMOKE_ACTION` | Done after the state is applied: `stage-lines`, `discard-lines`, `unstage-lines`, `stage-hunk:<n>`, `stage-file`, `unstage-file`, `new-terminal`, `browser:<address>`, `show-commit`, `preview-markdown`, `problems`, `definition:<line>`, `stash`, `pop-stash`, `next-change`, `task:<name>`, `commit:<message>`, `plugin:<command id>`, `menu:<menu>` (open a menu, as `TINYEDITOR_SMOKE_MENU`), `choose:<title>` (choose that entry of the open menu), `name:<text>` (type a name into the prompt and press Enter), `select-text:<start>:<end>` (select characters of the editor) or `type:<text>` (into the terminal), `edit:<text>` (appended to the editor's text, saved after the pause), `chat-demo:<state>[:editor]` (the chat with a scripted conversation, see [`crate::agent`]'s `demo` module), `save`, `undo`, `redo`, `undo-file` (“File: Undo File Operation”) or `tree-double:<path>` (a double-click on that row of the Files view). Several, separated by `;;`, run one after another. Input as a person gives it, through [`Smoke::inject`]: `close-window` (the window's close button), `click:<label>` (moves the pointer to the button of the open question with that label and clicks it), `right-click:<label>` (the same with the secondary button, for a context menu), `click-at:<x>,<y>` (clicks that point of the window, in points) and `scroll:<x>,<y>,<notches>` (turns the mouse wheel over that point, down for a positive count; with `TINYEDITOR_TIMING` the frame times of the scroll print as `scroll: …`), `key:<keys>` (presses and releases a key, `Escape`, `Enter`, `cmd+W`, `shift+F7`, …) and `text:<chars>` (typed into the widget with the keyboard, one character per frame; `select-text` gives the editor the keyboard). |
//!
//! Each action, and the picture, prints one line to stderr naming the question, overlay and
//! menu on show and the tabs with unsaved edits (`tinyeditor: smoke: after …`). A window
//! that closes before its picture prints `tinyeditor: smoke: window closed`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{Context, Id, ViewportCommand};

use crate::shell::overlay::OverlayKind;

mod burst;
mod input;
mod picture;
mod probe;

use input::Input;
#[cfg(any(test, feature = "scripted"))]
pub use input::button_rect;
#[cfg(test)]
pub use input::set_active_for_test;
pub use input::{gallery_requested, is_active, publish_button};
use probe::place;
pub use probe::{Probe, lsp_probe, lsp_shown};

/// Time for the shell prompt, git and the first frames before the state is applied.
const SETTLE: Duration = Duration::from_millis(1500);
/// Time between applying the state and running the action: the diff has to load first.
const ACT_AFTER: Duration = Duration::from_millis(1200);
/// How long a scripted run may take in all before it gives up.
const GIVE_UP_AFTER: Duration = Duration::from_secs(30);
/// The same for a run that watches motion or takes a burst of pictures.
const BURST_GIVE_UP_AFTER: Duration = Duration::from_secs(50);
/// Time between applying the state and taking the picture.
const SHOOT_AFTER: Duration = Duration::from_secs(3);
/// Time between two actions of a run that has several, and from the last to the picture.
const STEP: Duration = Duration::from_millis(900);
/// How often a hover or suggestion request is made again while the language server has no
/// answer yet (it may still be loading the project).
const PROBE_EVERY: Duration = Duration::from_secs(2);
/// How long the picture waits for that answer.
const PROBE_WAIT: Duration = Duration::from_secs(90);
/// How long a run with such a request may take in all.
const PROBE_GIVE_UP_AFTER: Duration = Duration::from_mins(2);

pub struct Smoke {
    out: PathBuf,
    pub select: Option<PathBuf>,
    pub staged: bool,
    pub split: bool,
    pub lines: Vec<(usize, usize)>,
    pub file: Option<PathBuf>,
    pub overlay: Option<OverlayKind>,
    pub query: Option<String>,
    pub type_text: Option<String>,
    pub view: Option<String>,
    pub menu: Option<String>,
    /// The actions still to run, first first.
    actions: Vec<String>,
    /// When the last action ran.
    acted_at: Option<Instant>,
    started: Instant,
    step: Step,
    /// Every picture of the run is written.
    saved: Arc<AtomicBool>,
    pictures: burst::Pictures,
    /// Input for the coming frames, one batch per frame, first first.
    input: VecDeque<Input>,
    /// Root UI frame to which the most recent batch was delivered.
    last_input_frame: Option<u64>,
    isolated_input: bool,
    /// A hover or suggestion request (`TINYEDITOR_SMOKE_HOVER`, `_COMPLETE`) and where.
    probe: Option<(Probe, u32, u32)>,
    probe_nonce: u64,
    probe_sent: Option<Instant>,
    probe_started: Option<Instant>,
}

#[derive(PartialEq, Eq)]
enum Step {
    Settling,
    Applied,
    Acted,
    /// Motion is on: the window is left alone, and the frames it draws are counted.
    Watching,
    Shooting,
}

/// What the app should do on this frame of a scripted run.
pub enum SmokeStep {
    Wait,
    /// Apply the requested state now.
    Apply,
    /// Run the requested action now.
    Act(String),
    /// The picture is being taken: the state now is the run's result.
    Picture,
}

impl Smoke {
    /// Retry a condition-driven scripted action; the supervising run still owns its deadline.
    pub fn repeat_action(&mut self, action: &str) {
        self.actions.push(action.to_owned());
    }

    pub fn from_env() -> Option<Self> {
        let var =
            |name: &str| tiny_core::app_env(name).map(|value| value.to_string_lossy().into_owned());
        let out = PathBuf::from(var("SMOKE")?);
        let lines = var("SMOKE_LINES")
            .map(|text| {
                text.split(',')
                    .filter_map(|pair| {
                        let (hunk, line) = pair.split_once(':')?;
                        Some((hunk.trim().parse().ok()?, line.trim().parse().ok()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // A window the system does not draw (hidden behind others, on another desktop) gets
        // no frames, and the run would wait for its screenshot forever.
        let probe = [
            ("SMOKE_HOVER", Probe::Hover),
            ("SMOKE_PREVIEW", Probe::Preview),
            ("SMOKE_COMPLETE", Probe::Complete),
        ]
        .into_iter()
        .find_map(|(name, kind)| {
            let (line, column) = place(&var(name)?)?;
            Some((kind, line, column))
        });
        let burst = var("SMOKE_MOTION").is_some() || var("SMOKE_FRAMES").is_some();
        let default_deadline = if probe.is_some() {
            PROBE_GIVE_UP_AFTER
        } else if burst {
            BURST_GIVE_UP_AFTER
        } else {
            GIVE_UP_AFTER
        };
        // A supervising runner owns its deadline, including long multi-workspace flows.
        let give_up_after = var("SMOKE_TIMEOUT_SECS")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|seconds| *seconds > 0)
            .map_or(default_deadline, Duration::from_secs);
        let saved = Arc::new(AtomicBool::new(false));
        let done = Arc::clone(&saved);
        std::thread::spawn(move || {
            std::thread::sleep(give_up_after);
            if !done.load(Ordering::Acquire) {
                report("tinyeditor: scripted run failed to finish before its deadline");
                std::process::exit(3);
            }
        });
        Some(Self {
            out,
            select: var("SMOKE_SELECT").map(PathBuf::from),
            staged: var("SMOKE_STAGED").is_some(),
            split: var("SMOKE_SPLIT").is_some(),
            lines,
            file: var("SMOKE_FILE").map(PathBuf::from),
            overlay: var("SMOKE_OVERLAY").and_then(|kind| match kind.as_str() {
                "files" => Some(OverlayKind::Files),
                "commands" => Some(OverlayKind::Commands),
                "branches" => Some(OverlayKind::Branches),
                "themes" => Some(OverlayKind::Themes),
                "deleted" => Some(OverlayKind::Deleted),
                "recent" => Some(OverlayKind::Recent),
                "symbols" => Some(OverlayKind::Symbols),
                "tasks" => Some(OverlayKind::Tasks),
                "timeline" => Some(OverlayKind::Timeline),
                "profiles" => Some(OverlayKind::Profiles),
                _ => None,
            }),
            query: var("SMOKE_QUERY"),
            type_text: var("SMOKE_TYPE").map(|text| text.replace("\\n", "\r")),
            view: var("SMOKE_VIEW"),
            menu: var("SMOKE_MENU"),
            actions: var("SMOKE_ACTION")
                .map(|text| text.rsplit(";;").map(str::to_owned).collect())
                .unwrap_or_default(),
            acted_at: None,
            started: Instant::now(),
            step: Step::Settling,
            saved,
            pictures: burst::Pictures::from_env(&var),
            input: VecDeque::new(),
            last_input_frame: None,
            isolated_input: var("BUDGET_INPUT").as_deref() == Some("isolated"),
            probe,
            probe_nonce: 0,
            probe_sent: None,
            probe_started: None,
        })
    }

    /// The picture is saved: the window closing now is the run's own doing.
    pub fn finished(&self) -> bool {
        self.saved.load(Ordering::Acquire)
    }

    /// Advances the run. Keeps frames coming, asks for the screenshot and closes the window
    /// once the PNG is written.
    pub fn tick(&mut self, ctx: &Context) -> SmokeStep {
        let busy = bench_busy(ctx);
        if !self.input.is_empty() || busy {
            ctx.request_repaint();
        } else if self.step == Step::Watching {
            // Only what the window shows may ask for a frame now: that is what is counted.
            ctx.request_repaint_after(self.pictures.watch_left());
        } else {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if self.saved.load(Ordering::Acquire) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return SmokeStep::Wait;
        }
        // tick runs before the widgets. Let them process the final batch before looking up
        // another button, applying another action, or starting the screenshot settle period.
        if !self.input.is_empty() || self.last_input_frame == Some(ctx.cumulative_frame_nr()) {
            return SmokeStep::Wait;
        }
        let elapsed = self.started.elapsed();
        // The scripted request starts once the state (the file) is applied.
        let probe_done = matches!(self.step, Step::Applied | Step::Acted) && self.probe_done(ctx);
        match self.step {
            Step::Settling if elapsed >= SETTLE => {
                self.step = Step::Applied;
                SmokeStep::Apply
            }
            Step::Applied if elapsed >= SETTLE + ACT_AFTER => {
                let due = self.acted_at.is_none_or(|at| at.elapsed() >= STEP);
                match self.actions.pop() {
                    Some(action) if due => {
                        self.acted_at = Some(Instant::now());
                        SmokeStep::Act(action)
                    }
                    Some(action) => {
                        self.actions.push(action);
                        SmokeStep::Wait
                    }
                    None => {
                        self.step = Step::Acted;
                        SmokeStep::Wait
                    }
                }
            }
            Step::Acted
                if !busy
                    && elapsed >= SETTLE + SHOOT_AFTER
                    && self.acted_at.is_none_or(|at| at.elapsed() >= 2 * STEP)
                    && probe_done =>
            {
                if self.pictures.watch(ctx) {
                    self.step = Step::Watching;
                    return SmokeStep::Wait;
                }
                self.step = Step::Shooting;
                self.pictures.shoot(ctx, &self.out, Arc::clone(&self.saved));
                SmokeStep::Picture
            }
            Step::Watching if self.pictures.watched(ctx) => {
                self.step = Step::Shooting;
                self.pictures.shoot(ctx, &self.out, Arc::clone(&self.saved));
                SmokeStep::Picture
            }
            Step::Shooting => {
                if self.pictures.next(ctx, &self.out, &self.saved) {
                    self.saved.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                }
                SmokeStep::Wait
            }
            _ => SmokeStep::Wait,
        }
    }
}

/// One line on stderr: the scripted run's report.
#[expect(
    clippy::print_stderr,
    reason = "a scripted run reports on stderr; that is how a script reads it"
)]
fn report(line: &str) {
    eprintln!("{line}");
}

pub fn set_bench_busy(ctx: &Context, busy: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("smoke-bench-busy"), busy));
}

pub fn bench_busy(ctx: &Context) -> bool {
    ctx.data(|d| {
        d.get_temp::<bool>(Id::unique("smoke-bench-busy"))
            .unwrap_or(false)
    })
}
