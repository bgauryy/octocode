//! The themes in use and the ones to pick from: built in, bundled and the user's files.

use std::path::Path;

use egui::Context;
use tiny_ui::theme::Theme;

use super::{from_toml, load_theme};

/// Themes that ship in the binary, in this app's TOML format. See `themes/README.md` for
/// where each palette comes from.
pub(super) const BUNDLED: [&str; 13] = [
    include_str!("../../../themes/catppuccin-latte.toml"),
    include_str!("../../../themes/catppuccin-mocha.toml"),
    include_str!("../../../themes/dark-2017.toml"),
    include_str!("../../../themes/dracula.toml"),
    include_str!("../../../themes/github-dark.toml"),
    include_str!("../../../themes/github-light.toml"),
    include_str!("../../../themes/gruvbox-dark.toml"),
    include_str!("../../../themes/monokai.toml"),
    include_str!("../../../themes/nord.toml"),
    include_str!("../../../themes/one-dark.toml"),
    include_str!("../../../themes/solarized-dark.toml"),
    include_str!("../../../themes/solarized-light.toml"),
    include_str!("../../../themes/tokyo-night.toml"),
];

fn bundled() -> impl Iterator<Item = Theme> {
    // Each file is checked by a test, so one that does not parse cannot ship.
    BUNDLED
        .iter()
        .filter_map(|text| from_toml(text, "bundled").ok())
}

/// The files of the themes folder, in name order.
fn theme_files(themes_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(themes_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

/// The themes in use: one per kind for "follow the system", or the one the user chose.
pub struct Themes {
    dark: Theme,
    light: Theme,
    chosen: Option<Theme>,
}

impl Themes {
    /// Resolves the configured theme name. `None` follows the system's light or dark mode.
    /// The second value is a notice when the name was not found or its file did not load.
    pub fn load(themes_dir: &Path, wanted: Option<&str>) -> (Self, Option<String>) {
        let mut themes = Self {
            dark: Theme::dark(),
            light: Theme::light(),
            chosen: None,
        };
        let Some(wanted) = wanted.map(str::trim).filter(|name| !name.is_empty()) else {
            return (themes, None);
        };
        for built_in in [Theme::dark(), Theme::light()] {
            if built_in.name.eq_ignore_ascii_case(wanted) {
                themes.chosen = Some(built_in);
                return (themes, None);
            }
        }
        let mut problem = None;
        for file in theme_files(themes_dir) {
            let stem_matches = file
                .file_stem()
                .is_some_and(|stem| stem.to_string_lossy().eq_ignore_ascii_case(wanted));
            match load_theme(&file) {
                Ok(theme) if stem_matches || theme.name.eq_ignore_ascii_case(wanted) => {
                    themes.chosen = Some(theme);
                    return (themes, None);
                }
                // Only a file the user plainly meant is worth a notice.
                Err(err) if stem_matches => problem = Some(format!("{err:#}")),
                Ok(_) | Err(_) => {}
            }
        }
        // A file of the user's with a bundled theme's name wins, so it is looked for first.
        if let Some(theme) = bundled().find(|theme| theme.name.eq_ignore_ascii_case(wanted)) {
            themes.chosen = Some(theme);
            return (themes, None);
        }
        let notice = problem.unwrap_or_else(|| {
            format!(
                "Theme `{wanted}` was not found in {}; using the default",
                themes_dir.display()
            )
        });
        (themes, Some(notice))
    }

    /// Every theme there is, for the picker: the two built in, the user's files, then the
    /// bundled ones. A name that occurs twice is listed once, the first one winning, as
    /// [`Themes::load`] would pick it.
    pub fn all(themes_dir: &Path) -> Vec<Theme> {
        let mut themes = vec![Theme::dark(), Theme::light()];
        let own = theme_files(themes_dir)
            .into_iter()
            .filter_map(|file| load_theme(&file).ok());
        for theme in own.chain(bundled()) {
            if !themes
                .iter()
                .any(|known| known.name.eq_ignore_ascii_case(&theme.name))
            {
                themes.push(theme);
            }
        }
        themes
    }

    /// Uses this theme whatever the system's light or dark mode is.
    pub fn choose(&mut self, theme: Theme) {
        self.chosen = Some(theme);
    }

    /// Gives egui the looks and the light-or-dark choice.
    pub fn apply(&self, ctx: &Context) {
        ctx.set_visuals_of(egui::Theme::Dark, self.dark.visuals());
        ctx.set_visuals_of(egui::Theme::Light, self.light.visuals());
        match &self.chosen {
            Some(theme) => {
                let kind = if theme.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                };
                ctx.set_visuals_of(kind, theme.visuals());
                ctx.set_theme(kind);
            }
            None => ctx.set_theme(egui::ThemePreference::System),
        }
    }

    /// The theme on show, given whether egui is in dark mode right now.
    pub fn active(&self, dark_mode: bool) -> &Theme {
        match &self.chosen {
            Some(theme) => theme,
            None if dark_mode => &self.dark,
            None => &self.light,
        }
    }
}
