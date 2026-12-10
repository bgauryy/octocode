//! Visible local images are decoded on one bounded worker. HTTP images are ordinary explicit links.
use super::Folder;
use egui::{ColorImage, Context, Id, TextStyle, TextureHandle, TextureOptions, Vec2};
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

const PREVIEWS: usize = 24;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, PartialEq)]
enum Source {
    Workspace(Arc<str>),
    Inline(Arc<[u8]>),
}

pub(crate) struct Picture {
    id: u64,
    source: Source,
    size: Vec2,
}

impl Picture {
    pub(crate) fn workspace(href: &str) -> Option<Self> {
        let name = href.split('#').next()?.to_ascii_lowercase();
        if name.starts_with("http:")
            || name.starts_with("https:")
            || ![".png", ".jpg", ".jpeg"].iter().any(|s| name.ends_with(s))
        {
            return None;
        }
        Some(Self::new(Source::Workspace(Arc::from(href))))
    }

    pub(crate) fn inline(bytes: Arc<[u8]>) -> Self {
        Self::new(Source::Inline(bytes))
    }

    fn new(source: Source) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            source,
            size: Vec2::ZERO,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, folder: &Folder) {
        match self.preview(ui.ctx(), folder) {
            Thumbnail::Ready(texture) => {
                // A card's corners and hairline, so a picture sits like the other cards.
                let response = ui.add(
                    egui::Image::new((texture.id(), self.size(ui.available_width())))
                        .corner_radius(tiny_ui::design::RADIUS_CARD)
                        .sense(egui::Sense::click()),
                );
                ui.painter().rect_stroke(
                    response.rect,
                    tiny_ui::design::RADIUS_CARD,
                    tiny_ui::design::line(ui),
                    egui::StrokeKind::Inside,
                );
                self.inspect(ui, &texture, response);
            }
            Thumbnail::Loading => {
                ui.weak("Loading image…");
            }
            Thumbnail::Unavailable => {
                ui.weak("Image preview unavailable");
            }
        }
    }

    fn inspect(&self, ui: &egui::Ui, texture: &TextureHandle, response: egui::Response) {
        let id = Id::unique(("chat-image-preview", self.id));
        crate::shell::smoke::publish_button(ui.ctx(), "Enlarge image preview", response.rect);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Enlarge image preview")
        });
        let mut open =
            ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false)) || response.clicked();
        response.on_hover_text("Enlarge image preview");
        egui::Window::new("Image preview")
            .id(id)
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.add(
                    egui::Image::new((texture.id(), texture.resolution_vec2()))
                        .max_size(ui.available_size())
                        .maintain_aspect_ratio(true),
                );
            });
        ui.data_mut(|data| data.insert_temp(id, open));
    }

    pub(crate) fn encoded_bytes(&self) -> usize {
        match &self.source {
            Source::Inline(b) => b.len(),
            Source::Workspace(_) => 0,
        }
    }

    pub(crate) fn keep(&mut self, old: &Self) {
        if self.source == old.source {
            self.id = old.id;
            self.size = old.size;
        }
    }

    pub(crate) fn size(&self, width: f32) -> Vec2 {
        self.size * (width / self.size.x.max(1.0)).clamp(0.0, 1.0)
    }

    pub(crate) fn layout_size(&self, ui: &egui::Ui, width: f32) -> Vec2 {
        let size = self.size(width);
        if size == Vec2::ZERO {
            let label = Self::status_galley(ui, "Image preview unavailable", width);
            label.size()
        } else {
            size
        }
    }

    fn status_galley(ui: &egui::Ui, text: &str, width: f32) -> Arc<egui::Galley> {
        ui.painter().layout(
            text.to_owned(),
            TextStyle::Small.resolve(ui.style()),
            ui.visuals().weak_text_color(),
            width,
        )
    }

    pub(crate) fn paint(
        &mut self,
        ui: &egui::Ui,
        folder: &Folder,
        at: egui::Pos2,
        width: f32,
    ) -> bool {
        let old = self.size(width);
        let thumbnail = self.preview(ui.ctx(), folder);
        let texture = match thumbnail {
            Thumbnail::Ready(texture) => texture,
            Thumbnail::Loading | Thumbnail::Unavailable => {
                let label = if matches!(thumbnail, Thumbnail::Loading) {
                    "Loading image…"
                } else {
                    "Image preview unavailable"
                };
                let galley = Self::status_galley(ui, label, width);
                ui.painter()
                    .galley(at, galley, ui.visuals().weak_text_color());
                return false;
            }
        };
        let size = self.size(width);
        let response = ui.interact(
            egui::Rect::from_min_size(at, size),
            Id::unique(("chat-picture", self.id)),
            egui::Sense::click(),
        );
        self.inspect(ui, &texture, response);
        ui.painter().image(
            texture.id(),
            egui::Rect::from_min_size(at, size),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        if old != size {
            ui.ctx().request_repaint();
        }
        old != size
    }

    pub(crate) fn preview(&mut self, ctx: &Context, folder: &Folder) -> Thumbnail {
        let cache = ctx.data_mut(|d| {
            d.get_temp_mut_or_insert_with(Id::unique("chat-thumbnail-cache"), || {
                Arc::new(Mutex::new(Cache::new()))
            })
            .clone()
        });
        let mut cache = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = cache.entries.iter().position(|(id, _)| *id == self.id) {
            let entry = cache.entries.remove(i).expect("known cache entry");
            let ready = entry.1.get().cloned();
            cache.entries.push_back(entry);
            return match ready {
                Some(Some(texture)) => {
                    let pixels = texture.resolution_vec2();
                    let scale = (360.0 / pixels.x).min(180.0 / pixels.y).min(1.0);
                    self.size = pixels * scale;
                    Thumbnail::Ready(texture)
                }
                Some(None) => Thumbnail::Unavailable,
                None => Thumbnail::Loading,
            };
        }
        let output = Arc::new(OnceLock::new());
        let task = Task {
            folder: folder.clone(),
            source: self.source.clone(),
            ctx: ctx.clone(),
            out: Arc::clone(&output),
        };
        if cache.tx.try_send(task).is_ok() {
            if cache.entries.len() >= PREVIEWS {
                cache.entries.pop_front();
            }
            cache.entries.push_back((self.id, output));
        }
        Thumbnail::Loading
    }
}

