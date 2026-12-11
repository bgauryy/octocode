use std::collections::HashMap;

use super::{SessionBrowser, Source, Ui, design, icons, publish_button, row};
use egui::TextEdit;

pub(super) enum ListEntry {
    Group(&'static str),
    Session {
        index: usize,
        archived: bool,
        age: Option<u64>,
    },
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    slot: usize,
    archived: bool,
    query: String,
    rows_ptr: usize,
    rows_len: usize,
    /// Every row's id, title and update time: a row edited or replaced in place (same
    /// buffer, same length) must still rebuild the list.
    rows_hash: u64,
    archive_rev: u64,
    time_bucket: Option<u64>,
}

/// Hashes each row's identity and what the list shows, without allocating.
fn rows_hash(rows: &[tiny_core::agent::acp::SessionSummary]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    for row in rows {
        (&row.id, &row.title, row.updated_at_unix).hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Default)]
pub(super) struct FilteredCache {
    key: Option<CacheKey>,
    pub(super) entries: Vec<ListEntry>,
    pub(super) has_dates: bool,
    #[cfg(test)]
    pub(super) builds: usize,
}

impl FilteredCache {
    pub(super) fn sync(
        &mut self,
        slot: usize,
        archived: bool,
        raw_query: &str,
        source: &Source<'_>,
        archive_flags: &mut HashMap<String, bool>,
        archive_rev: u64,
    ) -> anyhow::Result<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|t| t.as_secs());
        let key = CacheKey {
            slot,
            archived,
            query: raw_query.to_owned(),
            rows_ptr: source.rows.as_ptr().addr(),
            rows_len: source.rows.len(),
            rows_hash: rows_hash(source.rows),
            archive_rev,
            time_bucket: now.map(|t| t / 60),
        };
        if self.key.as_ref() == Some(&key) {
            return Ok(());
        }
        let query = raw_query.trim().to_lowercase();
        self.entries.clear();
        self.has_dates = false;
        let mut previous_group = None;
        for (index, item) in source.rows.iter().enumerate() {
            if !query.is_empty() && !contains_lowercased(&item.title, &query) {
                continue;
            }
            let flag = if let Some(flag) = archive_flags.get(&item.id) {
                *flag
            } else {
                let stored = source
                    .store
                    .map(|s| s.choice(&source.key(&item.id)))
                    .transpose()?
                    .flatten()
                    .is_some();
                archive_flags.insert(item.id.clone(), stored);
                stored
            };
            if archived != flag {
                continue;
            }
            let age = item
                .updated_at_unix
                .zip(now)
                .map(|(updated, now)| now.saturating_sub(updated));
            if age.is_some() {
                self.has_dates = true;
            }
            if let Some(group) = age
                .map(row::age_group)
                .or(previous_group.map(|_| "Date unavailable"))
                && previous_group != Some(group)
            {
                self.entries.push(ListEntry::Group(group));
                previous_group = Some(group);
            }
            self.entries.push(ListEntry::Session {
                index,
                archived: flag,
                age,
            });
        }
        self.key = Some(key);
        #[cfg(test)]
        {
            self.builds += 1;
        }
        Ok(())
    }
}

impl SessionBrowser {
    pub(super) fn filters(&mut self, ui: &mut Ui) {
        let search = ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Search sessions")
                .margin(egui::Margin {
                    left: 24,
                    right: 6,
                    top: 4,
                    bottom: 4,
                })
                .desired_width(f32::INFINITY),
        );
        let ink = ui.visuals().weak_text_color();
        let glyph = design::label_galley(ui, icons::SEARCH, design::TEXT, ink, f32::INFINITY);
        design::paint_centered(
            ui,
            search.rect.left_center() + egui::vec2(12.0, 0.0),
            glyph,
            ink,
        );
        publish_button(ui.ctx(), "Search sessions", search.rect);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = design::UNIT;
            for (archive, title, label) in [
                (false, "Recent", "Recent sessions"),
                (true, "Archived", "Archived sessions"),
            ] {
                let tab = design::tab(
                    ui,
                    design::TabKind::View,
                    title,
                    self.archived == archive,
                    false,
                    label,
                );
                publish_button(ui.ctx(), label, tab.response.rect);
                if tab.response.clicked() {
                    self.archived = archive;
                }
            }
        });
    }
}

/// Whether `text`, lowercased, contains `needle` (already lowercased). Compares in place: the
/// list asks this of every title on every frame while a filter is typed.
pub(super) fn contains_lowercased(text: &str, needle: &str) -> bool {
    text.char_indices().any(|(at, _)| {
        let mut lowered = text[at..].chars().flat_map(char::to_lowercase);
        needle.chars().all(|wanted| lowered.next() == Some(wanted))
    }) || needle.is_empty()
}
