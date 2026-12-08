//! Grid-anchored image store and `egui` texture cache, with the shell's prompt marks.

use std::collections::{HashMap, VecDeque};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

use super::{
    CellSizing, DecodedImage, ImagePlacement, MAX_IMAGE_STORE_BYTES, PaneProgramStatus, PromptMark,
};

struct StoredImage {
    decoded: DecodedImage,
    texture: Option<TextureHandle>,
    last_used_seq: u64,
}

const MAX_PROMPT_MARKS: usize = 512;

/// Bounded (`<= 24 MiB`) image catalog, placement list, and shell-integration prompt marks
/// for a single terminal.
pub struct TerminalImageStore {
    images: HashMap<u32, StoredImage>,
    placements: Vec<ImagePlacement>,
    prompts: VecDeque<PromptMark>,
    pub program_status: PaneProgramStatus,
    total_bytes: usize,
    next_ephemeral_id: u32,
    seq: u64,
}

impl Default for TerminalImageStore {
    fn default() -> Self {
        Self::new()
    }
}

/// The `(cols, rows)` an image of `img_w` x `img_h` pixels covers in cells of `cell_px`,
/// as `sizing` asks, at most `avail_cols` wide and 256 rows high.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixel sizes are at most 4096 (exact in f32); every result is clamped to \
              1..=256 or 1..=avail_cols before it becomes a cell count"
)]
fn cell_span(
    sizing: CellSizing,
    (img_w, img_h): (u32, u32),
    cell_px: (u16, u16),
    avail_cols: u16,
) -> (u16, u16) {
    let cw = f32::from(cell_px.0.max(4));
    let ch = f32::from(cell_px.1.max(8));
    let img_w = img_w as f32;
    let img_h = img_h as f32;
    match (sizing.cols, sizing.rows) {
        (Some(c), Some(r)) => (c.min(avail_cols).max(1), r.max(1)),
        (Some(c), None) => {
            let c_clamped = c.min(avail_cols).max(1);
            let target_w = f32::from(c_clamped) * cw;
            let scaled_h = img_h * (target_w / img_w);
            let r = (scaled_h / ch).ceil().clamp(1.0, 256.0) as u16;
            (c_clamped, r)
        }
        (None, Some(r)) => {
            let r_clamped = r.max(1);
            let target_h = f32::from(r_clamped) * ch;
            let scaled_w = img_w * (target_h / img_h);
            let c = (scaled_w / cw).ceil().clamp(1.0, f32::from(avail_cols)) as u16;
            (c, r_clamped)
        }
        (None, None) => {
            let mut c = (img_w / cw).ceil().max(1.0);
            let mut r = (img_h / ch).ceil().max(1.0);
            if c > f32::from(avail_cols) {
                let scale = f32::from(avail_cols) / c;
                c = f32::from(avail_cols);
                r = (r * scale).ceil().max(1.0);
            }
            (c as u16, r.min(256.0) as u16)
        }
    }
}

impl TerminalImageStore {
    pub fn new() -> Self {
        Self {
            images: HashMap::new(),
            placements: Vec::new(),
            prompts: VecDeque::new(),
            program_status: PaneProgramStatus::default(),
            total_bytes: 0,
            // Auto-assigned IDs start high so they never collide with small user-supplied IDs.
            next_ephemeral_id: 0x8000_0000,
            seq: 0,
        }
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    pub(super) fn has_image(&self, id: u32) -> bool {
        self.images.contains_key(&id)
    }

    pub fn placements(&self) -> &[ImagePlacement] {
        &self.placements
    }

    pub fn prompts(&self) -> &VecDeque<PromptMark> {
        &self.prompts
    }

    pub fn clear_prompts(&mut self) {
        self.prompts.clear();
    }

    pub fn record_prompt(&mut self, abs_line: i64) {
        if let Some(last) = self.prompts.back_mut()
            && last.abs_line == abs_line
        {
            last.exit_code = None;
            return;
        }
        if self.prompts.len() >= MAX_PROMPT_MARKS {
            self.prompts.pop_front();
        }
        self.prompts.push_back(PromptMark {
            abs_line,
            exit_code: None,
        });
    }

    pub fn record_command_finished(&mut self, exit_code: Option<i32>) {
        if let Some(last) = self.prompts.back_mut() {
            last.exit_code = Some(exit_code.unwrap_or(0));
        }
    }

    pub fn insert_image(&mut self, id: Option<u32>, image: DecodedImage) -> Option<u32> {
        let bytes = image.byte_len();
        if bytes == 0 || bytes > MAX_IMAGE_STORE_BYTES {
            return None;
        }
        let assigned_id = id.unwrap_or_else(|| {
            let next = self.next_ephemeral_id;
            self.next_ephemeral_id = self.next_ephemeral_id.wrapping_add(1).max(0x8000_0000);
            next
        });

        if let Some(prev) = self.images.remove(&assigned_id) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.decoded.byte_len());
        }

