//! Thin `egui` presentation adapter over [`tiny_core::grammar`]: maps token [`Kind`]s to
//! theme [`CodeColors`] and appends highlighted lines into a [`LayoutJob`].

use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, Context, FontId, Id, TextFormat, Ui};

#[cfg(test)]
pub use tiny_core::grammar::line_states;
pub use tiny_core::grammar::{
    Kind, Language, Registry, State, builtin_shared, grammar_for, grammars, language,
};
use tiny_ui::theme::Theme;

/// The colors code is drawn in, taken from the theme's terminal palette so that every
/// theme, bundled or imported, has them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodeColors {
    pub plain: Color32,
    pub comment: Color32,
    pub string: Color32,
    pub number: Color32,
    pub keyword: Color32,
    /// The palette's red, green, yellow, blue, magenta and cyan, for file icons.
    pub ansi: [Color32; 6],
}

impl CodeColors {
    pub fn of(theme: &Theme) -> Self {
        // `theme.code` is the palette's red..cyan at the text floor: green strings, yellow
        // numbers, magenta keywords.
        Self {
            plain: theme.text,
            comment: theme.weak_text,
            string: theme.code[1],
            number: theme.code[2],
            keyword: theme.code[4],
            ansi: theme.code,
        }
    }

    fn of_kind(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Plain => self.plain,
            Kind::Comment => self.comment,
            Kind::Text => self.string,
            Kind::Number => self.number,
            Kind::Keyword => self.keyword,
        }
    }

    /// Makes the colors known to every view of this frame and the next ones.
    pub fn publish(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Id::unique("code-colors"), self));
    }

    /// The colors last published; the dark theme's before the first frame.
    pub fn current(ui: &Ui) -> Self {
        ui.data(|data| data.get_temp(Id::unique("code-colors")))
            .unwrap_or_else(|| Self::of(&Theme::dark()))
    }
}

/// Appends one line of code to a layout job in its colors and returns the state at the
/// line's end. Without a language the line is plain.
pub fn append_line(
    job: &mut LayoutJob,
    language: Option<&Language>,
    line: &str,
    state: State,
    font: &FontId,
    colors: &CodeColors,
) -> State {
    let Some(language) = language else {
        job.append(line, 0.0, TextFormat::simple(font.clone(), colors.plain));
        return state;
    };
    let (spans, end) = language.line(line, state);
    for (range, kind) in spans {
        let format = TextFormat::simple(font.clone(), colors.of_kind(kind));
        job.append(&line[range], 0.0, format);
    }
    end
}
