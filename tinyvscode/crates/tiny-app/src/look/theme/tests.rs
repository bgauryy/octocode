use super::themes::BUNDLED;
use super::*;

const VSCODE: &str = r##"{
    // A comment, as VS Code allows.
    "name": "Night Owl-ish",
    "type": "dark",
    "colors": {
        "editor.background": "#011627",
        "editor.foreground": "#d6deeb",
        "sideBar.background": "#010e1a", /* block comment */
        "focusBorder": "#7e57c2",
        "terminal.ansiRed": "#ef5350",
        "terminal.ansiBrightWhite": "#fff",
        "statusBar.background": "#011627",
    },
    "tokenColors": [{ "scope": "comment", "settings": { "foreground": "#637777" } },],
}"##;

#[test]
fn vscode_theme_maps_window_and_terminal_colors() {
    let theme = Theme::from_vscode(VSCODE, "file-name").unwrap();
    assert_eq!(theme.name, "Night Owl-ish");
    assert!(theme.dark);
    assert_eq!(theme.background, Color32::from_rgb(0x01, 0x16, 0x27));
    assert_eq!(theme.panel, Color32::from_rgb(0x01, 0x0e, 0x1a));
    assert_eq!(theme.text, Color32::from_rgb(0xd6, 0xde, 0xeb));
    assert_eq!(theme.accent, Color32::from_rgb(0x7e, 0x57, 0xc2));
    assert_eq!(
        theme.terminal.ansi[1],
        rgb(Color32::from_rgb(0xef, 0x53, 0x50))
    );
    assert_eq!(theme.terminal.ansi[15], rgb(Color32::WHITE));
    // Not set by the file: the built-in dark values.
    assert_eq!(theme.terminal.ansi[2], Palette::DARK.ansi[2]);
    assert_eq!(theme.removed, Theme::dark().removed);
    // The terminal follows the side bar and the text when the file is silent.
    assert_eq!(theme.terminal.background, rgb(theme.panel));
}

#[test]
fn vscode_theme_without_a_type_is_judged_by_its_background() {
    let light = r##"{ "colors": { "editor.background": "#fafafa" } }"##;
    let theme = Theme::from_vscode(light, "paper").unwrap();
    assert!(!theme.dark);
    assert_eq!(theme.name, "paper");
    assert_eq!(theme.text, Theme::light().text);
    assert!(Theme::from_vscode("{}", "x").is_err());
}

#[test]
fn toml_theme_and_its_errors() {
    let text = r##"
        name = "Mine"
        background = "#101010"
        accent = "#ff8800"
        [terminal]
        red = "#ff0000"
        foreground = "#eeeeee"
    "##;
    let theme = Theme::from_toml(text, "file").unwrap();
    assert!(theme.dark, "a dark background makes a dark theme");
    assert_eq!(theme.accent, Color32::from_rgb(0xff, 0x88, 0x00));
    assert_eq!(theme.terminal.ansi[1], rgb(Color32::from_rgb(255, 0, 0)));
    assert_eq!(
        theme.terminal.foreground,
        rgb(Color32::from_rgb(0xee, 0xee, 0xee))
    );

    let err = format!(
        "{:#}",
        Theme::from_toml("accent = \"blue\"", "f").unwrap_err()
    );
    assert!(err.contains("`accent` is not a color"), "{err}");
    let err = format!(
        "{:#}",
        Theme::from_toml("[terminal]\npink = \"#fff\"", "f").unwrap_err()
    );
    assert!(err.contains("terminal.pink"), "{err}");
}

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
}

#[test]
fn jsonc_keeps_strings_and_drops_comments_and_trailing_commas() {
    let plain = tiny_config::strip_jsonc(
        r#"{ "a": "// not a comment, }", /* x */ "b": [1, 2, ], } // end"#,
    );
    let value: serde_json::Value = serde_json::from_str(&plain).unwrap();
    assert_eq!(value["a"], "// not a comment, }");
    assert_eq!(value["b"][1], 2);
}

/// Every color of `theme` reaches its floor on both surfaces it is drawn on.
fn assert_readable(theme: &Theme) {
    use super::legible::{MARK_CONTRAST, TEXT_CONTRAST};
    let name = &theme.name;
    for surface in [theme.background, theme.panel] {
        for (color, floor, what) in [
            (theme.text, TEXT_CONTRAST, "text"),
            (theme.weak_text, TEXT_CONTRAST, "weak text"),
            (theme.accent, MARK_CONTRAST, "accent"),
            (theme.added, MARK_CONTRAST, "added"),
            (theme.removed, MARK_CONTRAST, "removed"),
            (theme.modified, MARK_CONTRAST, "modified"),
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
}

#[test]
fn a_low_contrast_theme_file_is_lifted_to_the_floors() {
    // Gray on gray, accent on its own panel: everything under the floors as written.
    let text = "name = \"Murky\"\ndark = true\nbackground = \"#202020\"\npanel = \"#222222\"\n\
                text = \"#dddddd\"\nweak_text = \"#444444\"\naccent = \"#2a2a40\"\n\
                added = \"#203020\"\nremoved = \"#302020\"\nmodified = \"#303020\"\n";
    let theme = Theme::from_toml(text, "").unwrap();
    assert_readable(&theme);
}

#[test]
fn every_bundled_theme_loads_and_is_readable() {
    let mut names = Vec::new();
    for text in BUNDLED {
        let theme = Theme::from_toml(text, "").unwrap_or_else(|err| panic!("{err:#}\n{text}"));
        assert!(!theme.name.is_empty());
        assert_readable(&theme);
        let name = &theme.name;
        assert_ne!(theme.background, theme.panel, "{name}: two surfaces");
        names.push(theme.name);
    }
    names.sort();
    names.dedup();
    assert_eq!(
        names.len(),
        BUNDLED.len(),
        "every bundled theme has its own name"
    );

    // Bundled themes are found by name, and listed after the user's own.
    let dir = tempfile::TempDir::new().unwrap();
    let (themes, notice) = Themes::load(dir.path(), Some("nord"));
    assert_eq!(notice, None);
    assert_eq!(themes.active(false).name, "Nord");
    let listed = Themes::all(dir.path());
    assert_eq!(listed.len(), 2 + BUNDLED.len());
    let mut themes = themes;
    themes.choose(listed[1].clone());
    assert_eq!(themes.active(true).name, "Light");
}

#[test]
fn themes_are_found_by_name_or_file_name() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("owl-color-theme.json"), VSCODE).unwrap();
    std::fs::write(dir.path().join("broken.toml"), "accent = 3").unwrap();

    let (themes, notice) = Themes::load(dir.path(), None);
    assert_eq!(notice, None);
    assert_eq!(themes.active(true).name, "Dark");
    assert_eq!(themes.active(false).name, "Light");

    for wanted in ["night owl-ish", "owl-color-theme"] {
        let (themes, notice) = Themes::load(dir.path(), Some(wanted));
        assert_eq!(notice, None, "{wanted}");
        // A chosen theme is used whatever the system mode is.
        assert_eq!(themes.active(false).name, "Night Owl-ish");
    }
    let (themes, _) = Themes::load(dir.path(), Some("LIGHT"));
    assert_eq!(themes.active(true).name, "Light");

    let (themes, notice) = Themes::load(dir.path(), Some("missing"));
    assert!(notice.unwrap().contains("`missing` was not found"));
    assert_eq!(themes.active(true).name, "Dark");
    let (_, notice) = Themes::load(dir.path(), Some("broken"));
    assert!(notice.unwrap().contains("broken.toml"));
}
