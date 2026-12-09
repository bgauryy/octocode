use super::*;

#[test]
fn v6_reject_hunk_reverts_only_middle_hunk_and_preserves_siblings() {
    let before_lines: Vec<String> = (1..=40).map(|i| format!("line_{i:02}\n")).collect();
    let mut after_lines = before_lines.clone();
    after_lines[1] = "line_02_edited_hunk0\n".to_owned();
    after_lines[19] = "line_20_edited_hunk1_a\n".to_owned();
    after_lines.insert(20, "line_20_edited_hunk1_b\n".to_owned());
    after_lines[38] = "line_38_edited_hunk2\n".to_owned();
    let (before, after) = (before_lines.concat(), after_lines.concat());

    let mid = reject_hunk_in_text(&before, &after, 1).expect("hunk 1");
    let mut exp = before_lines;
    exp[1] = "line_02_edited_hunk0\n".to_owned();
    exp[37] = "line_38_edited_hunk2\n".to_owned();
    assert_eq!(mid, exp.concat());
    let r0 = reject_hunk_in_text(&before, &mid, 0).expect("hunk 0");
    assert_eq!(
        reject_hunk_in_text(&before, &r0, 0).as_deref(),
        Some(before.as_str())
    );
    assert!(reject_hunk_in_text(&before, &after, 99).is_none());

    let entry = ReviewFileEntry {
        root: PathBuf::from("/repo"),
        rel_path: "src/lib.rs".to_owned(),
        full_path: PathBuf::from("/repo/src/lib.rs"),
        before_text: before,
        after_text: after,
        collapsed: false,
    };
    let mut rv = MultiBufferReview::new("claude-code", vec![entry]);
    let ctx = tiny_ui::typeface::test_context();
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 480.0));
    let input = egui::RawInput {
        screen_rect: Some(rect),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        ui.allocate_ui(rect.size(), |ui| {
            let _ = rv.show(ui);
        });
    });
    out.textures_delta.clear();
    assert_eq!(rv.targets.len(), 3);
    let got = rv.reject_hunk(0, 1).expect("reject hunk 1");
    assert!(
        matches!(got, MultiReviewAction::RejectHunk { file_idx: 0, hunk_idx: 1, updated_text } if updated_text == mid)
    );
}

#[test]
fn long_changed_lines_scroll_to_both_endings_in_split_and_multi_file_views() {
    let prefix = "\t".repeat(50);
    let old = format!("{prefix}left_end");
    let new = format!("{prefix}rightend");
    let patch = format!("--- a/f\n+++ b/f\n@@ -1 +1 @@\n-{old}\n+{new}\n");
    let mut split = super::super::DiffState::new(tiny_core::git::parse_diff(&patch));
    let mut multi = MultiBufferReview::new(
        "agent",
        vec![ReviewFileEntry {
            root: "/repo".into(),
            full_path: "/repo/f".into(),
            rel_path: "f".into(),
            before_text: old,
            after_text: new,
            collapsed: false,
        }],
    );
    for split_view in [true, false] {
        let ctx = tiny_ui::typeface::test_context();
        let mut endings = Vec::new();
        for frame in 0..12 {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(240.0, 145.0))];
            if frame > 1 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(-5000.0, 0.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(500.0, 300.0))),
                    time: Some(f64::from(frame) / 20.0),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if split_view {
                        super::super::show(
                            ui,
                            &mut split,
                            std::path::Path::new("f"),
                            tiny_core::git::DiffKind::Unstaged,
                            &mut true,
                            &Theme::dark(),
                        );
                    } else {
                        multi.show(ui);
                    }
                },
            );
            output.textures_delta.clear();
            endings = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    let label = text.galley.text();
                    (label.contains("left_end") || label.contains("rightend"))
                        .then_some((text.pos.x + text.galley.size().x, shape.clip_rect))
                })
                .collect();
        }
        assert_eq!(endings.len(), 2, "split={split_view}");
        for (end, clip) in endings {
            assert!(
                clip.x_range().contains(end),
                "split={split_view}: endpoint {end} outside {clip:?}"
            );
        }
    }
}
