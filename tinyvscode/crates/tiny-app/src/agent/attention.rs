//! A chat the user is not looking at says when it needs them: a turn finished, failed or
//! waits for an approval. While the window is in the background the system's notifications
//! say it (`[agent] notify_when_unfocused`); while it is in front, the notification center
//! does, for a chat that is not on show.
use std::process::{Command, Stdio};

use tiny_core::agent::acp::AcpEvent;

use crate::app::App;

/// What a chat has to say, as a title and a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attention {
    pub title: String,
    pub body: String,
}

/// Where it is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    System,
    Center,
    Nowhere,
}

/// What `event` asks of the user, if anything. A stop the user asked for says nothing.
pub(crate) fn of(event: &AcpEvent, chat: &str) -> Option<Attention> {
    let body = match event {
        AcpEvent::TurnFinished { stop_reason, .. } => match stop_reason.as_str() {
            "end_turn" | "stop_sequence" => "Finished its turn.".to_owned(),
            "cancelled" => return None,
            other => format!("Stopped early ({other})."),
        },
        AcpEvent::PermissionRequest { title, .. } => format!("Needs your approval: {title}"),
        AcpEvent::Error(error) | AcpEvent::ModelError { message: error, .. } => {
            format!("Failed: {error}")
        }
        _ => return None,
    };
    Some(Attention {
        title: chat.to_owned(),
        body,
    })
}

/// Where to say it: the system while the window is in the background (when allowed), the
/// notification center for a chat that is not on show, and nowhere for the chat in view.
pub(crate) fn route(focused: bool, shown: bool, system_allowed: bool) -> Route {
    match (focused, shown) {
        (false, _) if system_allowed => Route::System,
        (false, _) | (true, false) => Route::Center,
        (true, true) => Route::Nowhere,
    }
}

/// Text for a notifier: control characters (newlines too) as spaces, at most `limit`
/// characters, and never a leading `-` a notifier could read as one of its options.
fn plain(text: &str, limit: usize) -> String {
    let kept: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect();
    let kept = kept.trim();
    if kept.starts_with('-') {
        format!(" {kept}")
    } else {
        kept.to_owned()
    }
}

/// The macOS notifier. The script is a constant; the title and line reach it only as its
/// `argv`, so nothing in them is ever read as `AppleScript`.
fn osascript(title: &str, body: &str) -> Command {
    let mut command = Command::new("osascript");
    command.args([
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
    ]);
    command.arg(title).arg(body);
    command
}

/// The Windows notifier. The script is a constant; the title and line reach it only through
/// the environment, so nothing in them is ever read as PowerShell.
fn powershell(title: &str, body: &str) -> Command {
    const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; \
        $n = New-Object System.Windows.Forms.NotifyIcon; \
        $n.Icon = [System.Drawing.SystemIcons]::Information; $n.Visible = $true; \
        $n.ShowBalloonTip(5000, $env:TINYEDITOR_NOTIFY_TITLE, $env:TINYEDITOR_NOTIFY_BODY, 'Info'); \
        Start-Sleep -Seconds 6; $n.Dispose()";
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT]);
    command
        .env("TINYEDITOR_NOTIFY_TITLE", title)
        .env("TINYEDITOR_NOTIFY_BODY", body);
    command
}

/// The Linux notifier: the title and line are its arguments, after `--`, with no shell.
fn notify_send(title: &str, body: &str) -> Command {
    let mut command = Command::new("notify-send");
    command.arg("--").arg(title).arg(body);
    command
}

/// The notifier of this system for `attention`, with its text made plain.
fn notifier(attention: &Attention) -> Command {
    let (title, body) = (plain(&attention.title, 200), plain(&attention.body, 200));
    if cfg!(target_os = "macos") {
        osascript(&title, &body)
    } else if cfg!(target_os = "windows") {
        powershell(&title, &body)
    } else {
        notify_send(&title, &body)
    }
}

