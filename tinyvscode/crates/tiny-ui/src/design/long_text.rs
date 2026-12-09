//! Laying out a long text in chunks of lines, so an edit lays out the chunk it touched and
//! every other chunk is reused.
//!
//! egui caches a layout job per paragraph, but finding those cached paragraphs still costs a
//! copy, a hash and a lookup for every line of the text: about 6 ms for 800 highlighted lines
//! on each keystroke. Here the text is cut where its content says so (a line whose hash ends
//! in zeroes), so the cuts stay put when lines are added or removed above them; a chunk whose
//! text and formats are unchanged is found by one hash, and the chunks are joined with egui's
//! own [`Galley::concat`]. The result is the galley egui would have made.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::text::{ByteIndex, LayoutJob, LayoutSection};
use egui::{Context, Galley, Id, Ui};

/// A text shorter than this is laid out in one piece: egui's own paragraph cache is fast
/// enough there.
const CHUNKED_FROM_LINES: usize = 256;
/// A chunk holds at least this many lines, so common lines (an empty one, a lone brace)
/// cannot cut the text into slivers,
const MIN_LINES: usize = 24;
/// and at most this many, so a text without a cutting line still gets chunks.
const MAX_LINES: usize = 192;
/// One line in 64 cuts, by its hash: chunks average the height of a few viewports.
const CUT_MASK: u64 = 63;

/// How many times egui has thrown its glyph atlas away. A galley points into the atlas, so
/// one laid out before the latest reset draws the wrong glyphs and must be laid out again.
/// [`track_atlas`] keeps the count; a cache compares the value it saw with this one.
pub fn atlas_epoch(ctx: &Context) -> u64 {
    ctx.data(|data| data.get_temp::<(u64, f32)>(atlas_id()))
        .map_or(0, |(epoch, _)| epoch)
}

/// Notes whether the glyph atlas was reset since the last frame. Called once every frame.
pub fn track_atlas(ctx: &Context) {
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "the method path does not carry the borrowed view's lifetime"
    )]
    let fill = ctx.fonts(|fonts| fonts.font_atlas_fill_ratio());
    ctx.data_mut(|data| {
        let seen = data.get_temp_mut_or_insert_with(atlas_id(), || (0_u64, fill));
        // The atlas only fills up until it is emptied: less than before means a reset.
        if fill < seen.1 {
            seen.0 += 1;
        }
        seen.1 = fill;
    });
}

fn atlas_id() -> Id {
    Id::unique("glyph-atlas-epoch")
}

/// The chunks of one long text, kept between layouts.
#[derive(Default)]
pub struct ChunkedLayout {
    /// Each chunk's galley by the hash of its job.
    chunks: HashMap<u64, Arc<Galley>>,
    /// The [`atlas_epoch`] the chunks were laid out in.
    epoch: u64,
    /// How many chunks the last layout had, and how many of them it had to lay out.
    #[cfg(test)]
    last: (usize, usize),
}

impl ChunkedLayout {
    /// Whether what was laid out through this still draws right. `false` once after each
    /// reset of the glyph atlas: the owner then drops whatever galley it kept.
    pub fn fresh(&mut self, ctx: &Context) -> bool {
        let epoch = atlas_epoch(ctx);
        let fresh = epoch == self.epoch;
        if !fresh {
            self.chunks.clear();
            self.epoch = epoch;
        }
        fresh
    }

    /// Forgets the chunks, releasing their galleys.
    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    /// Lays out `job` as `Fonts::layout_job` would, reusing the chunks of the last call
    /// that are unchanged.
    pub fn layout(&mut self, ui: &Ui, mut job: LayoutJob) -> Arc<Galley> {
        let lines = job.text.bytes().filter(|byte| *byte == b'\n').count();
        if lines < CHUNKED_FROM_LINES || !job.break_on_newline || job.wrap.max_rows != usize::MAX {
            self.chunks.clear();
            return ui.fonts_mut(|fonts| fonts.layout_job(job));
        }
        self.fresh(ui.ctx());
        if job.wrap.max_width.is_finite() {
            // As egui does before it hashes a job: a width a rounding error away is the same.
            job.wrap.max_width = job.wrap.max_width.round();
        }
        let ranges = chunk_ranges(&job.text);
        let mut kept = HashMap::with_capacity(ranges.len());
        let mut galleys = Vec::with_capacity(ranges.len());
        let mut section = 0;
        #[cfg(test)]
        let mut laid_out = 0;
        ui.fonts_mut(|fonts| {
            for (index, range) in ranges.iter().enumerate() {
                let chunk = chunk_job(&job, range, &mut section, index == 0);
                let key = egui::util::hash(&chunk);
                let galley = if let Some(galley) = self.chunks.get(&key) {
                    Arc::clone(galley)
                } else {
                    #[cfg(test)]
                    {
                        laid_out += 1;
                    }
                    fonts.layout_job(chunk)
                };
                kept.insert(key, Arc::clone(&galley));
                galleys.push(galley);
            }
        });
        #[cfg(test)]
        {
            self.last = (galleys.len(), laid_out);
        }
        self.chunks = kept;
        let pixels_per_point = ui.ctx().pixels_per_point();
        Arc::new(Galley::concat(Arc::new(job), &galleys, pixels_per_point))
    }
}

