//! When an editor's unsaved text has nothing due to save it.

use std::time::{Duration, Instant};

use super::Editor;

impl Editor {
    /// How long until this editor's text should be kept as a crash draft
    /// ([`tiny_core::crash::Drafts`]): `pause` after its last edit. `None` when it has no
    /// unsaved edits, or when a save after a pause is about to write them: `autosave` is on
    /// and nothing holds that save back (a save that failed, a change on disk, a deleted
    /// file).
    pub fn draft_due_in(&self, now: Instant, pause: Duration, autosave: bool) -> Option<Duration> {
        if !self.dirty {
            return None;
        }
        let saved_soon =
            autosave && self.save_error.is_none() && !self.disk_changed && !self.deleted;
        if saved_soon {
            return None;
        }
        Some(self.edited_at.map_or(Duration::ZERO, |edited| {
            pause.saturating_sub(now.saturating_duration_since(edited))
        }))
    }
}
