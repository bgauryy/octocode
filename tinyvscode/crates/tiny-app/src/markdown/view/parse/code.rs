//! Preserve code-fence boundaries while highlighting long examples in chunks.
use super::super::{CODE_CHUNK, Kind, fence::Header};
use super::Builder;
use crate::editor::highlight;
use egui::{TextFormat, text::LayoutJob};
use tiny_core::grammar::State;

impl Builder<'_> {
    /// Closes the open code block, colored by its fence's language.
    pub(super) fn end_code(&mut self) {
        let Some((tag, text)) = self.code.take() else {
            return;
        };
        let look = self.look;
        let language = (self.language_of)(&tag);
        let mut jobs = Vec::new();
        let mut job = LayoutJob::default();
        let mut state = State::default();
        let trailing_lf = text.ends_with('\n');
        let text = text.strip_suffix('\n').unwrap_or(&text);
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 && index % CODE_CHUNK == 0 {
                jobs.push(std::mem::take(&mut job));
            } else if index > 0 {
                let format = TextFormat::simple(look.code.clone(), look.colors.plain);
                job.append("\n", 0.0, format);
            }
            state = highlight::append_line(
                &mut job,
                language.as_deref(),
                line,
                state,
                &look.code,
                &look.colors,
            );
        }
        jobs.push(job);
        if look.chat {
            for section in jobs.iter_mut().flat_map(|job| &mut job.sections) {
                section.format.line_height = Some(look.code.size * 1.35);
            }
        }
        self.add(Kind::Code, jobs, Vec::new());
        if look.chat
            && let Some(block) = self.blocks.last_mut()
        {
            block.fence = Some(Header { tag, trailing_lf });
        }
    }
}