/// Where `text` is cut: the byte range of each chunk, without the line break that ends it.
/// The last chunk runs to the end of the text, a final line break included, as the last
/// paragraph of egui's own split does.
fn chunk_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let (mut start, mut at, mut lines) = (0, 0, 0);
    for line in text.split_inclusive('\n') {
        at += line.len();
        lines += 1;
        let ended = line.ends_with('\n');
        let cuts =
            lines >= MAX_LINES || (lines >= MIN_LINES && egui::util::hash(line) & CUT_MASK == 0);
        if ended && cuts && at < text.len() {
            ranges.push(start..at - 1);
            start = at;
            lines = 0;
        }
    }
    ranges.push(start..text.len());
    ranges
}

/// The part of `job` in `range` as a job of its own: its text and the sections that reach
/// into it, their ranges counted from the chunk's start. `section` is the first section that
/// may reach into this chunk, moved along for the next one. Mirrors what egui does for each
/// paragraph, so the chunks join into the galley egui would have laid out.
fn chunk_job(job: &LayoutJob, range: &Range<usize>, section: &mut usize, first: bool) -> LayoutJob {
    let (start, end) = (ByteIndex(range.start), ByteIndex(range.end));
    let mut chunk = LayoutJob {
        text: job.text[range.clone()].to_owned(),
        sections: Vec::new(),
        wrap: job.wrap,
        first_row_min_height: if first { job.first_row_min_height } else { 0.0 },
        break_on_newline: job.break_on_newline,
        halign: job.halign,
        justify: job.justify,
        round_output_to_gui: job.round_output_to_gui,
        keep_trailing_whitespace: job.keep_trailing_whitespace,
    };
    for part in &job.sections[*section..] {
        if part.byte_range.end <= start {
            *section += 1;
        } else if end < part.byte_range.start {
            break;
        } else {
            let from = part.byte_range.start.0.saturating_sub(range.start);
            let to = part.byte_range.end.min(end).0 - range.start;
            chunk.sections.push(LayoutSection {
                leading_space: if start <= part.byte_range.start {
                    part.leading_space
                } else {
                    0.0
                },
                wrap_indent: part.wrap_indent,
                byte_range: ByteIndex(from)..ByteIndex(to),
                format: part.format.clone(),
            });
        }
    }
    chunk
}

#[cfg(test)]
mod tests {
    use egui::text::TextFormat;
    use egui::{Color32, FontId, RawInput};

    use super::*;

