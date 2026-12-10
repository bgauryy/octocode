//! Multi-step scripted actions (`TINYEDITOR_SMOKE_ACTION`).

use std::path::Path;
use std::time::Instant;

use tiny_core::config::WorkspaceSpec;
use tiny_core::notify::{Notification, Source};

use crate::shell::notify_view::NeverChoices;

use super::super::App;
use super::super::actions::Action;
use super::super::tabs::{SideView, Tab};
use super::Scripted;

impl App {
    fn scripted_live_debugger(&mut self, argument: &str) -> Scripted {
        let config: serde_json::Value = serde_json::from_str(argument).unwrap_or_default();
        let source = config["source"].as_str().unwrap_or("main.js");
        let line = config["line"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(2);
        self.ui_state.debugger.command = "javascript".into();
        self.ui_state.debugger.arguments = if config["arguments"].is_object() {
            config["arguments"].to_string()
        } else {
            serde_json::json!({"program":self.root.join("main.js")}).to_string()
        };
        self.debug_breakpoint_at(&self.root.join(source), line);
        Scripted::Act(Action::DebugStartContinue)
    }
    /// `chat-mode:tiny` or `chat-mode:cli`: the right panel's switch, as a click would set it.
    pub(super) fn scripted_chat_mode(&mut self, argument: &str) -> Scripted {
        use crate::agent::mode_switch::ChatMode;
        self.set_chat_mode(if argument == "cli" {
            ChatMode::Cli
        } else {
            ChatMode::TinyAgent
        });
        self.show_agent_panel = true;
        Scripted::Done
    }

    /// `cli-send:<executable>:<prompt>`: a new CLI session on that CLI sends the prompt.
    pub(super) fn scripted_cli_send(&mut self, argument: &str) -> Scripted {
        use tiny_core::agent::cli::headless::Provider;
        let (executable, prompt) = argument.split_once(':').unwrap_or(("claude", argument));
        let provider = Provider::ALL
            .into_iter()
            .find(|p| p.executable() == executable)
            .unwrap_or(Provider::Claude);
        self.agent.cli_chat.new_session(provider);
        prompt.clone_into(&mut self.agent.cli_chat.active_mut().draft);
        self.send_cli_chat();
        Scripted::Done
    }
    fn scripted_acp_wait(&mut self) -> Scripted {
        if self.agent.acp.phase != crate::agent::AcpPhase::Idle
            && let Some(smoke) = &mut self.smoke
        {
            smoke.repeat_action("acp-wait");
        }
        Scripted::Done
    }

    pub(super) fn scripted_step(&mut self, name: &str, argument: &str) -> Scripted {
        match name {
            "debugger-live" => self.scripted_live_debugger(argument),
            "debugger" => {
                self.ui_state.debugger.help = argument == "help";
                self.ui_state.debugger.configure = argument == "settings";
                if argument == "output" {
                    return Scripted::Act(Action::ShowDebugConsole);
                }
                Scripted::Act(Action::ShowDebugger)
            }
            "definition" => {
                let line: usize = argument.parse().unwrap_or(1);
                if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) {
                    editor.cursor = Some(
                        editor
                            .text
                            .split_inclusive('\n')
                            .take(line.saturating_sub(1))
                            .map(|line| line.chars().count())
                            .sum(),
                    );
                }
                Scripted::Act(Action::GoToDefinition)
            }
            "show-commit" => match self.commits.first() {
                Some(commit) => Scripted::Act(Action::ShowCommit {
                    hash: commit.hash.clone(),
                    subject: commit.subject.clone(),
                }),
                None => self.scripted_failed("there is no commit to show"),
            },
            "commit" => {
                argument.clone_into(&mut self.commit_message);
                Scripted::Act(Action::Commit)
            }
            "plugin" => self.scripted_plugin(argument),
            "menu" => {
                self.open_scripted_menu(argument);
                Scripted::Done
            }
            "notify-demo" => {
                self.notify_demo();
                Scripted::Done
            }
            "tree-double" => {
                self.show_sidebar = true;
                self.side_view = SideView::Files;
                crate::editor::files::double_click_scripted(&self.ctx, &self.root.join(argument));
                Scripted::Done
            }
            "edit" => {
                if let Some(Tab::Editor(editor)) = self.tabs.get_mut(self.active_tab) {
                    editor.text.push_str(&argument.replace("\\n", "\n"));
                    editor.typed(Instant::now());
                }
                Scripted::Done
            }
            "choose" => self.scripted_choice(argument),
            "name" => self
                .overlay
                .as_mut()
                .and_then(|prompt| prompt.type_name(argument))
                .map_or(Scripted::Done, Scripted::Act),
            "select-text" => {
                let range = argument
                    .split_once(':')
                    .and_then(|(start, end)| Some((start.parse().ok()?, end.parse().ok()?)));
                if let (Some((start, end)), Some(Tab::Editor(editor))) =
                    (range, self.tabs.get(self.active_tab))
                    && let Some(widget) = editor.view.widget
                {
                    crate::editor::view::select(&self.ctx, widget, start, end);
                }
                Scripted::Done
            }
            "type" => {
                if let Some(tab) = self.terminals.get(self.active_terminal) {
                    tab.terminal
                        .write(argument.replace("\\n", "\r").into_bytes());
                }
                Scripted::Done
            }
            "chat-demo" => {
                self.chat_demo(argument);
                Scripted::Done
            }
            "acp-prompt" => {
                self.send_acp_prompt(argument);
                Scripted::Done
            }
            "switch-workspace" => match WorkspaceSpec::from_open_target(Path::new(argument)) {
                Ok(spec) => Scripted::Act(Action::SwitchWorkspace(spec)),
                Err(err) => self.scripted_failed(format!("{err:#}")),
            },
            "add-folder" => {
                self.add_folder_to_workspace(Path::new(argument));
                Scripted::Done
            }
            _ => self.scripted_external(name, argument),
        }
    }

