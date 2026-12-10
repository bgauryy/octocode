//! What the root chat's next message carries: editor excerpts, file references, images and
//! documents, each its own chip. Kept per session, like the draft.
use std::collections::HashMap;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// The most attachments one message carries. Each media file keeps its own limit
/// (`MAX_MEDIA_BYTES`).
pub(crate) const MAX_ATTACHMENTS: usize = 8;

pub(crate) struct Attachment {
    /// The workspace file it came from; `None` for a pasted image.
    pub(super) path: Option<PathBuf>,
    pub(super) label: String,
    pub(super) text: String,
    /// `(block type, MIME type, bytes)` of an image, a PDF or audio.
    pub(super) media: Option<(&'static str, &'static str, Vec<u8>)>,
}

/// An attachment still being read or encoded off the UI thread.
pub(super) type Loading = Arc<OnceLock<Result<Attachment, String>>>;

#[derive(Default)]
pub(crate) struct DraftContext {
    current: Vec<Attachment>,
    loading: Vec<Loading>,
    saved: HashMap<String, Vec<Attachment>>,
}

impl DraftContext {
    pub(crate) fn switch(&mut self, from: Option<&str>, to: Option<&str>) {
        let current = std::mem::take(&mut self.current);
        if let Some(from) = from
            && !current.is_empty()
        {
            self.saved.insert(from.to_owned(), current);
        }
        self.current = to.and_then(|to| self.saved.remove(to)).unwrap_or_default();
    }

    /// Adds `attachment`, replacing one with the same label. Refuses past the bound.
    pub(super) fn add(&mut self, attachment: Attachment) -> Result<(), String> {
        if let Some(same) = self
            .current
            .iter_mut()
            .find(|a| a.label == attachment.label)
        {
            *same = attachment;
            return Ok(());
        }
        if self.current.len() + self.loading.len() >= MAX_ATTACHMENTS {
            return Err(format!(
                "A message carries at most {MAX_ATTACHMENTS} attachments. Remove one first."
            ));
        }
        self.current.push(attachment);
        Ok(())
    }

    /// Starts an attachment that arrives later; `false` when the bound is reached.
    pub(super) fn start(&mut self, loading: Loading) -> bool {
        if self.current.len() + self.loading.len() >= MAX_ATTACHMENTS {
            return false;
        }
        self.loading.push(loading);
        true
    }

    /// Moves finished loads into the attachments. Returns their errors.
    pub(super) fn settle(&mut self) -> Vec<String> {
        let (done, waiting): (Vec<Loading>, Vec<Loading>) = std::mem::take(&mut self.loading)
            .into_iter()
            .partition(|loading| loading.get().is_some());
        self.loading = waiting;
        let mut errors = Vec::new();
        for loading in done {
            // The worker may still hold its handle for a moment after setting it.
            let lock = match Arc::try_unwrap(loading) {
                Ok(lock) => lock,
                Err(shared) => {
                    self.loading.push(shared);
                    continue;
                }
            };
            match lock.into_inner() {
                Some(Ok(attachment)) => {
                    if let Err(full) = self.add(attachment) {
                        errors.push(full);
                    }
                }
                Some(Err(error)) => errors.push(error),
                None => {}
            }
        }
        errors
    }

    /// The chips on the draft now.
    #[cfg(test)]
    pub(super) fn attached(&self) -> &[Attachment] {
        &self.current
    }

    pub(super) fn loading(&self) -> usize {
        self.loading.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.current.is_empty()
    }

    pub(in crate::agent) fn labels(&self) -> impl Iterator<Item = &str> {
        self.current.iter().map(|a| a.label.as_str())
    }

    pub(super) fn remove(&mut self, index: usize) {
        if index < self.current.len() {
            self.current.remove(index);
        }
    }

    pub(super) fn clear(&mut self) {
        self.current.clear();
    }

