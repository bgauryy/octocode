//! What a page cut charges: file entries, complete rows and enclosing names.
use crate::local_search::local_search_query;

use super::super::enclosing::{
    DECLARATION_FIELD_CHARS, DECLARATIONS_FIELD_CHARS, ENCLOSING_FIELD_CHARS,
    ENCLOSING_RESERVE_CHARS, Outline, TAG_GROUP_CHARS, listed_chars, outlined_language,
};
use super::super::local_search_query::shows_span_columns;
use super::entries::{FILE_ENTRY_CHARS, row_chars};
use super::list_view;
use octocode_contract_types::LocalSearchQuery;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::result::ToolError;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Serialized sizes a page is cut by. File entries include the workspace-relative prefix.
pub(super) struct PageCosts {
    pub(super) prefix_chars: usize,
    /// The root as a shown path names it from the workspace (empty for the
    /// workspace itself), absolute outside it.
    prefix: String,
    /// A file entry's time under a time order (`,"modifiedAt":"…Z"`,
    /// [`local_search_query::sort_time_key`]); 0 under any other.
    sorted_at_chars: usize,
    /// The root a shown file's path is named from: a scanned file's path
    /// still spells it until the page names the file from it.
    root: std::path::PathBuf,
    /// Span rows carry `column` in the response (see [`shows_span_columns`]).
    pub(super) span_columns: bool,
    /// Rows are shown, so each hit row of an outlined language carries its
    /// `enclosing` name: the cut charges it (see [`PageCosts::name`]).
    pub(super) shows_names: bool,
    /// The names of each file the cut priced, by file index.
    pub(super) owners: HashMap<usize, FilePrice>,
    /// The term a span equal to it leaves out of its row
    /// ([`local_search_query::derived_value`]): such a row costs no `value`.
    derived: Option<String>,
}

/// The enclosing names one file's hit rows carry, as a page cut prices
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FilePrice {
    /// What each hit names, by line and byte: the declarations it lists in
    /// its file entry's `declarations` and which of them it names (a line
    /// outside every declaration that declares none names nothing, as does
    /// every line of a file without an outline).
    Owners(Arc<HashMap<(u32, u32), Owner>>),
    /// The file could not be read for its outline: its rows reserve
    /// [`ENCLOSING_RESERVE_CHARS`] each.
    Unread,
}

