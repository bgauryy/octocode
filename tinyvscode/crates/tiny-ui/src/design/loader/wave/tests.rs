use super::*;
use egui::{RawInput, Shape};

#[test]
fn reduced_motion_keeps_an_indeterminate_mark_and_exposes_its_meaning() {
    let ctx = crate::typeface::test_context();
    ctx.enable_accesskit();
    ctx.global_style_mut(|style| style.animation_time = 0.0);
    let mut bounds = Vec::new();
    for time in [0.0, 1.0, 2.0] {
        let mut output = ctx.run_ui(
            RawInput {
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                stream_bar(ui, (Color32::BLUE, Color32::WHITE), None);
            },
        );
        output.textures_delta.clear();
        let marks: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
                _ => None,
            })
            .collect();
        assert!(
            !marks.is_empty(),
            "reduced motion must retain the activity mark"
        );
        bounds.push(marks);
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        assert!(tree.nodes.iter().any(
            |(_, n)| n.role() == egui::Role::ProgressIndicator && n.label() == Some("Working")
        ));
        output.drop_without_applying_deltas();
    }
    assert_eq!(bounds[0], bounds[2]);
}
