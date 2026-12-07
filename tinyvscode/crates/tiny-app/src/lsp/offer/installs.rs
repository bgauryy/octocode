//! Running installs: their events become notification progress, the Output tab's text, and
//! at the end a ready or failed notification.

use std::collections::VecDeque;

use tiny_lsp::catalog::ServerEntry;
use tiny_lsp::install::{Event, Failure, InstalledCommand};
use tiny_notify::{Level, Notification, Progress, Source};

use super::{
    CANCEL, Effect, Install, LspOffers, MAX_INSTALL_LOG_LINES, OUTPUT, install_key, output_title,
};

/// What one drain of an install's events found.
struct Drained {
    /// The progress changed: the notification needs an update.
    changed: bool,
    /// The output grew: an open Output tab needs a refresh.
    grew: bool,
    /// The install ended.
    done: Option<Result<InstalledCommand, Failure>>,
}

impl LspOffers {
    /// Drains the running installs' events: call it each frame while [`Self::installing`].
    pub(crate) fn poll(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut index = 0;
        while index < self.installs.len() {
            let install = &mut self.installs[index];
            let name = install.server.name.clone();
            let log = self.logs.entry(name.clone()).or_default();
            let drained = drain(install, log);
            if drained.changed && drained.done.is_none() {
                effects.push(Effect::Progress {
                    key: install_key(&name),
                    progress: install.progress.clone(),
                });
            }
            if drained.grew && self.watching.contains(&name) {
                effects.push(Effect::Output {
                    title: output_title(&name),
                    text: join_log(log),
                    focus: false,
                });
            }
            let Some(result) = drained.done else {
                index += 1;
                continue;
            };
            let install = self.installs.remove(index);
            effects.extend(finished(&name, install, result));
        }
        effects
    }
}

/// Takes the install's waiting events: lines go to `log` (the last
/// [`MAX_INSTALL_LOG_LINES`]) and the progress line, sizes to the progress; it stops at the
/// end.
fn drain(install: &mut Install, log: &mut VecDeque<String>) -> Drained {
    let mut drained = Drained {
        changed: false,
        grew: false,
        done: None,
    };
    while let Ok(event) = install.handle.events().try_recv() {
        match event {
            Event::Line(line) => {
                install.progress = with_line(&install.progress, &line);
                if log.len() == MAX_INSTALL_LOG_LINES {
                    log.pop_front();
                }
                log.push_back(line);
                (drained.changed, drained.grew) = (true, true);
            }
            Event::Progress { done, total } => {
                let line = install.progress.line().to_owned();
                install.progress = match total {
                    Some(total) => Progress::Fraction { done, total, line },
                    None => Progress::Indeterminate { line },
                };
                drained.changed = true;
            }
            Event::Done(result) => {
                drained.done = Some(result);
                break;
            }
        }
    }
    drained
}

/// The effects of an install's end: use the server and say it is ready, or say it was
/// cancelled, or why it failed with a button to its output.
fn finished(
    name: &str,
    install: Install,
    result: Result<InstalledCommand, Failure>,
) -> Vec<Effect> {
    let key = install_key(name);
    match result {
        Ok(command) => {
            let files = install
                .keys
                .iter()
                .map(|k| format!(".{k}"))
                .collect::<Vec<_>>()
                .join(" ");
            vec![
                Effect::Use {
                    server: name.to_owned(),
                    keys: install.keys,
                    command: command.command_line(),
                },
                Effect::Post(
                    Notification::new(key, format!("{name} is ready"), Level::Success, Source::Lsp)
                        .body(format!("Started for {files} files.")),
                ),
            ]
        }
        Err(failure) if failure.cancelled => vec![Effect::Post(Notification::new(
            key,
            format!("The install of {name} was cancelled"),
            Level::Info,
            Source::Lsp,
        ))],
        Err(failure) => {
            let mut body = failure.message.clone();
            if let Some(last) = failure.last_lines.last() {
                body = format!("{body}\n{last}");
            }
            vec![Effect::Post(
                Notification::new(
                    key,
                    format!("Could not install {name}"),
                    Level::Error,
                    Source::Lsp,
                )
                .body(body)
                .button(format!("{OUTPUT}{name}"), "Show output", true),
            )]
        }
    }
}

pub(super) fn join_log(lines: &VecDeque<String>) -> String {
    let mut out = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

pub(super) fn progress_notification(server: &ServerEntry, progress: Progress) -> Notification {
    Notification::new(
        install_key(&server.name),
        format!("Installing {}", server.name),
        Level::Info,
        Source::Lsp,
    )
    .progress(progress)
    .button(format!("{CANCEL}{}", server.name), "Cancel", true)
    .button(format!("{OUTPUT}{}", server.name), "Show output", false)
}

fn with_line(progress: &Progress, line: &str) -> Progress {
    let line = line.to_owned();
    match *progress {
        Progress::Fraction { done, total, .. } => Progress::Fraction { done, total, line },
        Progress::Indeterminate { .. } => Progress::Indeterminate { line },
    }
}