impl FilePrice {
    /// The names of `file`'s hit rows by its `outline` (`None`: it has
    /// none), as [`annotate_enclosing`](crate::local_search::enclosing::annotate_enclosing)
    /// lists them: a row names its owner, after the declarations holding it
    /// (outermost first), then the declaration its hit declares. A
    /// declaration search (`declaring`) names the owners of its declaring
    /// rows only. A merged context block lists each owner once, with one
    /// index per hit: charging each of its hits as a row of its own bounds
    /// those pages from above.
    pub(crate) fn of(
        file: &octocode_engine::types::TextSearchFile,
        outline: Option<&Outline>,
        declaring: Option<&str>,
    ) -> Self {
        Self::Owners(Arc::new(
            outline
                .map(|outline| {
                    let mut labels = HashMap::<usize, u32>::new();
                    let mut listed_at = |index: usize| {
                        let chars = *labels.entry(index).or_insert_with(|| {
                            outline
                                .label(index)
                                .map_or(0, |declaration| saturating_u32(listed_chars(&declaration)))
                        });
                        (saturating_u32(index), chars)
                    };
                    file.matches
                        .iter()
                        .filter_map(|matched| {
                            let at = (matched.line, matched.byte_offset);
                            let named = declaring
                                .is_none_or(|symbol| outline.declares(symbol, matched.line));
                            let chain = outline
                                .owner(at.0, at.1)
                                .filter(|_| named)
                                .map(|owner| outline.chain_indexes(owner))
                                .unwrap_or_default();
                            let declared = outline
                                .declared(at.0, at.1, matched.match_len)
                                .filter(|index| outline.label(*index).is_some());
                            let mut listed = chain
                                .iter()
                                .map(|index| listed_at(*index))
                                .collect::<Vec<_>>();
                            let enclosing = listed.len().checked_sub(1);
                            // A hit on the line its declaration opens on
                            // lists it but names it by no index: the stage
                            // leaves its `declares` tag out.
                            let opens_here = declared
                                .and_then(|index| outline.label(index))
                                .is_some_and(|declaration| declaration.line == matched.line);
                            let declared = declared
                                .map(|index| {
                                    let key = saturating_u32(index);
                                    listed
                                        .iter()
                                        .position(|(known, _)| *known == key)
                                        .unwrap_or_else(|| {
                                            listed.push(listed_at(index));
                                            listed.len() - 1
                                        })
                                })
                                .filter(|_| !opens_here);
                            (!listed.is_empty()).then(|| {
                                (
                                    at,
                                    Owner {
                                        listed: listed.into_boxed_slice(),
                                        enclosing,
                                        declared,
                                    },
                                )
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ))
    }

    /// Bytes this price keeps, as a stored scan weighs it.
    pub(crate) fn weight(&self) -> usize {
        match self {
            Self::Owners(owners) => owners
                .values()
                .map(|owner| {
                    std::mem::size_of::<((u32, u32), Owner)>()
                        + owner.listed.len() * std::mem::size_of::<(u32, u32)>()
                })
                .sum(),
            Self::Unread => 0,
        }
    }
}

fn saturating_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Outlines `files` (by index) for a page cut and prices their rows'
/// names: one [`FilePrice`] per file.
pub(crate) type Outliner<'p> = dyn FnMut(
        &[(usize, &octocode_engine::types::TextSearchFile)],
    ) -> Result<Vec<(usize, FilePrice)>, ToolError>
    + 'p;

/// The enclosing names a page cut charges, priced on demand: a file is
/// outlined only once a cut must charge its rows exactly (see
/// [`Layout::cut`](super::Layout::cut)); every other file of an outlined language reserves.
pub(crate) struct NamePricing<'p> {
    /// The prices known so far, by file index: a stored scan's, then the
    /// ones this cut outlined.
    pub(crate) priced: HashMap<usize, FilePrice>,
    outline: &'p mut Outliner<'p>,
}

impl<'p> NamePricing<'p> {
    pub(crate) fn new(priced: HashMap<usize, FilePrice>, outline: &'p mut Outliner<'p>) -> Self {
        Self { priced, outline }
    }

    /// Price the files of `wanted` that hold rows in an outlined language
    /// and have no price yet.
    pub(super) fn price(
        &mut self,
        files: &[octocode_engine::types::TextSearchFile],
        wanted: Vec<usize>,
    ) -> Result<(), ToolError> {
        let mut seen = HashSet::new();
        let unpriced = wanted
            .into_iter()
            .filter(|index| seen.insert(*index) && !self.priced.contains_key(index))
            .filter(|index| {
                let file = &files[*index];
                !file.matches.is_empty() && outlined_language(std::path::Path::new(&file.path))
            })
            .map(|index| (index, &files[index]))
            .collect::<Vec<_>>();
        if !unpriced.is_empty() {
            let mut outlined = (self.outline)(&unpriced)?
                .into_iter()
                .collect::<HashMap<_, _>>();
            for (index, _) in unpriced {
                // A file the outliner left out was not read.
                let price = outlined.remove(&index).unwrap_or(FilePrice::Unread);
                self.priced.insert(index, price);
            }
        }
        Ok(())
    }
}

/// What one hit row names, as the page cut prices it: the declarations it
/// lists in its file entry's `declarations`, in the order it lists them,
/// and which of them its `enclosing` and `declaration` name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    /// Each declaration the row lists, by its index in the file's outline,
    /// with the chars it takes there ([`listed_chars`]): the owner's chain,
    /// outermost first, then the declaration the hit declares.
    pub(super) listed: Box<[(u32, u32)]>,
    /// Where in `listed` the row's owner sits, when it names one.
    pub(super) enclosing: Option<usize>,
    /// Where in `listed` the declaration its hit declares sits.
    pub(super) declared: Option<usize>,
}

/// What a hit row's enclosing name adds to a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowName<'a> {
    /// The row carries no name.
    None,
    /// A row of a file the cut has not outlined (or could not read):
    /// [`ENCLOSING_RESERVE_CHARS`].
    Reserved,
    /// The declarations the row names, as its file entry lists them, and
    /// whether the row's hit string states a tag of its own (so its names
    /// join a tag group it opens already).
    Owned(&'a Owner, bool),
}

/// The declarations one file entry of a page lists so far, in the order it
/// lists them (by outline index), as
/// [`annotate_enclosing`](crate::local_search::enclosing::annotate_enclosing)
/// lists them: a row names a declaration the entry lists already by its
/// index, and lists every other one after the entry's last. So a page is
/// charged each declaration once per file entry, and each row the index
/// that names it, as the page publishes them.
#[derive(Clone, Debug, Default)]
pub(super) struct Listed(Vec<u32>);

impl Listed {
    /// Chars `name` adds to the file entry that lists `self` so far.
    pub(super) fn chars(&self, name: RowName<'_>) -> usize {
        match name {
            RowName::None => 0,
            RowName::Reserved => *ENCLOSING_RESERVE_CHARS,
            RowName::Owned(owner, tagged) => self.priced(owner, tagged).0,
        }
    }

    /// [`Self::chars`], listing what `name` lists after the entry's last.
    pub(super) fn charge(&mut self, name: RowName<'_>) -> usize {
        match name {
            RowName::Owned(owner, tagged) => {
                let (chars, mut added) = self.priced(owner, tagged);
                self.0.append(&mut added);
                chars
            }
            name => self.chars(name),
        }
    }

    /// Chars `owner` adds to a row (`tagged`: one whose hit string has a
    /// tag group already), and the declarations it lists after the last.
    fn priced(&self, owner: &Owner, tagged: bool) -> (usize, Vec<u32>) {
        let mut added = Vec::new();
        let mut chars = 0usize;
        let mut positions = Vec::with_capacity(owner.listed.len());
        for (index, listed) in &owner.listed {
            let position = match self.0.iter().chain(&added).position(|known| known == index) {
                Some(position) => position,
                None => {
                    added.push(*index);
                    chars += *listed as usize;
                    self.0.len() + added.len() - 1
                }
            };
            positions.push(position);
        }
        if self.0.is_empty() && !added.is_empty() {
            chars += DECLARATIONS_FIELD_CHARS;
        }
        let index_chars = |at: Option<usize>, field: usize| {
            at.and_then(|at| positions.get(at)).map_or(0, |position| {
                field + super::entries::digits(*position as u64)
            })
        };
        let tags = index_chars(owner.enclosing, ENCLOSING_FIELD_CHARS)
            + index_chars(owner.declared, DECLARATION_FIELD_CHARS);
        let group = if tags > 0 && !tagged {
            TAG_GROUP_CHARS
        } else {
            0
        };
        chars += tags + group;
        (chars, added)
    }
}

impl PageCosts {
    pub(super) fn new(
        query: &LocalSearchQuery,
        paths: &PathPolicy,
        output_root: &std::path::Path,
    ) -> Self {
        let prefix = match paths.workspace_relative(output_root) {
            Some(relative) if relative == "." => String::new(),
            Some(relative) => relative,
            None => output_root.to_string_lossy().into_owned(),
        };
        let prefix_chars = if prefix.is_empty() {
            0
        } else {
            octocode_engine::json_size::string_body_units(&prefix) + 1
        };
        Self {
            prefix_chars,
            prefix,
            // `,"<key>":"<time>"`, the time to the second.
            sorted_at_chars: local_search_query::sort_time_key(query)
                .map_or(0, |key| format!(r#","{key}":"YYYY-MM-DDTHH:MM:SSZ""#).len()),
            root: output_root.to_path_buf(),
            span_columns: shows_span_columns(query),
            shows_names: {
                let view = local_search_query::view(query);
                !list_view(view) && view != local_search_query::View::MatchOnly
            },
            owners: HashMap::new(),
            derived: local_search_query::derived_value(query).map(str::to_owned),
        }
    }

    /// A file entry's chars, its path named from the root as the page shows
    /// it: a file as the scan found it (under the root) and as the page
    /// shows it (from the root) are priced alike, so the stream's test and
    /// the cut agree ([`super::page_fill`]).
    pub(super) fn file(&self, file: &octocode_engine::types::TextSearchFile) -> usize {
        self.path(file) + FILE_ENTRY_CHARS + self.sorted_at_chars
    }

    /// A file's path as the page shows it: from the workspace, whether the
    /// scan names the file under the root or from it.
    pub(super) fn shown_path(&self, file: &octocode_engine::types::TextSearchFile) -> String {
        let shown = std::path::Path::new(&file.path)
            .strip_prefix(&self.root)
            .map_or(std::borrow::Cow::Borrowed(file.path.as_str()), |relative| {
                relative.to_string_lossy()
            });
        if self.prefix.is_empty() {
            shown.into_owned()
        } else {
            format!("{}/{shown}", self.prefix)
        }
    }

    /// The chars of a file's path as the page shows it: from the workspace,
    /// whether the scan names the file under the root or from it.
    fn path(&self, file: &octocode_engine::types::TextSearchFile) -> usize {
        let shown = std::path::Path::new(&file.path)
            .strip_prefix(&self.root)
            .map_or(std::borrow::Cow::Borrowed(file.path.as_str()), |relative| {
                relative.to_string_lossy()
            });
        octocode_engine::json_size::string_body_units(&shown) + self.prefix_chars
    }

    /// One listed file (`files` and count views) with its separator, its
    /// path priced as the page shows it ([`Self::path`]): the traversal
    /// stream's test and the sorted cut fill their pages alike.
    pub(super) fn listed(
        &self,
        file: &octocode_engine::types::TextSearchFile,
        view: local_search_query::View,
    ) -> usize {
        super::entries::listed_file_chars(file, view)
            - octocode_engine::json_size::string_body_units(&file.path)
            + self.path(file)
            + 1
    }

    /// The enclosing name a hit row of file `index` carries (priced independently): its owner in a file the cut outlined, a reserve in
    /// another outlined-language file (unread, or not priced yet), else
    /// none.
    pub(super) fn name(
        &self,
        index: usize,
        file: &octocode_engine::types::TextSearchFile,
        matched: &octocode_engine::types::TextSearchMatch,
    ) -> RowName<'_> {
        if !self.shows_names {
            return RowName::None;
        }
        match self.owners.get(&index) {
            Some(FilePrice::Owners(owners)) => owners
                .get(&(matched.line, matched.byte_offset))
                .map_or(RowName::None, |owner| {
                    RowName::Owned(
                        owner,
                        super::entries::row_tagged(matched, self.span_columns),
                    )
                }),
            Some(FilePrice::Unread) => RowName::Reserved,
            None if outlined_language(std::path::Path::new(&file.path)) => RowName::Reserved,
            None => RowName::None,
        }
    }

    pub(super) fn row(&self, matched: &octocode_engine::types::TextSearchMatch) -> usize {
        #[cfg(test)]
        PRICED.with(|priced| priced.set(priced.get() + 1));
        let chars = row_chars(matched, self.span_columns);
        match self.derived.as_deref() {
            // The row as published: the value and the space before its tag
            // group left out.
            Some(term) if matched.deferred.is_none() && matched.value == term => chars
                .saturating_sub(
                    VALUE_FIELD_CHARS + octocode_engine::json_size::string_body_units(term),
                ),
            _ => chars,
        }
    }
}

/// Chars a hit string's value takes besides its text: the space before
/// its tag group (a span equal to the term states its tags right after the
/// gutter).
const VALUE_FIELD_CHARS: usize = " ".len();

#[cfg(test)]
thread_local! {
    /// Rows this thread's page cuts priced, for tests that pin how much of a
    /// scan a page prices.
    static PRICED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Rows priced by page cuts on this thread so far.
#[cfg(test)]
pub(crate) fn priced_on_this_thread() -> usize {
    PRICED.with(std::cell::Cell::get)
}
