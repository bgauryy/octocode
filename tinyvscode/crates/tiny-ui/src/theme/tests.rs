use super::*;

#[test]
fn colors_with_alpha_are_flattened_over_the_background() {
    assert_eq!(
        parse_color("#ffffff80", Color32::BLACK),
        Some(Color32::from_rgb(128, 128, 128))
    );
    assert_eq!(
        parse_color("#abc", Color32::BLACK),
        Some(Color32::from_rgb(0xaa, 0xbb, 0xcc))
    );
    assert_eq!(parse_color("red", Color32::BLACK), None);
    assert_eq!(parse_color("#12345", Color32::BLACK), None);
    assert!(is_dark(Color32::from_rgb(0x10, 0x10, 0x10)));
    assert!(!is_dark(Color32::from_rgb(0xfa, 0xfa, 0xfa)));
}

/// Every color of `theme` reaches its floor on both surfaces it is drawn on.
fn assert_readable(theme: &Theme) {
    let name = &theme.name;
    for surface in [theme.background, theme.panel] {
        for (color, floor, what) in [
            (theme.text, TEXT_CONTRAST, "text"),
            (theme.weak_text, TEXT_CONTRAST, "weak text"),
            (theme.accent, MARK_CONTRAST, "accent"),
            (theme.added, MARK_CONTRAST, "added"),
            (theme.removed, MARK_CONTRAST, "removed"),
            (theme.modified, MARK_CONTRAST, "modified"),
            (theme.ai, MARK_CONTRAST, "ai"),
        ] {
            let ratio = contrast(color, surface);
            assert!(
                ratio >= floor,
                "{name}: {what} is {ratio:.2}:1, under {floor}:1"
            );
        }
    }
    assert!(
        contrast(theme.on_accent(), theme.accent) >= TEXT_CONTRAST,
        "{name}: the commit button's text on the accent"
    );
}

#[test]
fn built_in_themes_are_readable() {
    assert_readable(&Theme::dark());
    assert_readable(&Theme::light());
    assert!(Theme::dark().visuals().dark_mode);
    assert!(!Theme::light().visuals().dark_mode);
}

/// The app's mark shows on the background of a dark and of a light theme, and is fainter
/// than the faintest text there.
#[test]
fn the_watermark_shows_and_recedes_behind_text() {
    for theme in [Theme::dark(), Theme::light()] {
        let mark = contrast(theme.watermark(), theme.background);
        let name = &theme.name;
        assert!(mark > 1.2, "{name}: the mark is {mark:.2}:1");
        assert!(
            mark < contrast(theme.weak_text, theme.background),
            "{name}: the mark is {mark:.2}:1, as strong as text"
        );
    }
}

#[test]
fn low_contrast_theme_is_lifted_to_the_floors() {
    let mut murky = Theme::base(true);
    murky.name = "Murky".to_owned();
    murky.background = Color32::from_rgb(0x20, 0x20, 0x20);
    murky.panel = Color32::from_rgb(0x22, 0x22, 0x22);
    murky.text = Color32::from_rgb(0xdd, 0xdd, 0xdd);
    murky.weak_text = Color32::from_rgb(0x44, 0x44, 0x44);
    murky.accent = Color32::from_rgb(0x2a, 0x2a, 0x40);
    murky.added = Color32::from_rgb(0x20, 0x30, 0x20);
    murky.removed = Color32::from_rgb(0x30, 0x20, 0x20);
    murky.modified = Color32::from_rgb(0x30, 0x30, 0x20);
    murky.ai = Color32::from_rgb(0x28, 0x20, 0x30);
    assert_readable(&murky.legible());
}
