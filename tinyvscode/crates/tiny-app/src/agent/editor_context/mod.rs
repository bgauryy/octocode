//! User-picked snapshots of editor text. They follow their root chat draft, never a sandbox.
mod attachments;
mod chips;
mod destination;
mod intake;
mod references;
mod send;
#[cfg(test)]
mod tests;

use crate::app::{App, Tab};
use crate::editor::{edit_ops, fileops};
use anyhow::{Result, anyhow, bail, ensure};
use std::{fmt::Write, path::Path};
use tiny_ui::design;

pub(super) use attachments::{Attachment, DraftContext, MAX_ATTACHMENTS};

/// Media blocks for the prompt, and the previews of the images among them.
pub(super) type MediaPrompt = (Vec<serde_json::Value>, Vec<Vec<u8>>);

fn media_mime_for_path(path: &Path) -> Option<(&'static str, &'static str)> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(("image", "image/png")),
        "jpg" | "jpeg" => Some(("image", "image/jpeg")),
        "webp" => Some(("image", "image/webp")),
        "gif" => Some(("image", "image/gif")),
        "pdf" => Some(("document", "application/pdf")),
        "wav" => Some(("audio", "audio/wav")),
        "mp3" => Some(("audio", "audio/mp3")),
        _ => None,
    }
}

impl App {
    fn context_path(&self, path: &Path) -> Result<String> {
        let label = self
            .chat_file_label(path)
            .ok_or_else(|| anyhow!("Choose a file inside a trusted workspace folder"))?;
        let (root, _) = self.owning_root(path).expect("labeled workspace file");
        fileops::confined(root, path.strip_prefix(root)?)?;
        ensure!(
            !path.is_symlink(),
            "Choose the original file inside the trusted folder"
        );
        Ok(label)
    }

    fn capture_context(&self) -> Result<Attachment> {
        let tab = self.tabs.get(self.focused_tab_index());
        let (path, suffix, text) = match tab {
            Some(Tab::Editor(editor)) => {
                let range = edit_ops::keys::selection(&self.ctx, editor);
                let (suffix, text) = excerpt(&editor.text, range);
                (&editor.path, suffix, text.to_owned())
            }
            Some(Tab::Viewer(viewer)) => {
                let Some((text, cut)) = viewer.selected_text_capped() else {
                    let label = self.context_path(&viewer.path)?;
                    if let Some((kind, mime)) = media_mime_for_path(&viewer.path) {
                        let (root, _) = self
                            .owning_root(&viewer.path)
                            .expect("labeled workspace file");
                        let rel = viewer.path.strip_prefix(root)?;
                        let bytes = tiny_core::agent::paths::read_confined(root, rel)?;
                        let limit = tiny_core::agent::direct::context::multimodal::MAX_MEDIA_BYTES;
                        ensure!(
                            !bytes.is_empty() && bytes.len() <= limit,
                            "Attachment must be non-empty and at most 8 MiB"
                        );
                        return Ok(Attachment {
                            path: Some(viewer.path.clone()),
                            label: format!("{label} ({kind})"),
                            text: String::new(),
                            media: Some((kind, mime, bytes)),
                        });
                    }
                    return Ok(Attachment {
                        path: Some(viewer.path.clone()),
                        label: format!("{label} (file reference)"),
                        text: format!("Workspace file reference: {label}"),
                        media: None,
                    });
                };
                ensure!(!cut, "Select fewer lines to attach this excerpt in full");
                let range = viewer.selected_range().expect("selected excerpt");
                (
                    &viewer.path,
                    format!(":L{}–L{}", range.start() + 1, range.end() + 1),
                    text,
                )
            }
            Some(Tab::Diff) => {
                let selected = self
                    .selected
                    .as_ref()
                    .ok_or_else(|| anyhow!("Select a file diff to attach"))?;
                let state = self
                    .diff
                    .as_ref()
                    .ok_or_else(|| anyhow!("Wait for the selected diff to load"))?;
                let path = self.root.join(&selected.change.path);
                let label = self.context_path(&path)?;
                let mut text = String::new();
                for (hi, hunk) in state.diff.hunks.iter().enumerate() {
                    for (li, line) in hunk.lines.iter().enumerate() {
                        if state.selected.is_empty() || state.selected.contains(&(hi, li)) {
                            let sign = match line.kind {
                                tiny_core::git::LineKind::Added => '+',
                                tiny_core::git::LineKind::Removed => '-',
                                tiny_core::git::LineKind::Context => ' ',
                            };
                            let _ = writeln!(
                                text,
                                "old {} new {} | {sign}{}",
                                line.old_no.map_or_else(|| "—".into(), |n| n.to_string()),
                                line.new_no.map_or_else(|| "—".into(), |n| n.to_string()),
                                line.text
                            );
                        }
                    }
                }
                ensure!(!text.is_empty(), "This diff has no text lines to attach");
                return Ok(Attachment {
                    path: Some(path),
                    label: format!("{label} (diff)"),
                    text,
                    media: None,
                });
            }
            _ => bail!("Open a text file, image, PDF, or diff to add editor context"),
        };
        let label = self.context_path(path)?;
        Ok(Attachment {
            path: Some(path.clone()),
            label: format!("{label}{suffix}"),
            text,
            media: None,
        })
    }