        // Evict least-recently-used images until within `MAX_IMAGE_STORE_BYTES`.
        while self.total_bytes.saturating_add(bytes) > MAX_IMAGE_STORE_BYTES {
            let Some((&lru_id, _)) = self
                .images
                .iter()
                .min_by_key(|(_, entry)| entry.last_used_seq)
            else {
                break;
            };
            self.remove_image(lru_id);
        }

        self.seq = self.seq.wrapping_add(1);
        self.total_bytes += bytes;
        self.images.insert(
            assigned_id,
            StoredImage {
                decoded: image,
                texture: None,
                last_used_seq: self.seq,
            },
        );
        Some(assigned_id)
    }

    /// Computes `(cols, rows)` cell span and records a placement at `(abs_line, col)`.
    pub fn place_image(
        &mut self,
        image_id: u32,
        abs_line: i64,
        col: u16,
        sizing: CellSizing,
        cell_px: (u16, u16),
        max_cols: u16,
    ) -> Option<(u16, u16)> {
        let entry = self.images.get_mut(&image_id)?;
        self.seq = self.seq.wrapping_add(1);
        entry.last_used_seq = self.seq;

        let avail_cols = max_cols.saturating_sub(col).max(1);
        let size = (entry.decoded.width, entry.decoded.height);
        let (cols, rows) = cell_span(sizing, size, cell_px, avail_cols);

        // Replace any earlier placement whose top-left sits at the exact same `(abs_line, col)`.
        self.placements
            .retain(|p| !(p.abs_line == abs_line && p.col == col));
        self.placements.push(ImagePlacement {
            image_id,
            abs_line,
            col,
            cols,
            rows,
        });
        Some((cols, rows))
    }

    pub fn delete(&mut self, target: Option<u32>) {
        match target {
            None => {
                self.images.clear();
                self.placements.clear();
                self.total_bytes = 0;
            }
            Some(id) => self.remove_image(id),
        }
    }

    fn remove_image(&mut self, id: u32) {
        if let Some(removed) = self.images.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(removed.decoded.byte_len());
        }
        self.placements.retain(|p| p.image_id != id);
    }

    /// Shifts all placements upward by `scrolled` lines when new terminal rows push history
    /// up, and prunes any placement that has scrolled completely above `min_abs_line`.
    pub fn on_grid_scrolled(&mut self, scrolled: i64, min_abs_line: i64) {
        if scrolled > 0 {
            for p in &mut self.placements {
                p.abs_line -= scrolled;
            }
            for mark in &mut self.prompts {
                mark.abs_line -= scrolled;
            }
        }
        self.prompts.retain(|m| m.abs_line >= min_abs_line);
        self.prune_scrolled_off(min_abs_line);
    }

    /// Drops placements that have scrolled completely above `min_abs_line` and garbage-collects
    /// any ephemeral (`>= 0x8000_0000`) images with no remaining placements.
    pub fn prune_scrolled_off(&mut self, min_abs_line: i64) {
        let before = self.placements.len();
        self.placements
            .retain(|p| p.abs_line.saturating_add(i64::from(p.rows)) > min_abs_line);
        if self.placements.len() != before {
            let referenced: std::collections::HashSet<u32> =
                self.placements.iter().map(|p| p.image_id).collect();
            let stale: Vec<u32> = self
                .images
                .keys()
                .copied()
                .filter(|&id| id >= 0x8000_0000 && !referenced.contains(&id))
                .collect();
            for id in stale {
                self.remove_image(id);
            }
        }
    }

    /// Lazily uploads the RGBA buffer of `image_id` to a GPU [`TextureHandle`] on the UI thread.
    pub fn texture_for(&mut self, ctx: &Context, image_id: u32) -> Option<TextureHandle> {
        let entry = self.images.get_mut(&image_id)?;
        self.seq = self.seq.wrapping_add(1);
        entry.last_used_seq = self.seq;
        if let Some(tex) = &entry.texture {
            return Some(tex.clone());
        }
        let color_image = ColorImage::from_rgba_unmultiplied(
            [entry.decoded.width as usize, entry.decoded.height as usize],
            entry.decoded.rgba.as_slice(),
        );
        let handle = ctx.load_texture(
            format!("term-img-{image_id}"),
            color_image,
            TextureOptions::LINEAR,
        );
        entry.texture = Some(handle.clone());
        Some(handle)
    }
}