    /// Hands every chip to a message being sent or queued; the draft starts empty again.
    pub(crate) fn take_all(&mut self) -> Vec<Attachment> {
        std::mem::take(&mut self.current)
    }

    /// Puts a message's attachments back on the draft. Returns a notice for each that does
    /// not fit.
    pub(crate) fn restore(&mut self, attachments: Vec<Attachment>) -> Vec<String> {
        attachments
            .into_iter()
            .filter_map(|attachment| self.add(attachment).err())
            .collect()
    }
}

impl Attachment {
    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    /// A text attachment, for tests elsewhere in the chat.
    #[cfg(test)]
    pub(crate) fn note(label: &str) -> Self {
        Self {
            path: None,
            label: label.into(),
            text: format!("body of {label}"),
            media: None,
        }
    }
}

pub(super) fn has_media(attachments: &[Attachment]) -> bool {
    attachments.iter().any(|a| a.media.is_some())
}

/// `prompt` followed by every text attachment.
pub(super) fn with_texts(attachments: &[Attachment], prompt: &str) -> String {
    let mut out = prompt.to_owned();
    for attachment in attachments.iter().filter(|a| a.media.is_none()) {
        let _ = write!(
            out,
            "\n\nAttached editor context: {}\n{}",
            attachment.label, attachment.text
        );
    }
    out
}

/// One block per media attachment, and the previews of its PNG and JPEG images.
pub(super) fn media_blocks(attachments: &[Attachment]) -> (Vec<serde_json::Value>, Vec<Vec<u8>>) {
    let mut blocks = Vec::new();
    let mut previews = Vec::new();
    for attachment in attachments {
        let Some((kind, mime, bytes)) = &attachment.media else {
            continue;
        };
        let mut block = serde_json::json!({
            "type": kind,
            "mimeType": mime,
            "data": tiny_core::codec::encode_base64(bytes),
        });
        if *kind == "document" {
            block["name"] = serde_json::json!(attachment.label);
        }
        blocks.push(block);
        if *kind == "image" && matches!(*mime, "image/png" | "image/jpeg") {
            previews.push(bytes.clone());
        }
    }
    (blocks, previews)
}

#[cfg(test)]
mod tests {
    use super::{Attachment, DraftContext, MAX_ATTACHMENTS};

    fn text(label: &str) -> Attachment {
        Attachment {
            path: None,
            label: label.into(),
            text: format!("body of {label}"),
            media: None,
        }
    }

    #[test]
    fn attachments_add_up_to_the_bound_replace_by_label_and_follow_their_session() {
        let mut context = DraftContext::default();
        for i in 0..MAX_ATTACHMENTS {
            context.add(text(&i.to_string())).unwrap();
        }
        assert!(context.add(text("one more")).is_err());
        context.add(text("0")).unwrap();
        assert_eq!(context.labels().count(), MAX_ATTACHMENTS);
        context.remove(0);
        assert_eq!(context.labels().next(), Some("1"));
        let prompt = super::with_texts(&context.current, "check");
        assert!(prompt.starts_with("check\n\nAttached editor context: 1\nbody of 1"));
        context.switch(Some("a"), Some("b"));
        assert!(context.is_empty());
        context.switch(Some("b"), Some("a"));
        assert_eq!(context.labels().count(), MAX_ATTACHMENTS - 1);
    }

    #[test]
    fn several_media_attachments_each_get_a_block_and_images_a_preview() {
        let mut context = DraftContext::default();
        for (label, kind, mime) in [
            ("a.png", "image", "image/png"),
            ("b.pdf", "document", "application/pdf"),
        ] {
            context
                .add(Attachment {
                    path: None,
                    label: label.into(),
                    text: String::new(),
                    media: Some((kind, mime, vec![1, 2, 3])),
                })
                .unwrap();
        }
        let (blocks, previews) = super::media_blocks(&context.current);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1]["name"], "b.pdf");
        assert_eq!(previews.len(), 1);
    }
}