pub(crate) enum Thumbnail {
    Loading,
    Unavailable,
    Ready(TextureHandle),
}
type Output = Arc<OnceLock<Option<TextureHandle>>>;

struct Task {
    folder: Folder,
    source: Source,
    ctx: Context,
    out: Output,
}
struct Cache {
    tx: mpsc::SyncSender<Task>,
    entries: VecDeque<(u64, Output)>,
}

impl Cache {
    fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Task>(4);
        std::thread::spawn(move || {
            for task in rx {
                let image = decode(&task.folder, &task.source);
                let tex = image.map(|im| {
                    task.ctx
                        .load_texture("chat thumbnail", im, TextureOptions::LINEAR)
                });
                let _ = task.out.set(tex);
                task.ctx.request_repaint();
            }
        });
        Self {
            tx,
            entries: VecDeque::new(),
        }
    }
}

fn decode(folder: &Folder, source: &Source) -> Option<ColorImage> {
    let file_bytes;
    let bytes = match source {
        Source::Inline(bytes) => bytes.as_ref(),
        Source::Workspace(href) => {
            let (path, _) = folder.file(href).ok()?;
            file_bytes = tiny_core::agent::paths::read_confined(&path.root, &path.root_rel).ok()?;
            &file_bytes
        }
    };
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 << 20);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let rgba = decoded.into_rgba8();
    let pixels = if rgba.width() > 720 || rgba.height() > 360 {
        let (nw, nh) = fit_within(rgba.width(), rgba.height(), 720, 360);
        image::imageops::thumbnail(&rgba, nw, nh)
    } else {
        rgba
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    ))
}

fn fit_within(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h, mw, mh) = (
        u64::from(width.max(1)),
        u64::from(height.max(1)),
        u64::from(max_w),
        u64::from(max_h),
    );
    if w * mh >= mw * h {
        let nh = u32::try_from((h * mw + w / 2) / w).unwrap_or(1).max(1);
        (max_w, nh)
    } else {
        let nw = u32::try_from((w * mh + h / 2) / h).unwrap_or(1).max(1);
        (nw, max_h)
    }
}

#[cfg(test)]
mod tests;
