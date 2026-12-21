//! `files`: paths found by name or metadata, sorted, path-ordered rows
//! grouped like `tree` ([`super::listing`] runs it).
use super::probe::FilterProbe;

use octocode_contract_types::{
    StructureSearchEntryType, StructureSearchQueryFiles, StructureSearchSort,
};
use octocode_engine::num::saturating_u32;
use octocode_engine::types::{EntryType, FileSystemQueryOptions};
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::variant_field::non_empty;

// Engine-unit views over the generated `files` query.

/// Levels below `path` (1 = its children), as `tree` and the engine
/// count them.
fn depth(value: Option<std::num::NonZeroU64>) -> Option<u32> {
    value.map(|depth| saturating_u32(depth.get()))
}
fn include_globs(query: &StructureSearchQueryFiles) -> Option<Vec<String>> {
    non_empty(&query.include)
}
/// The engine's entry filter for an `entryType`; `tree` and `files` share it.
pub(super) fn entry_kind(kind: StructureSearchEntryType) -> EntryType {
    match kind {
        StructureSearchEntryType::File => EntryType::File,
        StructureSearchEntryType::Directory => EntryType::Directory,
    }
}
fn permission_bits(query: &StructureSearchQueryFiles) -> Option<String> {
    query.permissions.as_ref().map(ToString::to_string)
}

super::listing::listing_fields!(StructureSearchQueryFiles {
    /// Rows grouped by directory.
    const LAYOUT: &'static str = "workspaceRelativeDirGroups";
    fn sort(&self) -> StructureSearchSort {
        self.sort.clone()
    }
    /// Path order is the walk order (name-sorted, depth-first), so the first
    /// `limit` matches are final once found: the walk stops there. Other
    /// sorts rank the whole walk.
    fn early_exit(&self) -> bool {
        is_traversal(&self.sort)
    }
    fn filter_probe(&self, root: &std::path::Path) -> Result<FilterProbe, ToolError> {
        FilterProbe::new(
            root,
            &include_globs(self).unwrap_or_default(),
            &self.extensions.iter().map(ToString::to_string).collect::<Vec<_>>(),
            self.name_regex.as_deref().map(String::as_str),
            self.path_regex.as_deref().map(String::as_str),
        )
    }
    fn engine_options(&self, root: &std::path::Path) -> FileSystemQueryOptions {
        use octocode_contract_types::StructureSearchQueryFilesAccess;
        FileSystemQueryOptions {
            path: root.to_string_lossy().into_owned(),
            include_root: Some(!root.is_dir()),
            recursive: Some(true),
            max_depth: depth(self.max_depth),
            min_depth: depth(self.min_depth),
            ignore: octocode_engine::types::IgnorePolicy::new(
                self.include_ignored,
                self.include_hidden,
            ),
            names: include_globs(self),
            extensions: (!self.extensions.is_empty()).then(|| self.extensions.iter().map(ToString::to_string).collect()),
            regex: self.name_regex.as_ref().map(ToString::to_string),
            path_regex: self.path_regex.as_ref().map(ToString::to_string),
            entry_type: self.entry_type.map(entry_kind),
            empty: self.empty,
            modified_from: self.modified_at.as_ref().and_then(|range| range.from.as_ref()).and_then(|value| timestamp(value.as_str())),
            modified_to: self.modified_at.as_ref().and_then(|range| range.to.as_ref()).and_then(|value| timestamp(value.as_str())),
            accessed_from: self.accessed_at.as_ref().and_then(|range| range.from.as_ref()).and_then(|value| timestamp(value.as_str())),
            accessed_to: self.accessed_at.as_ref().and_then(|range| range.to.as_ref()).and_then(|value| timestamp(value.as_str())),
            size_min: self.bytes.as_ref().and_then(|range|range.min).and_then(|value| u64::try_from(value).ok()),
            size_max: self.bytes.as_ref().and_then(|range|range.max).and_then(|value| u64::try_from(value).ok()),
            permissions: permission_bits(self),
            executable: Some(self.access == Some(StructureSearchQueryFilesAccess::Executable)),
            readable: Some(self.access == Some(StructureSearchQueryFilesAccess::Readable)),
            writable: Some(self.access == Some(StructureSearchQueryFilesAccess::Writable)),
            exclude: non_empty(&self.exclude),
            ..Default::default()
        }
    }
    fn test_code(&self) -> Option<octocode_contract_types::TestCode> {
        self.test_code
    }
    fn broadening(&self) -> Self {
        self.clone()
    }
    fn depth_limit(&self) -> Option<usize> {
        self.max_depth.map(|depth| octocode_engine::num::saturating_usize(depth.get()))
    }
    /// A file root lists itself.
    fn check_root(
        &self,
        _root: &std::path::Path,
        _paths: &octocode_runtime_base::policy::path::PathPolicy,
    ) -> Result<(), ToolError> {
        Ok(())
    }
});

pub(super) fn is_traversal(sort: &StructureSearchSort) -> bool {
    matches!(sort, StructureSearchSort::AscOnly(_))
}
/// The key a ranked listing sorts by: the contract's `sort.by` values but
/// `traversal`, whichever form of the sort names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SortKey {
    ModifiedAt,
    Name,
    Path,
    Bytes,
    TotalLines,
}
pub(super) fn sort_key(sort: &StructureSearchSort) -> Option<SortKey> {
    use octocode_contract_types::{
        StructureSearchBy as Measure, StructureSearchSortAscendingBy as Named,
    };
    match sort {
        StructureSearchSort::Ascending(named) => Some(match named.by {
            Named::Name => SortKey::Name,
            Named::Path => SortKey::Path,
        }),
        StructureSearchSort::Descending(measure) => Some(match measure.by {
            Measure::ModifiedAt => SortKey::ModifiedAt,
            Measure::Bytes => SortKey::Bytes,
            Measure::TotalLines => SortKey::TotalLines,
        }),
        StructureSearchSort::AscOnly(_) => None,
    }
}
/// The order the sort holds: the caller's, else the one the contract gives
/// its key (names ascend, measures descend); walk order only ascends.
pub(super) fn sort_order(sort: &StructureSearchSort) -> octocode_contract_types::SortOrder {
    match sort {
        StructureSearchSort::Ascending(named) => named.order,
        StructureSearchSort::Descending(measure) => measure.order,
        StructureSearchSort::AscOnly(_) => octocode_contract_types::SortOrder::Asc,
    }
}
fn timestamp(value: &str) -> Option<std::time::SystemTime> {
    let (seconds, nanos) = octocode_runtime_base::civil_date::parse_rfc3339(value)?;
    let seconds = if seconds >= 0 {
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(seconds.unsigned_abs()))
    } else {
        std::time::UNIX_EPOCH.checked_sub(std::time::Duration::from_secs(seconds.unsigned_abs()))
    }?;
    seconds.checked_add(std::time::Duration::from_nanos(u64::from(nanos)))
}