    /// A source-like text: lines of several lengths, blank lines, and a color per word.
    fn job(lines: usize, changed: Option<usize>, wrap: f32) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        let colors = [Color32::RED, Color32::GREEN, Color32::BLUE, Color32::GRAY];
        for line in 0..lines {
            if line % 7 != 3 {
                let words = 1 + line % 5;
                for word in 0..words {
                    let text = if changed == Some(line) {
                        "edited "
                    } else {
                        "word "
                    };
                    let format =
                        TextFormat::simple(FontId::monospace(13.0), colors[(line + word) % 4]);
                    job.append(
                        &format!("{text}{line}_{word}"),
                        4.0 * f32::from(word == 0),
                        format,
                    );
                }
            }
            job.append("\n", 0.0, TextFormat::default());
        }
        job
    }

    fn in_a_frame<R>(ctx: &Context, run: impl FnOnce(&Ui) -> R) -> R {
        let (mut run, mut result) = (Some(run), None);
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            result = run.take().map(|run| run(ui));
        });
        output.textures_delta.clear();
        result.expect("the frame ran")
    }

    /// The reason this may replace `layout_job`: rows, places and text are egui's own.
    #[test]
    fn chunks_join_into_the_galley_egui_lays_out() {
        let ctx = crate::typeface::test_context();
        for (lines, wrap) in [(300, f32::INFINITY), (1_200, f32::INFINITY), (700, 180.0)] {
            for ends_in_break in [true, false] {
                let mut wanted = job(lines, None, wrap);
                if !ends_in_break {
                    wanted.text.pop();
                    wanted.sections.pop();
                }
                let (ours, theirs) = in_a_frame(&ctx, |ui| {
                    let ours = ChunkedLayout::default().layout(ui, wanted.clone());
                    (ours, ui.fonts_mut(|fonts| fonts.layout_job(wanted.clone())))
                });
                assert_eq!(ours.text(), theirs.text());
                assert_eq!(
                    ours.rows.len(),
                    theirs.rows.len(),
                    "{lines} lines at {wrap}"
                );
                assert_eq!(ours.rect, theirs.rect);
                assert_eq!(ours.num_vertices, theirs.num_vertices);
                for (row, (a, b)) in ours.rows.iter().zip(&theirs.rows).enumerate() {
                    assert_eq!(a.pos, b.pos, "row {row}");
                    assert_eq!(a.ends_with_newline, b.ends_with_newline, "row {row}");
                    assert_eq!(a.row.glyphs.len(), b.row.glyphs.len(), "row {row}");
                    assert_eq!(a.size, b.size, "row {row}");
                }
            }
        }
    }

    #[test]
    fn an_edit_lays_out_the_chunk_it_touched_and_an_added_line_moves_no_other_cut() {
        let ctx = crate::typeface::test_context();
        let mut layout = ChunkedLayout::default();
        let chunks = in_a_frame(&ctx, |ui| {
            layout.layout(ui, job(1_200, None, f32::INFINITY));
            layout.last
        });
        assert!(
            chunks.0 >= 1_200 / MAX_LINES && chunks.0 == chunks.1,
            "{chunks:?}"
        );
        // The same text again lays out nothing.
        let again = in_a_frame(&ctx, |ui| {
            layout.layout(ui, job(1_200, None, f32::INFINITY));
            layout.last
        });
        assert_eq!(again, (chunks.0, 0));
        // One changed line: one chunk.
        let edited = in_a_frame(&ctx, |ui| {
            layout.layout(ui, job(1_200, Some(600), f32::INFINITY));
            layout.last
        });
        assert_eq!(edited, (chunks.0, 1));
        // A line added near the top: the chunk it is in, and at most the one after it when
        // the added line pushed a cut along.
        let mut longer = job(1_200, None, f32::INFINITY);
        let before = chunk_ranges(&longer.text).len();
        longer.text.insert_str(0, "one more line\n");
        for part in &mut longer.sections {
            part.byte_range =
                ByteIndex(part.byte_range.start.0 + 14)..ByteIndex(part.byte_range.end.0 + 14);
        }
        longer.sections.insert(
            0,
            LayoutSection {
                leading_space: 0.0,
                wrap_indent: 0.0,
                byte_range: ByteIndex(0)..ByteIndex(14),
                format: TextFormat::default(),
            },
        );
        let added = in_a_frame(&ctx, |ui| {
            layout.layout(ui, job(1_200, None, f32::INFINITY));
            layout.layout(ui, longer);
            layout.last
        });
        assert!(
            added.0.abs_diff(before) <= 1 && added.1 <= 2,
            "{added:?} of {before}"
        );
    }

    #[test]
    fn a_reset_of_the_glyph_atlas_is_seen_once_and_drops_the_chunks() {
        let ctx = crate::typeface::test_context();
        let mut layout = ChunkedLayout::default();
        in_a_frame(&ctx, |ui| {
            track_atlas(ui.ctx());
            layout.layout(ui, job(400, None, f32::INFINITY));
            assert!(layout.fresh(ui.ctx()));
        });
        // What a reset looks like to the tracker: the atlas is emptier than it was.
        ctx.data_mut(|data| {
            let seen = data.get_temp_mut_or_insert_with(atlas_id(), || (0_u64, 0.0_f32));
            seen.1 = 2.0;
        });
        in_a_frame(&ctx, |ui| {
            track_atlas(ui.ctx());
            assert!(!layout.fresh(ui.ctx()));
            assert!(layout.chunks.is_empty());
            assert!(layout.fresh(ui.ctx()));
        });
    }
}