    fn scripted_external(&mut self, name: &str, argument: &str) -> Scripted {
        match name {
            "acp-wait" => self.scripted_acp_wait(),
            "await-button" => {
                if crate::shell::smoke::button_rect(&self.ctx, argument).is_none()
                    && let Some(smoke) = &mut self.smoke
                {
                    smoke.repeat_action(&format!("await-button:{argument}"));
                }
                Scripted::Done
            }
            "disk-write" => {
                if let Some((rel, text)) = argument.split_once('=') {
                    let _ = std::fs::write(self.root.join(rel), text.replace("\\n", "\n"));
                    self.check_disk();
                }
                Scripted::Done
            }
            "disk-rm" => {
                let _ = std::fs::remove_file(self.root.join(argument));
                self.check_disk();
                Scripted::Done
            }
            "search-overlap" => {
                if let Some((first, second)) = argument.split_once('|') {
                    self.search_for(first.to_owned());
                    self.search_for(second.to_owned());
                }
                Scripted::Done
            }
            "typing-load" => {
                let count = argument.parse().unwrap_or(60);
                self.start_typing_load(count);
                Scripted::Done
            }
            "resource-cycles" => {
                let cycles = argument.parse().unwrap_or(6);
                self.start_resource_cycles(cycles);
                Scripted::Done
            }
            _ => Scripted::Unknown,
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "scripted failures must fail the capture audit"
    )]
    fn scripted_failed(&mut self, problem: impl Into<String>) -> Scripted {
        let problem = problem.into();
        eprintln!("tinyeditor: smoke: FAILED {problem}");
        self.notify(problem, true);
        Scripted::Done
    }

    fn scripted_plugin(&mut self, argument: &str) -> Scripted {
        let found = self.plugins.iter().enumerate().find_map(|(index, plugin)| {
            let command = plugin
                .commands()
                .iter()
                .find(|command| command.id == argument)?;
            Some((index, format!("{}: {}", plugin.name(), command.title)))
        });
        match found {
            Some((plugin, title)) => Scripted::Act(Action::RunPlugin {
                plugin,
                command: argument.to_owned(),
                title,
            }),
            None => self.scripted_failed(format!("no plugin command {argument}")),
        }
    }

    fn scripted_choice(&mut self, argument: &str) -> Scripted {
        let found = self.menu.as_ref().and_then(|open| {
            open.items
                .iter()
                .find(|item| item.title == argument && item.disabled.is_none())
        });
        match found {
            Some(item) => {
                let action = item.action.clone();
                self.menu = None;
                Scripted::Act(action)
            }
            None => self.scripted_failed(format!("no menu entry {argument} to choose")),
        }
    }

    fn notify_demo(&mut self) {
        self.notify("Saved src/lib.rs", false);
        let demo = Notification::new(
            "smoke.demo",
            "Installing rust-analyzer",
            tiny_core::notify::Level::Info,
            Source::App,
        )
        .body("Downloading the release for this platform into ~/.tinyeditor/servers/")
        .button("smoke.output", "Show Output", true)
        .button("smoke.cancel", "Cancel", true)
        .progress(tiny_core::notify::Progress::Fraction {
            done: 42,
            total: 100,
            line: "rust-analyzer-aarch64-apple-darwin.gz: 4.2 of 10 MB".to_owned(),
        });
        let never = NeverChoices(self.store.as_deref());
        self.notifications.center.post(demo, &never);
    }
}
