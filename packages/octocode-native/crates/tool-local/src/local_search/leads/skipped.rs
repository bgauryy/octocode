//! What a page discloses of the paths its walk skipped.

use super::*;

impl Found<'_> {
    /// The causes the walk skipped paths by, so the lead over them lifts
    /// each in one call: a dot directory the default prune also names
    /// (`.github`, `.cache`), or a dot file the default excludes match, sits
    /// behind both.
    pub(super) fn skipped_causes(&self) -> Vec<Cause> {
        octocode_tools_shared::leads::skipped::skipped_causes(self.skipped)
    }

    /// The ignored, default-excluded and hidden paths on the first page, one
    /// counted entry per cause and rule (the `includeSkipped` lead reaches
    /// each); a policy-withheld entry is never named: each directory holding
    /// some is one entry counting them, by reason (B143). An empty page that
    /// discloses them names them per directory at the top of its walk
    /// ([`Self::discloses_skipped`]).
    pub(super) fn skipped_paths(&self) -> Result<Option<SkippedPaths>, ToolError> {
        if self.discloses_skipped() {
            return octocode_tools_shared::leads::skipped::scoped_ledger(
                self.root,
                self.skipped,
                Default::default(),
                false,
            );
        }
        let walked = octocode_tools_shared::leads::skipped::ledger_entries(
            self.root,
            self.skipped,
            Default::default(),
        );
        octocode_tools_shared::leads::skipped::skipped_paths(walked, false, !self.walk_complete)
    }

    /// Chars the `skippedPaths` a page of hits discloses take in its row
    /// (`,"skippedPaths":…`), before the page is cut: its walk's ledger on
    /// the page that opens the search, none on a later one. Each path is
    /// priced as the response names it
    /// ([`octocode_runtime_base::response::paths::shown_path`]), not as the
    /// walk holds it.
    pub(in crate::local_search) fn skipped_paths_chars(
        &self,
        paths: &octocode_runtime_base::policy::path::PathPolicy,
    ) -> Result<usize, ToolError> {
        if !self.first_page() {
            return Ok(0);
        }
        Ok(self.skipped_paths()?.map_or(0, |skipped| {
            let mut shown = serde_json::to_value(&skipped).unwrap_or_default();
            for entry in shown["entries"].as_array_mut().into_iter().flatten() {
                if let Some(path) = entry["path"].as_str() {
                    entry["path"] =
                        octocode_runtime_base::response::paths::shown_path(paths, path).into();
                }
            }
            ",\"skippedPaths\":".len()
                + octocode_engine::json_size::utf16_units(&shown).unwrap_or(0)
        }))
    }

    /// Whether this page is the empty first page of a whole directory walk
    /// that skipped paths a flag lifts: it says they were not searched and
    /// offers the searches over them.
    pub(super) fn discloses_skipped(&self) -> bool {
        self.empty
            && self.walk_complete
            && self.first_page()
            && !self.root.is_file()
            && !names_nothing(self.skipped)
    }
}
