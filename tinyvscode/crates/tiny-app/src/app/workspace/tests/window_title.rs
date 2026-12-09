use std::path::PathBuf;

use eframe::egui::{FullOutput, RawInput, ViewportCommand, ViewportId};
use tiny_core::config::{WorkspaceFolderSpec, WorkspaceSpec};

use crate::app::App;

#[test]
fn native_title_follows_cold_warm_and_welcome_workspaces() {
    let assert_title = |mut output: FullOutput, expected: &str| {
        output.textures_delta.clear();
        let title = output.viewport_output[&ViewportId::ROOT]
            .commands
            .iter()
            .rev()
            .find_map(|command| match command {
                ViewportCommand::Title(title) => Some(title.as_str()),
                _ => None,
            });
        assert_eq!(title, Some(expected));
    };

    let base =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-title-tests");
    std::fs::create_dir_all(&base).unwrap();
    let fixture = tempfile::TempDir::new_in(base).unwrap();
    let first = fixture.path().join("first-repo");
    let second = fixture.path().join("second-repo");
    for repo in [&first, &second] {
        assert!(
            std::process::Command::new("git")
                .args(["init", "--quiet"])
                .arg(repo)
                .status()
                .unwrap()
                .success()
        );
    }
    let nested = first.join("src");
    std::fs::create_dir(&nested).unwrap();
    let mut app = App::for_test(fixture.path().join("home"), nested, true);
    let ctx = app.ctx.clone();
    let named = WorkspaceSpec::MultiRoot {
        file: None,
        name: Some("Named workspace".into()),
        folders: vec![
            WorkspaceFolderSpec::new(&first),
            WorkspaceFolderSpec::new(&second),
        ],
    };
    assert_title(
        ctx.run_ui(RawInput::default(), |_| {}),
        "tinyeditor - first-repo",
    );

    for (spec, expected) in [
        (
            WorkspaceSpec::SingleFolder(second),
            "tinyeditor - second-repo",
        ),
        (
            WorkspaceSpec::SingleFolder(first),
            "tinyeditor - first-repo",
        ),
        (named, "tinyeditor - Named workspace"),
        (WorkspaceSpec::NoWorkspace, "tinyeditor"),
    ] {
        assert_title(
            ctx.run_ui(RawInput::default(), |_| app.switch_workspace(spec.clone())),
            expected,
        );
    }
}
