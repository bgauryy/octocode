//! User-picked snapshots of editor text. They follow their root chat draft, never a sandbox.
mod destination;
mod references;
mod send;
#[cfg(test)]
mod tests;

use crate::app::{App, Tab};
use crate::editor::{edit_ops, fileops};
use anyhow::{Result, anyhow, bail, ensure};
use std::{
    collections::HashMap,
    fmt::Write,
    path::{Path, PathBuf},
};
use tiny_ui::design;

#[derive(Default)]
pub(super) struct DraftContext {
    current: Option<Attachment>,
    saved: HashMap<String, Attachment>,
}

impl DraftContext {
    pub(super) fn switch(&mut self, from: Option<&str>, to: Option<&str>) {
        if let Some(attachment) = self.current.take()
            && let Some(from) = from
        {
            self.saved.insert(from.to_owned(), attachment);
        }
        self.current = to.and_then(|to| self.saved.remove(to));
    }
}

pub(super) type MediaPrompt = (Vec<serde_json::Value>, Option<Vec<u8>>);

pub(super) struct Attachment {
    path: PathBuf,
    label: String,
    text: String,
    media: Option<(&'static str, &'static str, Vec<u8>)>,
}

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
                            path: viewer.path.clone(),
                            label: format!("{label} ({kind})"),
                            text: String::new(),
                            media: Some((kind, mime, bytes)),
                        });
                    }
                    return Ok(Attachment {
                        path: viewer.path.clone(),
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
                    path,
                    label: format!("{label} (diff)"),
                    text,
                    media: None,
                });
            }
            _ => bail!("Open a text file, image, PDF, or diff to add editor context"),
        };
        let label = self.context_path(path)?;
        Ok(Attachment {
            path: path.clone(),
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
        if !self.agent.acp.queue.is_empty() {
            self.notify(
                "Wait for the queued message before replacing its context",
                false,
            );
            return;
        }
        self.agent.acp.active_slot = 0;
        self.agent.acp.context.current = Some(attachment);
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

    /// The height stacked above the composer field: the context chip and the queued messages.
    pub(super) fn context_chip_height(&self) -> f32 {
        let acp = &self.agent.acp;
        let queued = acp
            .queue_of(acp.active_slot)
            .map_or(0.0, crate::agent::composer::queue_rows::height);
        if acp.active_slot == 0 && acp.context.current.is_some() {
            design::BUTTON + design::UNIT + queued
        } else {
            queued
        }
    }

    /// When the footer is only tall enough for the draft and actions, use the file button's slot.
    pub(super) fn draw_editor_context(&mut self, ui: &mut egui::Ui) -> Option<String> {
        if self.agent.acp.active_slot != 0 {
            return None;
        }
        let context = self.agent.acp.context.current.as_ref()?;
        if ui.available_height() < design::BUTTON * 3.0 {
            return Some(context.label.clone());
        }
        let basename = Path::new(&context.label)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&context.label);
        let fill = tiny_ui::theme::mix(self.theme.panel, self.theme.accent, 0.18);
        let text = egui::RichText::new(format!(
            "{}  {basename}  {}",
            tiny_ui::file_icons::TEXT,
            tiny_ui::icons::CLOSE
        ))
        .color(self.theme.text);
        let enabled = self.agent.acp.queue.is_empty();
        let chip = ui
            .add_enabled(
                enabled,
                egui::Button::new(text)
                    .truncate()
                    .fill(fill)
                    .corner_radius(design::RADIUS_CARD),
            )
            .on_hover_text(format!("Remove attached context · {}", context.label));
        chip.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Remove attached context")
        });
        crate::shell::smoke::publish_button(ui.ctx(), "Remove attached context", chip.rect);
        if chip.clicked() {
            self.agent.acp.context.current = None;
        }
        None
    }

    pub(super) fn remove_editor_context(&mut self) {
        if self.agent.acp.queue.is_empty() {
            self.agent.acp.context.current = None;
        }
    }

    fn contextual_prompt(&self, prompt: &str) -> Result<Option<String>> {
        let Some(attachment) = &self.agent.acp.context.current else {
            return Ok(None);
        };
        self.context_path(&attachment.path)?;
        if attachment.media.is_some() {
            return Ok(None);
        }
        Ok(Some(format!(
            "{prompt}\n\nAttached editor context: {}\n{}",
            attachment.label, attachment.text
        )))
    }

    pub(super) fn contextual_media_blocks(&self, prompt: &str) -> Result<Option<MediaPrompt>> {
        let Some(attachment) = &self.agent.acp.context.current else {
            return Ok(None);
        };
        self.context_path(&attachment.path)?;
        let Some((kind, mime, bytes)) = &attachment.media else {
            return Ok(None);
        };
        let b64 = tiny_core::codec::encode_base64(bytes);
        let mut block = serde_json::json!({
            "type": kind,
            "mimeType": mime,
            "data": b64,
        });
        if *kind == "document" {
            block["name"] = serde_json::json!(attachment.label);
        }
        let img_preview = (*kind == "image" && matches!(*mime, "image/png" | "image/jpeg"))
            .then(|| bytes.clone());
        Ok(Some((
            vec![block, serde_json::json!({ "type": "text", "text": prompt })],
            img_preview,
        )))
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
