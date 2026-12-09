use super::*;
use crate::editor::files::Editor;

#[test]
fn unicode_selection_and_live_draft_are_sent_and_session_scoped() {
    assert_eq!(excerpt("α\nβγ\nδ", Some((2, 5))), (":L2–L2".into(), "βγ\n"));
    let (_fixture, mut app) = workspace();
    let path = app.root.join("notes.md");
    std::fs::write(&path, "old").unwrap();
    let mut editor = Editor::open(&path).unwrap();
    editor.text = "unsaved 🦀".into();
    app.open_tab(Tab::Editor(editor));
    app.attach_editor_context();
    assert!(app.agent.acp.focus_input);
    assert_eq!(
        app.contextual_prompt("check").unwrap().as_deref(),
        Some("check\n\nAttached editor context: notes.md\nunsaved 🦀")
    );
    app.agent.acp.context.switch(Some("alpha"), Some("beta"));
    assert!(app.contextual_prompt("check").unwrap().is_none());
    app.agent.acp.context.switch(Some("beta"), Some("alpha"));
    assert!(app.contextual_prompt("check").unwrap().is_some());
    app.restricted = true;
    assert!(app.contextual_prompt("check").is_err());
}

fn workspace() -> (tempfile::TempDir, App) {
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-chat-context");
    std::fs::create_dir_all(&scratch).unwrap();
    let fixture = tempfile::tempdir_in(scratch).unwrap();
    let root = fixture.path().join("repo");
    assert!(
        std::process::Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(&root)
            .status()
            .unwrap()
            .success()
    );
    let mut app = App::for_test(fixture.path().join("home"), root, true);
    app.config.agent.protocol = tiny_core::config::AgentProtocol::Acp;
    (fixture, app)
}

#[test]
fn selected_diff_keeps_only_requested_changed_lines_and_their_source_positions() {
    let (_fixture, mut app) = workspace();
    let diff = tiny_core::git::parse_diff(
        "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1 @@\n-old\n+new\n",
    );
    let mut state = crate::scm::diff::DiffState::new(diff);
    state.selected.insert((0, 1));
    app.selected = Some(crate::app::Selected {
        change: tiny_core::git::Change {
            path: "file".into(),
            orig_path: None,
            index: '.',
            worktree: 'M',
            conflicted: false,
        },
        kind: tiny_core::git::DiffKind::Unstaged,
    });
    app.diff = Some(state);
    app.open_tab(Tab::Diff);
    app.attach_editor_context();
    assert_eq!(
        app.contextual_prompt("Review").unwrap().as_deref(),
        Some("Review\n\nAttached editor context: file (diff)\nold — new 1 | +new\n")
    );
}

#[test]
fn unbound_attachment_requires_an_explicit_structured_recipient() {
    let (_fixture, mut app) = workspace();
    app.config.agent.protocol = tiny_core::config::AgentProtocol::Terminal;
    for (id, kind) in [
        ("terminal", tiny_core::config::AgentKind::Terminal),
        ("first", tiny_core::config::AgentKind::Api),
        ("second", tiny_core::config::AgentKind::Api),
    ] {
        app.config.agent.profiles.insert(
            id.into(),
            tiny_core::config::AgentProfile {
                kind,
                ..Default::default()
            },
        );
    }
    let path = app.root.join("active.txt");
    std::fs::write(&path, "workspace text").unwrap();
    app.open_tab(Tab::Editor(Editor::open(&path).unwrap()));
    app.attach_editor_context();
    assert!(app.choosing_context_destination());
    assert!(app.contextual_prompt("check").unwrap().is_none());
    app.choose_context_destination("terminal".into());
    assert!(app.choosing_context_destination());
    app.choose_context_destination("second".into());
    assert!(!app.choosing_context_destination());
    assert_eq!(app.current_profile_name(), Some("second"));
    assert!(app.agent.acp.client.is_none());
    assert!(app.agent.acp.focus_input);
    assert!(
        app.contextual_prompt("check")
            .unwrap()
            .unwrap()
            .ends_with("workspace text")
    );
    app.select_agent_profile("first".into());
    assert!(app.contextual_prompt("check").unwrap().is_none());
}

#[test]
fn whole_viewer_is_a_scoped_reference_and_chip_fits_compact_composer() {
    let (_fixture, mut app) = workspace();
    let path = app.root.join("legacy.txt");
    std::fs::write(&path, b"unsent bytes \xff").unwrap();
    let crate::editor::files::Opened::Viewer(viewer) =
        crate::editor::files::open(&path, None).unwrap()
    else {
        panic!("non-UTF8 is read-only")
    };
    app.open_tab(Tab::Viewer(viewer));
    app.attach_editor_context();
    let prompt = app.contextual_prompt("Please review").unwrap().unwrap();
    assert!(prompt.ends_with("legacy.txt (file reference)\nWorkspace file reference: legacy.txt"));
    for height in [55.0, 500.0] {
        let ctx = tiny_ui::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(175.0, height));
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| app.agent_chat_body(ui),
        )
        .textures_delta
        .clear();
        for name in ["Send", "Remove attached context"] {
            let rect = crate::shell::smoke::button_rect(&ctx, name).unwrap();
            assert!(bounds.contains_rect(rect), "{name}: {rect:?} at {height}");
        }
    }
}

#[test]
fn viewer_image_and_pdf_attachments_stage_native_multimodal_blocks() {
    let (_fixture, mut app) = workspace();
    let png_path = app.root.join("chart.png");
    let png_bytes: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
    std::fs::write(&png_path, png_bytes).unwrap();
    let crate::editor::files::Opened::Viewer(viewer) =
        crate::editor::files::open(&png_path, None).unwrap()
    else {
        panic!("PNG opens as read-only Viewer");
    };
    app.open_tab(Tab::Viewer(viewer));
    app.attach_editor_context();
    assert!(app.contextual_prompt("Inspect chart").unwrap().is_none());
    let (blocks, preview) = app
        .contextual_media_blocks("Inspect chart")
        .unwrap()
        .unwrap();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0]["type"], "image");
    assert_eq!(blocks[0]["mimeType"], "image/png");
    assert_eq!(blocks[1]["text"], "Inspect chart");
    assert_eq!(preview.as_deref(), Some(png_bytes));
}
