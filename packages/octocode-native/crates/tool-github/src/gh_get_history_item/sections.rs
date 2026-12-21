//! The sections one history-item read returns.
use super::{GhGetHistoryItemQuery, ItemOperation, gh_get_history_item_query};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Section {
    Body,
    Files,
    Hunks,
    Patches,
    Comments,
    ReviewComments,
    Reviews,
    Commits,
    CommitFiles,
    Stats,
}
impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Body => "body",
            Self::Files => "files",
            Self::Hunks => "hunks",
            Self::Patches => "patches",
            Self::Comments => "comments",
            Self::ReviewComments => "reviewComments",
            Self::Reviews => "reviews",
            Self::Commits => "commits",
            Self::CommitFiles => "commitFiles",
            Self::Stats => "stats",
        }
    }
}
impl std::fmt::Display for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}
use serde_json::Value;

/// The sections one read returns. Without explicit sections, a text search
/// reads issue comments or patches and a file filter reads the inventory.
/// Continuations use the published order ([`Sections::wire`]).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Sections(u16);

impl Sections {
    /// Every section, in the published order.
    const ORDER: [Section; 10] = [
        Section::Body,
        Section::Files,
        Section::Hunks,
        Section::Patches,
        Section::Comments,
        Section::ReviewComments,
        Section::Reviews,
        Section::Commits,
        Section::CommitFiles,
        Section::Stats,
    ];

    fn bit(section: Section) -> u16 {
        let index = Self::ORDER
            .iter()
            .position(|known| *known == section)
            .unwrap_or_default();
        1 << index
    }
    /// The sections named.
    pub(crate) fn of(sections: impl IntoIterator<Item = Section>) -> Self {
        sections.into_iter().fold(Self::default(), Self::with)
    }
    /// The sections `query` reads. A `matchString` beside no list (no
    /// section, or `stats` alone) reads the list it searches.
    pub(super) fn resolve(query: &GhGetHistoryItemQuery) -> Self {
        let names = gh_get_history_item_query::section_names(query);
        let named = Self::of(
            Self::ORDER
                .into_iter()
                .filter(|s| names.iter().any(|name| name == s.name())),
        );
        if named.is_empty() && gh_get_history_item_query::review_path(query).is_some() {
            let inline = named.with(Section::ReviewComments);
            return if !gh_get_history_item_query::has_file_filter(query) {
                inline
            } else if gh_get_history_item_query::match_strings(query).is_some() {
                inline.with(Section::Patches)
            } else {
                inline.with(Section::Files)
            };
        }
        if named.is_summary() && gh_get_history_item_query::match_strings(query).is_some() {
            named.with(
                if gh_get_history_item_query::operation(query) == ItemOperation::Issue {
                    Section::Comments
                } else {
                    Section::Patches
                },
            )
        } else if named.is_empty() && gh_get_history_item_query::has_file_filter(query) {
            Self::of([Section::Files])
        } else {
            named
        }
    }
    pub(crate) fn has(self, section: Section) -> bool {
        self.0 & Self::bit(section) != 0
    }
    pub(crate) fn with(self, section: Section) -> Self {
        Self(self.0 | Self::bit(section))
    }
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }
    /// The read names no list section: the item's summary row, with the
    /// facts of `stats` (a pull request's added counts and bot stats)
    /// beside it when named.
    pub(crate) fn is_summary(self) -> bool {
        self.0 & !Self::bit(Section::Stats) == 0
    }
    /// The read lists changed files: as an inventory, with each file's hunk
    /// headers, or with patches.
    pub(crate) fn lists_files(self) -> bool {
        self.has(Section::Files) || self.has(Section::Hunks) || self.has(Section::Patches)
    }
    /// The read lists commits (with or without each commit's paths).
    pub(crate) fn lists_commits(self) -> bool {
        self.has(Section::Commits) || self.has(Section::CommitFiles)
    }
    /// The published `sections` value, in published order; `None` when
    /// empty (the summary read).
    pub(crate) fn wire(self) -> Option<Value> {
        let names = Self::ORDER
            .into_iter()
            .filter(|section| self.has(*section))
            .map(|section| Value::from(section.to_string()))
            .collect::<Vec<_>>();
        (!names.is_empty()).then_some(Value::Array(names))
    }
    /// Set these sections on a working continuation query (or clear them
    /// for the summary read).
    pub(crate) fn set_on(self, query: &mut Value) {
        if let Some(fields) = query.as_object_mut() {
            match self.wire() {
                Some(sections) => fields.insert("sections".into(), sections),
                None => fields.remove("sections"),
            };
        }
        drop_idle_file_filters(query);
    }
}

/// The file filters (`include`, `pathRegex`, `fileStatus`) narrow changed
/// files: a continuation whose named sections hold none (comments,
/// reviews, a commit list) drops them, as the contract rejects them there,
/// except a comparison's path filters, which also scope its commits.
/// Similarly, a reviewPath only stays on an inline review continuation.
pub(crate) fn drop_idle_file_filters(query: &mut Value) {
    let Some(fields) = query.as_object_mut() else {
        return;
    };
    let sections = fields.get("sections").and_then(Value::as_array);
    let names = |wanted: &[&str]| {
        sections.is_some_and(|sections| {
            sections
                .iter()
                .any(|section| section.as_str().is_some_and(|name| wanted.contains(&name)))
        })
    };
    let lists_files = sections.is_none() || names(&["files", "hunks", "patches", "commitFiles"]);
    let lists_inline = sections.is_none() || names(&["reviewComments"]);
    let scopes_commits =
        fields.get("operation").and_then(Value::as_str) == Some("compare") && names(&["commits"]);
    if !lists_inline {
        fields.remove("reviewPath");
    }
    if lists_files {
        return;
    }
    fields.remove("fileStatus");
    if !scopes_commits {
        fields.remove("include");
        fields.remove("pathRegex");
    }
}