    pub(crate) fn attach_editor_context(&mut self) {
        if self.restricted || self.workspace_spec.is_empty() {
            self.notify("Trust the workspace to add editor context to chat", true);
            return;
        }
        self.sync_agent_profile();
        match self.capture_context() {
            Ok(attachment) if self.structured_profile_selected() => {
                self.stage_context(attachment);
            }
            Ok(attachment) => self.agent.pending_context = Some(attachment),
            Err(error) => self.fail(error),
        }
    }

    fn stage_context(&mut self, attachment: Attachment) {
        self.agent.acp.active_slot = 0;
        if let Err(full) = self.agent.acp.context.add(attachment) {
            return self.notify(full, true);
        }
        self.agent.acp.browser.open = Some(false);
        if self.in_split_dock() {
            self.agent.tab = crate::agent::AgentTab::Chat;
            self.show_agent_panel = true;
            self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;
            self.agent.acp.focus_input = true;
        } else {
            self.focus_structured_chat();
        }
    }

    /// The height stacked above the composer field: the attachment chips and the queue.
    pub(super) fn context_chip_height(&self) -> f32 {
        let acp = &self.agent.acp;
        let queued = acp
            .queue_of(acp.active_slot)
            .map_or(0.0, crate::agent::composer::queue_rows::height);
        if acp.active_slot == 0 && self.has_chips() {
            design::BUTTON + design::UNIT + queued
        } else {
            queued
        }
    }

    pub(super) fn remove_editor_context(&mut self) {
        self.agent.acp.context.clear();
    }

    /// Checks that every attached file is still inside its trusted folder.
    fn attached_paths_allowed(&self, attachments: &[Attachment]) -> Result<()> {
        for path in attachments.iter().filter_map(|a| a.path.as_deref()) {
            self.context_path(path)?;
        }
        Ok(())
    }

    /// `prompt` with its text attachments, when it carries some and no media.
    fn contextual_prompt(
        &self,
        prompt: &str,
        attachments: &[Attachment],
    ) -> Result<Option<String>> {
        self.attached_paths_allowed(attachments)?;
        if attachments.is_empty() || attachments::has_media(attachments) {
            return Ok(None);
        }
        Ok(Some(attachments::with_texts(attachments, prompt)))
    }

    /// The prompt as content blocks, when it carries an image, a PDF or audio.
    pub(super) fn contextual_media_blocks(
        &self,
        prompt: &str,
        attachments: &[Attachment],
    ) -> Result<Option<MediaPrompt>> {
        self.attached_paths_allowed(attachments)?;
        if !attachments::has_media(attachments) {
            return Ok(None);
        }
        let (mut blocks, previews) = attachments::media_blocks(attachments);
        let text = attachments::with_texts(attachments, prompt);
        blocks.push(serde_json::json!({ "type": "text", "text": text }));
        Ok(Some((blocks, previews)))
    }
}

fn excerpt(text: &str, range: Option<(usize, usize)>) -> (String, &str) {
    let Some((lo, hi)) = range.filter(|(lo, hi)| lo < hi) else {
        return (String::new(), text);
    };
    let mut indices = text.char_indices();
    let lo_byte = indices.nth(lo).map_or(text.len(), |(i, _)| i);
    let hi_byte = indices.nth(hi - lo - 1).map_or(text.len(), |(i, _)| i);
    let excerpt = &text[lo_byte..hi_byte];
    let first = text[..lo_byte].bytes().filter(|b| *b == b'\n').count() + 1;
    let last = first
        + excerpt
            .strip_suffix('\n')
            .unwrap_or(excerpt)
            .bytes()
            .filter(|b| *b == b'\n')
            .count();
    (format!(":L{first}–L{last}"), excerpt)
}
