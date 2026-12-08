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
    let ctx = crate::look::typeface::test_context();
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
