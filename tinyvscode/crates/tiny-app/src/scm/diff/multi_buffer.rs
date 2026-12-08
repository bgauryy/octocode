//! Virtualized multi-file agent changeset review (`T11b` / `V6`): pure-Rust line diff,
//! per-hunk rejection patcher, and `egui::ScrollArea` renderer with `j`/`k` hunk navigation.

#[path = "multi_buffer_alg.rs"]
mod multi_buffer_alg;

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::PathBuf;

use eframe::egui::{
    self, Align, Align2, Key, Layout, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use multi_buffer_alg::diff_hunks;
pub(crate) use multi_buffer_alg::reject_hunk_in_text;
use tiny_git::LineKind;

use super::colors::Colors;
use crate::look::{design, icons, theme::Theme};

const CONTEXT_LINES: usize = 3;
const MAX_DP_CELLS: usize = 2_000_000;
type Act = Option<MultiReviewAction>;

#[derive(Debug, Clone)]
pub(crate) struct ReviewFileEntry {
    pub root: PathBuf,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub before_text: String,
    pub after_text: String,
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MultiReviewAction {
    AcceptHunk {
        file_idx: usize,
        hunk_idx: usize,
    },
    RejectHunk {
        file_idx: usize,
        hunk_idx: usize,
        updated_text: String,
    },
    StageFile {
        file_idx: usize,
    },
    OpenFile {
        full_path: PathBuf,
        line: u32,
    },
}

#[derive(Debug, Clone)]
struct ReviewHunk {
    old: Range<usize>,
    new: Range<usize>,
    lines: Vec<(LineKind, u32, String)>,
}

#[derive(Debug, Clone, Copy)]
enum FlatRow {
    File(usize),
    Hunk(usize, usize, usize),
    Line(usize, usize, usize),
}

/// Multi-file agent diff review state rendered in a virtualized `egui::ScrollArea`.
#[derive(Default)]
pub(crate) struct MultiBufferReview {
    pub client: String,
    pub files: Vec<ReviewFileEntry>,
    pub selected_hunk: usize,
    hunks: Vec<Vec<ReviewHunk>>,
    rows: Vec<FlatRow>,
    longest_row: usize,
    targets: Vec<(usize, usize, usize)>,
    accepted: BTreeSet<(usize, usize)>,
    scroll_to_row: Option<usize>,
    pending_reject: Option<(usize, usize)>,
}

impl MultiBufferReview {
    pub(crate) fn new(client: impl Into<String>, files: Vec<ReviewFileEntry>) -> Self {
        let mut r = Self {
            client: client.into(),
            files,
            ..Self::default()
        };
        r.sync_rows(true);
        r
    }

    fn sync_rows(&mut self, recompute: bool) {
        if recompute || self.hunks.len() != self.files.len() {
            self.hunks.clear();
            for f in &self.files {
                let b: Vec<&str> = f.before_text.split_inclusive('\n').collect();
                let a: Vec<&str> = f.after_text.split_inclusive('\n').collect();
                self.hunks.push(diff_hunks(&b, &a));
            }
        }
        self.rows.clear();
        self.longest_row = 0;
        self.targets.clear();
        for (fi, entry) in self.files.iter().enumerate() {
            self.rows.push(FlatRow::File(fi));
            if entry.collapsed {
                continue;
            }
            for (hi, h) in self.hunks[fi].iter().enumerate() {
                let gi = self.targets.len();
                self.targets.push((fi, hi, self.rows.len()));
                self.rows.push(FlatRow::Hunk(fi, hi, gi));
                for (li, (_, number, text)) in h.lines.iter().enumerate() {
                    let columns = number
                        .checked_ilog10()
                        .map_or(1, |log| log as usize + 1)
                        .max(5)
                        + 3
                        + text.chars().count();
                    self.longest_row = self.longest_row.max(columns);
                    self.rows.push(FlatRow::Line(fi, hi, li));
                }
            }
        }
        self.selected_hunk = self.selected_hunk.min(self.targets.len().saturating_sub(1));
    }

    fn handle_keys(&mut self, ui: &Ui) -> Act {
        if ui.ctx().egui_wants_keyboard_input() || self.targets.is_empty() {
            return None;
        }
        let key = ui.ctx().input(|i| {
            let plain = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
            let keys = [
                Key::J,
                Key::ArrowDown,
                Key::K,
                Key::ArrowUp,
                Key::A,
                Key::R,
                Key::S,
            ];
            plain.then(|| keys.into_iter().find(|k| i.key_pressed(*k)))?
        })?;
        let (file_idx, hunk_idx, _) = self.targets[self.selected_hunk];
        if matches!(key, Key::J | Key::ArrowDown | Key::K | Key::ArrowUp) {
            let down = matches!(key, Key::J | Key::ArrowDown);
            let next = (self.selected_hunk + 1).min(self.targets.len() - 1);
            let prev = self.selected_hunk.saturating_sub(1);
            self.selected_hunk = [prev, next][usize::from(down)];
            self.scroll_to_row = Some(self.targets[self.selected_hunk].2);
            return None;
        }
        match key {
            Key::A => {
                self.accepted.insert((file_idx, hunk_idx));
                Some(MultiReviewAction::AcceptHunk { file_idx, hunk_idx })
            }
            Key::R => self.reject_hunk(file_idx, hunk_idx),
            _ => Some(MultiReviewAction::StageFile { file_idx }),
        }
    }

    fn reject_hunk(&mut self, file_idx: usize, hunk_idx: usize) -> Act {
        let e = self.files.get_mut(file_idx)?;
        let updated_text = reject_hunk_in_text(&e.before_text, &e.after_text, hunk_idx)?;
        e.after_text.clone_from(&updated_text);
        let b: Vec<&str> = e.before_text.split_inclusive('\n').collect();
        let a: Vec<&str> = e.after_text.split_inclusive('\n').collect();
        self.hunks[file_idx] = diff_hunks(&b, &a);
        self.accepted.retain(|(f, _)| *f != file_idx);
        self.sync_rows(false);
        Some(MultiReviewAction::RejectHunk {
            file_idx,
            hunk_idx,
            updated_text,
        })
    }

    /// Renders the virtualized multi-file review panel, painting only visible rows.
    pub(crate) fn show(&mut self, ui: &mut Ui) -> Act {
        if self.hunks.len() != self.files.len() {
            self.sync_rows(true);
        }
        let mut action = self.handle_keys(ui);
        let theme = [Theme::light, Theme::dark][usize::from(ui.visuals().dark_mode)]();
        let c = Colors::of(&theme);
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cr = design::code_row(ui, &font);
        let row_h = cr.height.max(design::ROW);
        let (cli, nf, nh) = (&self.client, self.files.len(), self.targets.len());
        let hdr = format!("{cli} — {nf} file(s), {nh} hunk(s)  [j/k · a · r · s]");
        ui.label(egui::RichText::new(hdr).size(design::SMALL).color(c.number));
        ui.separator();

        let (scroll_to, prev) = (self.scroll_to_row.take(), ui.spacing().item_spacing);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut toggled = None;
        let viewport = ui.available_rect_before_wrap();
        let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let content = super::points(self.longest_row) * char_w + 2.0 * design::UNIT;
        let area = ScrollArea::both().id_salt("mbr").auto_shrink(false);
        area.show_rows(ui, row_h, self.rows.len(), |ui, range| {
            if let Some(target) = scroll_to {
                design::motion::reveal_row(ui, range.start, target, row_h, false);
            }
            let w = (viewport.right() - ui.cursor().left()).max(content);
            for idx in range {
                let Some(&row) = self.rows.get(idx) else {
                    break;
                };
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                if !r.intersects(ui.clip_rect()) {
                    continue;
                }
                let header = Rect::from_x_y_ranges(viewport.x_range(), r.y_range());
                let ev = match row {
                    FlatRow::File(fi) => {
                        let (tog, ev) = self.paint_file(ui, header, fi, &c);
                        if tog {
                            toggled = Some(fi);
                        }
                        ev
                    }
                    FlatRow::Hunk(fi, hi, gi) => {
                        self.paint_hunk(ui, header, resp.clicked(), [fi, hi, gi], &c)
                    }
                    FlatRow::Line(fi, hi, li) => {
                        let (kind, line, text) = &self.hunks[fi][hi].lines[li];
                        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                        let (bg, ch, fg) = match kind {
                            LineKind::Context => (None, ' ', c.text),
                            LineKind::Added => (Some(c.added), '+', c.added_sign),
                            LineKind::Removed => (Some(c.removed), '-', c.removed_sign),
                        };
                        if let Some(fill) = bg {
                            p.rect_filled(r, 0.0, fill);
                        }
                        let pos = Pos2::new(r.left() + design::UNIT, r.top() + cr.inset);
                        let msg = format!("{line:>5} {ch} {text}");
                        let painted = p.text(pos, Align2::LEFT_TOP, msg, font.clone(), fg);
                        ui.set_min_width(painted.width() + 2.0 * design::UNIT);
                        resp.clicked().then(|| MultiReviewAction::OpenFile {
                            full_path: self.files[fi].full_path.clone(),
                            line: *line,
                        })
                    }
                };
                if action.is_none() {
                    action = ev;
                }
            }
        });
        ui.spacing_mut().item_spacing = prev;
        if let Some(idx) = toggled {
            self.files[idx].collapsed = !self.files[idx].collapsed;
            self.sync_rows(false);
        }
        if let Some((fi, hi)) = self.pending_reject.take() {
            action = self.reject_hunk(fi, hi).or(action);
        }
        action
    }

    fn paint_file(&self, ui: &mut Ui, r: Rect, fi: usize, c: &Colors) -> (bool, Act) {
        let p = ui.painter();
        p.rect_filled(r, 0.0, c.gutter);
        p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, c.line));
        let e = &self.files[fi];
        let h0 = self.hunks[fi].first();
        let line = h0.map_or(1, |h| u32::try_from(h.new.start + 1).unwrap_or(1));
        let chev = [icons::EXPANDED, icons::COLLAPSED][usize::from(e.collapsed)];
        let (mut tog, mut ev) = (false, None);
        bar(ui, r, |ui| {
            tog = ui.small_button(chev).clicked();
            let tip = e.root.display().to_string();
            if ui.link(&e.rel_path).on_hover_text(tip).clicked() {
                let full_path = e.full_path.clone();
                ev = Some(MultiReviewAction::OpenFile { full_path, line });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Stage (s)").clicked() {
                    ev = Some(MultiReviewAction::StageFile { file_idx: fi });
                }
            });
        });
        (tog, ev)
    }

    fn paint_hunk(&mut self, ui: &mut Ui, r: Rect, clk: bool, id: [usize; 3], c: &Colors) -> Act {
        let [file_idx, hunk_idx, gi] = id;
        if clk {
            self.selected_hunk = gi;
        }
        ui.painter().rect_filled(r, 0.0, c.hunk);
        if gi == self.selected_hunk {
            let mark = Rect::from_min_size(r.min, Vec2::new(design::MARK, r.height()));
            ui.painter().rect_filled(mark, 0.0, c.accent);
        }
        let h = &self.hunks[file_idx][hunk_idx];
        let (oc, nc) = (h.old.len(), h.new.len());
        let os = h.old.start + usize::from(oc > 0);
        let ns = h.new.start + usize::from(nc > 0);
        let acc = self.accepted.contains(&(file_idx, hunk_idx));
        let tag = ["", " [accepted]"][usize::from(acc)];
        let (mut do_acc, mut do_rej) = (false, false);
        bar(ui, r, |ui| {
            ui.monospace(format!("@@ -{os},{oc} +{ns},{nc} @@{tag}"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                do_rej = ui.small_button("Reject (r)").clicked();
                do_acc = ui.small_button("Accept (a)").clicked();
            });
        });
        if do_rej {
            self.pending_reject = Some((file_idx, hunk_idx));
        }
        do_acc.then(|| {
            self.accepted.insert((file_idx, hunk_idx));
            MultiReviewAction::AcceptHunk { file_idx, hunk_idx }
        })
    }
}

fn bar(ui: &mut Ui, r: Rect, f: impl FnOnce(&mut Ui)) {
    let inner = r.shrink2(Vec2::new(f32::from(design::PAD), 0.0));
    let lay = Layout::left_to_right(Align::Center);
    ui.scope_builder(UiBuilder::new().max_rect(inner).layout(lay), f);
}

#[cfg(test)]
#[path = "multi_buffer_tests.rs"]
mod tests;
