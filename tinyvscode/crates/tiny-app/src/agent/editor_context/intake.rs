//! Attachments that arrive without the editor: an image pasted into the draft, and files or
//! images dropped onto the composer. Reading and encoding run off the UI thread; the same
//! confinement and size limit apply as to an image or PDF attached from its viewer.
use std::path::Path;
use std::sync::{Arc, OnceLock};

use egui::{ColorImage, Context, Event, Rect};

use super::attachments::{Attachment, Loading};
use crate::app::App;
use crate::shell::dnd;
use tiny_core::agent::direct::context::multimodal::MAX_MEDIA_BYTES;

/// Runs `make` on a worker and hands its attachment to the draft when it is ready.
fn load(
    ctx: &Context,
    make: impl FnOnce() -> Result<Attachment, String> + Send + 'static,
) -> Loading {
    let loading: Loading = Arc::new(OnceLock::new());
    let out = Arc::clone(&loading);
    let repaint = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("chat-attachment".into())
        .spawn(move || {
            let _ = out.set(make());
            repaint.request_repaint();
        });
    if spawned.is_err() {
        let _ = loading.set(Err("Could not start reading the attachment".to_owned()));
    }
    loading
}

/// A pasted image as a PNG attachment.
fn encode(image: &ColorImage, label: String) -> Result<Attachment, String> {
    use image::ImageEncoder as _;
    let [width, height] = image.resolution();
    let rgba: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &rgba,
            u32::try_from(width).map_err(|e| e.to_string())?,
            u32::try_from(height).map_err(|e| e.to_string())?,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| format!("Could not encode the pasted image. {error}"))?;
    if png.len() > MAX_MEDIA_BYTES {
        return Err("A pasted image must be at most 8 MiB as PNG".to_owned());
    }
    Ok(Attachment {
        path: None,
        label,
        text: String::new(),
        media: Some(("image", "image/png", png)),
    })
}

/// A dropped workspace file: an image, PDF or audio file as media, anything else as a
/// reference the agent reads itself.
fn read(root: &Path, relative: &Path, label: &str) -> Result<Attachment, String> {
    let path = root.join(relative);
    let Some((kind, mime)) = super::media_mime_for_path(&path) else {
        return Ok(Attachment {
            text: format!("Workspace file reference: {label}"),
            label: format!("{label} (file reference)"),
            path: Some(path),
            media: None,
        });
    };
    let bytes = tiny_core::agent::paths::read_confined(root, relative)
        .map_err(|error| format!("Could not read {label}. {error}"))?;
    if bytes.is_empty() || bytes.len() > MAX_MEDIA_BYTES {
        return Err("Attachment must be non-empty and at most 8 MiB".to_owned());
    }
    Ok(Attachment {
        label: format!("{label} ({kind})"),
        text: String::new(),
        path: Some(path),
        media: Some((kind, mime, bytes)),
    })
}

impl App {
    fn begin(&mut self, loading: Loading) {
        if !self.agent.acp.context.start(loading) {
            self.notify(
                format!(
                    "A message carries at most {} attachments. Remove one first.",
                    super::attachments::MAX_ATTACHMENTS
                ),
                true,
            );
        }
    }

    /// Takes an image pasted into the focused root draft.
    pub(in crate::agent) fn take_pasted_images(&mut self, ctx: &Context) {
        let images: Vec<Arc<ColorImage>> = ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::PasteImage(image) => Some(Arc::clone(image)),
                    _ => None,
                })
                .collect()
        });
        for image in images {
            let label = format!("Pasted image {}×{}", image.width(), image.height());
            self.begin(load(ctx, move || encode(&image, label)));
        }
    }

    /// Attaches files dropped from the system onto the composer at `rect`.
    pub(in crate::agent) fn composer_drop_zone(&mut self, ui: &egui::Ui, rect: Rect) {
        let ctx = ui.ctx();
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        if matches!(dnd::active_drag(ctx), Some(dnd::DragSource::External(_))) {
            tiny_ui::design::drop_target(ui, rect, self.theme.accent, true, true);
            dnd::set_badge(ctx, "Attach to the message", true);
        }
        let dropped = dnd::pending_os_drops(ctx);
        if dropped.is_empty() {
            return;
        }
        dnd::mark_os_drop_consumed(ctx);
        for path in dropped {
            self.attach_dropped(ctx, &path);
        }
    }

    pub(in crate::agent) fn attach_dropped(&mut self, ctx: &Context, path: &Path) {
        if !path.is_file() {
            return self.notify("Drop files, not folders, onto the message", true);
        }
        let label = match self.context_path(path) {
            Ok(label) => label,
            Err(error) => return self.fail(error),
        };
        let Some((root, _)) = self.owning_root(path) else {
            return;
        };
        let (root, relative) = (
            root.to_owned(),
            path.strip_prefix(root).unwrap_or(path).to_owned(),
        );
        self.begin(load(ctx, move || read(&root, &relative, &label)));
    }
}

#[cfg(test)]
mod tests {
    use super::{encode, read};

    #[test]
    fn a_pasted_image_becomes_a_png_and_a_dropped_text_file_a_reference() {
        let image = egui::ColorImage::filled([2, 3], egui::Color32::WHITE);
        let attachment = encode(&image, "Pasted image 2×3".into()).unwrap();
        let (kind, mime, png) = attachment.media.unwrap();
        assert_eq!((kind, mime), ("image", "image/png"));
        assert!(png.starts_with(b"\x89PNG"));
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("notes.md"), "plan").unwrap();
        let reference = read(root.path(), "notes.md".as_ref(), "notes.md").unwrap();
        assert!(reference.media.is_none() && reference.text.contains("notes.md"));
        std::fs::write(root.path().join("chart.png"), b"").unwrap();
        assert!(read(root.path(), "chart.png".as_ref(), "chart.png").is_err());
    }
}