/// Hands `attention` to the system's notifications on a worker; a missing notifier is quiet.
fn system(attention: Attention) {
    let _ = std::thread::Builder::new()
        .name("chat-attention".into())
        .spawn(move || {
            let _ = notifier(&attention)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
}

fn drawn_id(connection: u64, slot: usize) -> egui::Id {
    egui::Id::unique(("chat-drawn", connection, slot))
}

impl App {
    /// The composer of chat slot `slot` was drawn this frame: the chat is on show.
    pub(in crate::agent) fn chat_drawn(&self, slot: usize) {
        let frame = self.ctx.cumulative_frame_nr();
        let id = drawn_id(self.agent.acp.connection_id, slot);
        self.ctx.data_mut(|data| data.insert_temp(id, frame));
    }

    fn chat_shown(&self, slot: usize) -> bool {
        let id = drawn_id(self.agent.acp.connection_id, slot);
        let drawn = self.ctx.data(|data| data.get_temp::<u64>(id));
        let now = self.ctx.cumulative_frame_nr();
        slot == self.agent.acp.active_slot
            && drawn.is_some_and(|frame| now.saturating_sub(frame) <= 2)
    }

    /// Tells the user what `event` of chat slot `slot` asks of them, where they will see it.
    pub(in crate::agent) fn chat_attention(&mut self, slot: usize, event: &AcpEvent) {
        let name = self.attention_name(slot);
        let Some(attention) = of(event, &name) else {
            return;
        };
        let focused = self
            .ctx
            .input(|input| input.viewport().focused.unwrap_or(true));
        let allowed = self.config.agent.notify_when_unfocused;
        match route(focused, self.chat_shown(slot), allowed) {
            Route::System => system(attention),
            Route::Center => {
                let error = matches!(event, AcpEvent::Error(_) | AcpEvent::ModelError { .. });
                self.notify(format!("{} · {}", attention.title, attention.body), error);
            }
            Route::Nowhere => {}
        }
    }

    /// The chat's name for a notification: its session title, else its agent.
    fn attention_name(&mut self, slot: usize) -> String {
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return "Chat".to_owned();
        };
        let title = s
            .session_id
            .as_deref()
            .and_then(|id| s.sessions.iter().find(|row| row.id == id))
            .map(|row| row.title.clone());
        let agent = s.capabilities.agent_name.clone();
        let name = title
            .or_else(|| (!agent.is_empty()).then_some(agent))
            .unwrap_or_else(|| "Chat".to_owned());
        // A chat of a profile that is not on show says which profile it belongs to.
        match self.background_profile() {
            Some(profile) => format!("{profile} · {name}"),
            None => name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Route, notify_send, of, osascript, plain, powershell, route};

    const HOSTILE: [&str; 5] = [
        "’; Start-Process calc; ’",
        "\" & do shell script \"touch /tmp/x\" & \"",
        "$(touch /tmp/x)",
        "'; Start-Process calc; '",
        "-e do shell script \"id\"",
    ];

    fn args(command: &std::process::Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn agent_text_reaches_every_notifier_as_a_literal_argument_never_as_script() {
        for text in HOSTILE {
            let title = plain(text, 120);
            let mac = args(&osascript(&title, "body"));
            assert_eq!(
                mac[..6],
                [
                    "-e",
                    "on run argv",
                    "-e",
                    "display notification (item 2 of argv) with title (item 1 of argv)",
                    "-e",
                    "end run"
                ]
            );
            assert_eq!(mac[6], title, "the title is argv, not script");
            assert!(!mac[6].starts_with('-'), "never read as an option");
            let win = powershell(&title, "body");
            assert!(
                args(&win).iter().all(|arg| !arg.contains(text)),
                "not in -Command"
            );
            let envs: Vec<_> = win
                .get_envs()
                .map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned)))
                .collect();
            assert!(envs.iter().any(|(k, v)| k == "TINYEDITOR_NOTIFY_TITLE"
                && v.as_deref() == Some(std::ffi::OsStr::new(&title))));
            let linux = args(&notify_send(&title, "body"));
            assert_eq!(linux, ["--", title.as_str(), "body"]);
        }
    }

    #[test]
    fn notifier_text_has_no_control_characters_and_a_bound() {
        assert_eq!(plain("a\nb\u{7}c", 10), "a b c");
        assert_eq!(plain(&"x".repeat(500), 120).len(), 120);
        assert_eq!(plain("-flag", 10), " -flag");
    }
    use tiny_core::agent::acp::AcpEvent;

    fn finished(reason: &str) -> AcpEvent {
        AcpEvent::TurnFinished {
            session_id: "s".into(),
            stop_reason: reason.into(),
            usage: None,
        }
    }

    #[test]
    fn a_finish_a_failure_and_an_approval_ask_for_the_user_and_a_stop_does_not() {
        assert_eq!(
            of(&finished("end_turn"), "Fix").unwrap().body,
            "Finished its turn."
        );
        assert!(
            of(&finished("max_tokens"), "Fix")
                .unwrap()
                .body
                .contains("max_tokens")
        );
        assert!(of(&finished("cancelled"), "Fix").is_none());
        assert!(
            of(&AcpEvent::Error("529".into()), "Fix")
                .unwrap()
                .body
                .starts_with("Failed")
        );
        assert!(of(&AcpEvent::Authenticated, "Fix").is_none());
    }

    #[test]
    fn the_system_speaks_only_for_a_background_window_and_only_when_allowed() {
        assert_eq!(route(false, true, true), Route::System);
        assert_eq!(route(false, true, false), Route::Center);
        assert_eq!(route(true, false, true), Route::Center);
        assert_eq!(route(true, true, true), Route::Nowhere);
    }
}

#[cfg(test)]
mod app_tests {
    use crate::app::App;
    use tiny_core::agent::acp::AcpEvent;

    fn posted(app: &App) -> Vec<String> {
        app.notifications
            .center
            .visible()
            .map(|n| n.title.clone())
            .collect()
    }

    #[test]
    fn a_chat_not_on_show_tells_the_center_and_the_chat_in_view_says_nothing() {
        let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.config.agent.notify_when_unfocused = false;
        app.agent.acp.session_id = Some("s1".into());
        app.agent.acp.sessions = vec![tiny_core::agent::acp::SessionSummary {
            plan_progress: None,
            id: "s1".into(),
            title: "Release build".into(),
            updated_at: None,
            updated_at_unix: None,
        }];
        let finished = || AcpEvent::TurnFinished {
            session_id: "s1".into(),
            stop_reason: "end_turn".into(),
            usage: None,
        };
        let before = posted(&app).len();
        app.on_acp_event(finished());
        let titles = posted(&app);
        assert_eq!(titles.len(), before + 1, "{titles:?}");
        assert!(titles.last().unwrap().contains("Release build"));
        app.chat_drawn(0);
        app.on_acp_event(finished());
        assert_eq!(
            posted(&app).len(),
            before + 1,
            "the chat in view says nothing"
        );
    }
}
