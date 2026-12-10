//! The shipped plugin theme uses the same importer and picker as user themes.
#[test]
fn feature_lab_theme_is_selected_after_explicit_copy() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.octocode/tmp/plugin-theme");
    std::fs::create_dir_all(&scratch).unwrap();
    let temp = tempfile::tempdir_in(scratch).unwrap();
    let theme = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugin-all-features/themes/feature-lab.toml");
    let parsed = super::load_theme(&theme).unwrap();
    assert!(parsed.dark);
    assert_eq!(parsed.name, "Feature Lab");
    assert!(
        super::Themes::load(temp.path(), Some(&parsed.name))
            .1
            .is_some()
    );
    std::fs::copy(&theme, temp.path().join("feature-lab.toml")).unwrap();
    let (themes, notice) = super::Themes::load(temp.path(), Some(&parsed.name));
    assert!(notice.is_none(), "{notice:?}");
    let context = egui::Context::default();
    themes.apply(&context);
    assert_eq!(
        context
            .style_of(egui::Theme::Dark)
            .visuals
            .selection
            .bg_fill,
        parsed.visuals().selection.bg_fill
    );
    assert!(
        super::Themes::all(temp.path())
            .iter()
            .any(|t| t.name == parsed.name)
    );
}
