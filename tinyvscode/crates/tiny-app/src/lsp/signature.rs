//! Signature help: the called function's signature above the caret, its active parameter
//! marked.

use std::ops::Range;

use eframe::egui::text::LayoutJob;
use eframe::egui::{Context, Id, Stroke, TextFormat, TextStyle, Ui};

use super::place::{anchor, popup};
use super::{Drawn, LanguageOf, State};

/// A signature's label in code, its active parameter in the strong color and underlined.
fn signature_job(
    ui: &Ui,
    signature: &tiny_core::lsp::Signature,
    active: Option<usize>,
) -> LayoutJob {
    let font = TextStyle::Monospace.resolve(ui.style());
    let (plain, strong) = (ui.visuals().text_color(), ui.visuals().strong_text_color());
    let bold = active
        .and_then(|active| signature.parameters.get(active))
        .filter(|range| !range.is_empty())
        .cloned()
        .unwrap_or(0..0);
    let chars: Vec<char> = signature.label.chars().collect();
    let part = |range: Range<usize>| -> String {
        chars[range.start.min(chars.len())..range.end.min(chars.len())]
            .iter()
            .collect()
    };
    let mut job = LayoutJob::default();
    job.append(
        &part(0..bold.start),
        0.0,
        TextFormat::simple(font.clone(), plain),
    );
    let mut format = TextFormat::simple(font.clone(), strong);
    format.underline = Stroke::new(1.0, strong);
    job.append(&part(bold.clone()), 0.0, format);
    job.append(
        &part(bold.end..chars.len()),
        0.0,
        TextFormat::simple(font, plain),
    );
    job
}

impl State {
    /// Draws the signature box above the caret's line.
    pub(crate) fn draw_signature(
        &mut self,
        ctx: &Context,
        drawn: &Drawn<'_>,
        language_of: LanguageOf<'_>,
    ) {
        let (Some(open), Some(caret)) = (&self.signature, drawn.caret) else {
            return;
        };
        let help = &open.help;
        let Some(signature) = help
            .signatures
            .get(help.active_signature)
            .or_else(|| help.signatures.first())
        else {
            return;
        };
        let view = &mut self.signature_view;
        let id = Id::unique(("lsp-signature", drawn.editor));
        let seq = open.seq;
        let active = help.active_signature;
        let rect = popup(ctx, drawn, id, anchor(drawn, caret), false, |ui| {
            ui.label(signature_job(ui, signature, help.active_parameter));
            if let Some(docs) = &signature.documentation {
                ui.separator();
                view.show_keyed(ui, seq ^ (active as u64), docs, language_of);
            }
        });
        self.rects.push(rect);
    }
}
