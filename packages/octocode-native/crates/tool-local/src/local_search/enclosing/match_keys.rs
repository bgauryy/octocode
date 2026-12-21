//! JSON and TOML key paths, priced and published from one redacted read.
use super::super::layout::Layout;
use super::super::types::SearchFile;
use super::super::verify::PageScope;
use super::{row_lines, shown_bytes};
use octocode_engine::types::{TextSearchFile, TextSearchMatch};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::ToolError;
use std::collections::{BTreeMap, HashMap};

/// Only the files and lines of the first, unkeyed page can make the cut.
#[derive(Default)]
pub(in super::super) struct KeyPaths(HashMap<String, BTreeMap<usize, String>>);

fn hit_lines(hit: &TextSearchMatch) -> std::ops::RangeInclusive<usize> {
    hit.line as usize..=hit.last_line.unwrap_or(hit.line).max(hit.line) as usize
}

impl KeyPaths {
    pub(in super::super) fn of(
        scope: &PageScope<'_, impl CancellationCheck>,
        files: &[TextSearchFile],
        layout: &Layout,
    ) -> Result<Self, ToolError> {
        let mut paths = Self::default();
        if layout.list || super::super::local_search_query::minify(scope.query) {
            return Ok(paths);
        }
        for (index, rows) in &layout.shown {
            let file = &files[*index];
            if !octocode_tools_shared::match_keys::is_keyed_path(std::path::Path::new(&file.path)) {
                continue;
            }
            scope.cancel.check().map_err(ToolError::cancelled)?;
            let source = scope.output_root.join(&file.path);
            super::super::verify::validate_matched(scope.paths, &source)?;
            let Some(bytes) = shown_bytes(&source, (scope.expected_digest)(&source)) else {
                continue;
            };
            let limit = octocode_runtime_base::security::SourceLimits::REAL.whole_source;
            let Ok(shown) = scope
                .security
                .validate_text_bytes(&bytes, Some(&source), limit)
            else {
                continue;
            };
            let mut lines = file.matches[rows.clone()]
                .iter()
                .flat_map(hit_lines)
                .collect::<Vec<_>>();
            lines.sort_unstable();
            lines.dedup();
            let keys =
                octocode_tools_shared::match_keys::line_key_paths(&source, &shown.content, &lines);
            if !keys.is_empty() {
                paths
                    .0
                    .insert(file.path.clone(), keys.into_iter().collect());
            }
        }
        Ok(paths)
    }

    pub(in super::super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(in super::super) fn contains(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    pub(in super::super) fn file_cost(&self, file: &TextSearchFile) -> usize {
        if self.contains(&file.path) {
            r#","matchKeys":{}"#.len()
        } else {
            0
        }
    }

    pub(in super::super) fn row_cost(&self, file: &TextSearchFile, row: usize) -> usize {
        let Some(keys) = self.0.get(&file.path) else {
            return 0;
        };
        keys.range(hit_lines(&file.matches[row]))
            .map(|(line, key)| {
                line.to_string().len()
                    + r#""":"","#.len()
                    + octocode_engine::json_size::string_body_units(key)
            })
            .sum()
    }

    /// A verified page may hold fewer rows. Keep only their keys, once
    /// each, even where several hits lie on the same line.
    pub(in super::super) fn annotate(mut self, files: &mut [SearchFile]) {
        for file in files {
            let Some(mut keys) = self.0.remove(&file.path) else {
                continue;
            };
            for line in file.matches.iter().flatten().flat_map(row_lines) {
                let line = line as usize;
                if let Some(key) = keys.remove(&line) {
                    file.match_keys.push((line, key));
                }
            }
            file.match_keys.sort_unstable_by_key(|(line, _)| *line);
        }
    }
}
