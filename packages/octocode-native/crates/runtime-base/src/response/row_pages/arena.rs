use super::evidence::{Catalog, DependencyError, DependencySet};
use super::{
    Open, Slicer, TrailingSplit, collection_pointer, continues_chars, empty_declared_siblings,
    enclosing_element, lean_declared_skeleton, lean_later_context, put_walks, restore_declared,
    take_enclosing_walks, trailing_siblings_split,
};
use octocode_io::cancellation::Cancellation;
use serde_json::Value;
use std::ops::Range;

mod materialize;
mod records;
mod source_catalog;
mod text;
mod window;
pub(super) use text::text_marker_chars;
pub(super) use window::Window;

pub(super) struct Fragment {
    pub(super) kind: FragmentKind,
    pub(super) evidence: Evidence,
    /// The walks (`next`) of elements this fragment's split runs through,
    /// at their pointers in the fragment's value: an enclosing element
    /// repeats on every part of the split, and its walk rides the last one
    /// ([`take_enclosing_walks`]).
    pub(super) walks: Vec<(String, Value)>,
}

/// A lazy fragment shape. Source descriptors belong to the complete fragment,
/// so recursive shapes never copy or attach a catalog of their own.
pub(super) enum FragmentKind {
    Whole(usize),
    Records {
        split: usize,
        start: usize,
        end: usize,
    },
    Chunk {
        split: usize,
        start: usize,
        end: usize,
    },
    Joined {
        inner: Box<Self>,
        split: usize,
        before: Range<usize>,
        after: Range<usize>,
    },
    Continues {
        inner: Box<Self>,
        array: String,
        index: usize,
    },
    /// A window of string `string` of text split `split`; `shown` is the
    /// pointer, in the joined row's indexes, a later part continues.
    Text {
        split: usize,
        string: usize,
        range: Range<usize>,
        shown: Option<String>,
    },
}

#[derive(Clone)]
pub(super) struct Selection {
    catalog: usize,
    dependencies: DependencySet,
}
pub(super) type Evidence = Option<Selection>;
pub(super) type Planned = (Fragment, usize);

/// Whether `row` is a page a reader cut in bytes (`data.pagination.unit`
/// `bytes`): a window of a long line, which a reader sizes from the row's
/// share of the response window (`docs/TOOL_DATA_CONTRACT.md`, Paging). It
/// already fits that share, so the response pager serves it whole: cut
/// again, one long line would take a call per sliver.
fn is_byte_window(row: &Value) -> bool {
    row.pointer("/data/pagination/unit")
        .is_some_and(|unit| unit == "bytes")
}

impl FragmentKind {
    /// The continuation marker this fragment carries, if any.
    fn marker_mut(&mut self) -> Option<(&mut String, &mut usize)> {
        match self {
            Self::Continues { array, index, .. } => Some((array, index)),
            Self::Joined { inner, .. } => inner.marker_mut(),
            Self::Whole(_) | Self::Records { .. } | Self::Chunk { .. } | Self::Text { .. } => None,
        }
    }

    /// Whether this fragment is the first part of a row cut inside its
    /// strings: it shows the row with the windowed strings emptied or begun.
    pub(super) fn opens_text(&self) -> bool {
        match self {
            Self::Text { shown, .. } => shown.is_none(),
            Self::Joined { inner, .. } | Self::Continues { inner, .. } => inner.opens_text(),
            Self::Whole(_) | Self::Records { .. } | Self::Chunk { .. } => false,
        }
    }

    /// The `rowPart.text` pointer this fragment shows, if any.
    fn shown_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Text { shown, .. } => shown.as_mut(),
            Self::Joined { inner, .. } | Self::Continues { inner, .. } => inner.shown_mut(),
            Self::Whole(_) | Self::Records { .. } | Self::Chunk { .. } => None,
        }
    }
}

/// `pointer` planned in a copy holding element `index` of `array` alone (at
/// index 0), in the joined row's indexes.
fn rebase(pointer: &str, array: &str, index: usize) -> Option<String> {
    pointer
        .strip_prefix(array)
        .and_then(|rest| rest.strip_prefix("/0"))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .map(|rest| format!("{array}/{index}{rest}"))
}

/// Mark fragment `at`, a later part that starts inside element `index` of
/// `array`, as continuing that element, unless it already names a continued
/// element of its own.
pub(super) fn mark_continued_element(array: &str, index: usize, at: usize, out: &mut [Planned]) {
    let (fragment, size) = &mut out[at];
    if fragment.kind.marker_mut().is_some() {
        return;
    }
    let inner = std::mem::replace(&mut fragment.kind, FragmentKind::Whole(0));
    fragment.kind = FragmentKind::Continues {
        inner: Box::new(inner),
        array: array.to_owned(),
        index,
    };
    *size += continues_chars(array, index);
}

pub(super) struct Skeleton {
    pub(super) value: Value,
    pub(super) chars: usize,
    pub(super) evidence: Evidence,
}

pub(super) struct RowSplit {
    pub(super) contexts: [Skeleton; 2],
    pub(super) pointer: String,
    pub(super) items: Vec<Value>,
    pub(super) evidence: Vec<Evidence>,
}

pub(super) struct RecordSplit {
    pub(super) contexts: [Skeleton; 2],
    pointer: String,
    records: Vec<(String, Value)>,
}

pub(super) struct FragmentArena {
    pub(super) wholes: Vec<Value>,
    pub(super) records: Vec<RecordSplit>,
    /// The tool's declared collections: the only arrays a row splits on.
    pub(super) collection_routes: &'static crate::contracts::output_fields::CollectionRoutes,
    pub(super) splits: Vec<RowSplit>,
    pub(super) page_context: &'static crate::contracts::output_fields::PageContextFields,
    pub(super) catalogs: Vec<Catalog>,
    /// Rows split inside their strings ([`text`]).
    pub(super) texts: Vec<text::TextSplit>,
    /// The tool whose output schema decides which strings are free text.
    pub(super) tool: crate::id::ToolId,
}

impl FragmentArena {
    /// An empty arena that splits rows on `tool`'s declared collections.
    pub(super) fn new(tool: crate::id::ToolId) -> Self {
        let page_context = crate::contracts::output_fields::page_context_fields(tool);
        Self {
            wholes: Vec::new(),
            records: Vec::new(),
            collection_routes: &page_context.collection_routes,
            splits: Vec::new(),
            page_context,
            catalogs: Vec::new(),
            texts: Vec::new(),
            tool,
        }
    }

    #[cfg(test)]
    pub(super) fn plan(
        &mut self,
        mut row: Value,
        head: usize,
        budget: usize,
        out: &mut Vec<Planned>,
    ) -> Result<(), DependencyError> {
        let cancelled = Cancellation::new();
        let catalog = self.take_catalog(&mut row, &cancelled)?;
        self.plan_in(
            row,
            catalog,
            Window {
                head,
                budget,
                terminal_budget: None,
                cancelled: &cancelled,
                continuation_chars: 0,
                tail: 0,
                envelope: 0,
            },
            out,
        )
    }

    pub(super) fn plan_in(
        &mut self,
        mut row: Value,
        catalog: Option<usize>,
        window: Window<'_>,
        out: &mut Vec<Planned>,
    ) -> Result<(), DependencyError> {
        window.check()?;
        let Window {
            head, cancelled, ..
        } = window;
        let evidence = self.dependencies(catalog, &row, cancelled)?;
        let row_chars = size(&row)? + self.evidence_chars(&evidence)?;
        // A row left whole is also its last part: it keeps the tail room. A
        // reader's byte window ([`is_byte_window`]) is served whole.
        let outgrows = row_chars + window.tail > head && !is_byte_window(&row);
        let declared = outgrows
            .then(|| collection_pointer(&row, self.collection_routes))
            .flatten();
        if let Some(pointer) = &declared
            && let Some(TrailingSplit {
                head: head_row,
                tail: mut tail_row,
                continues,
            }) = self.trailing_split(&row, window, pointer, catalog)?
        {
            self.plan_in(
                head_row,
                catalog,
                Window {
                    terminal_budget: None,
                    tail: 0,
                    ..window
                },
                out,
            )?;
            let later = collection_pointer(&tail_row, self.collection_routes)
                .unwrap_or_else(|| pointer.clone());
            let source = tail_row.clone();
            lean_later_context(
                &mut tail_row,
                &later,
                self.page_context,
                self.collection_routes,
            );
            restore_declared(&mut tail_row, &source, self.collection_routes);
            // The head delivered the element the large siblings lie in: each
            // part of the tail continues it.
            let marker = continues
                .as_ref()
                .map_or(0, |(array, index)| continues_chars(array, *index));
            let tail_start = out.len();
            self.plan_in(
                tail_row,
                catalog,
                window.with_head(window.later_limit(marker)),
                out,
            )?;
            if let Some((array, index)) = &continues {
                for at in tail_start..out.len() {
                    mark_continued_element(array, *index, at, out);
                }
            }
            return Ok(());
        }
        // The walks of the elements the split runs through ride its last part.
        let walks = declared
            .as_deref()
            .map(|pointer| take_enclosing_walks(&mut row, pointer))
            .unwrap_or_default();
        if let Some(pointer) = &declared
            && let Some(records) = row.pointer_mut(pointer).and_then(Value::as_object_mut)
        {
            let records = std::mem::take(records);
            self.plan_records(row, pointer.clone(), records, catalog, window, out)?;
            attach_walks(out, walks);
            return Ok(());
        }
        let taken = declared.and_then(|pointer| {
            row.pointer_mut(&pointer)
                .and_then(Value::as_array_mut)
                .map(std::mem::take)
                .map(|items| (pointer, items))
        });
        let Some((pointer, items)) = taken else {
            put_walks(&mut row, &walks);
            // No collection left to split: a row still larger than its
            // window is cut inside its strings.
            let row = if outgrows {
                match self.plan_text(row, catalog, window, row_chars, out)? {
                    Some(row) => row,
                    None => return Ok(()),
                }
            } else {
                row
            };
            out.push((
                Fragment {
                    kind: FragmentKind::Whole(self.wholes.len()),
                    evidence,
                    walks: Vec::new(),
                },
                row_chars,
            ));
            self.wholes.push(row);
            return Ok(());
        };
        let first = out.len();
        if let Some(rest) = self.lean_skeleton(&mut row, window, &pointer, catalog)? {
            self.plan_in(
                rest,
                catalog,
                Window {
                    terminal_budget: None,
                    ..window
                },
                out,
            )?;
            // The rest went first, so even this split's head is a later part.
            lean_later_context(
                &mut row,
                &pointer,
                self.page_context,
                self.collection_routes,
            );
        }
        let contexts = self.contexts(row, &pointer, catalog, cancelled)?;
        let enclosing = enclosing_element(&contexts[0].value, &pointer);
        let marker = enclosing
            .as_ref()
            .map_or(0, |(array, index)| continues_chars(array, *index));
        let window = window.with_context(contexts[0].chars, contexts[1].chars, marker);
        let item_chars = items.iter().map(size).collect::<Result<Vec<_>, _>>()?;
        let item_evidence = items
            .iter()
            .map(|item| self.dependencies(catalog, item, cancelled))
            .collect::<Result<Vec<_>, _>>()?;
        // The rest's last fragment takes the first items only when it holds
        // their slot: a string window narrowed to its string has none.
        let (open, open_evidence) = if out.len() > first
            && out
                .last()
                .is_some_and(|(fragment, _)| self.holds_array(&fragment.kind, &pointer))
        {
            (
                Open::Tail {
                    at: out.len() - 1,
                    start: 0,
                    chars: out.last().map_or(0, |p| p.1),
                },
                out.last().and_then(|p| p.0.evidence.clone()),
            )
        } else {
            (
                Open::Chunk {
                    start: 0,
                    chars: contexts[0].chars,
                },
                contexts[0].evidence.clone(),
            )
        };
        let mut slicer = Slicer {
            split: self.splits.len(),
            enclosing,
            pointer: pointer.clone(),
            first,
            window,
            catalog,
            open,
            open_evidence,
            remaining_chars: item_chars.iter().sum::<usize>() + items.len(),
            terminal_limit: None,
            terminal_checked: false,
        };
        self.splits.push(RowSplit {
            contexts,
            pointer,
            items,
            evidence: item_evidence,
        });
        for (index, chars) in item_chars.iter().enumerate() {
            slicer.push(self, index, chars + 1, out)?;
        }
        slicer.close(self, item_chars.len(), out);
        attach_walks(out, walks);
        Ok(())
    }

    fn contexts(
        &self,
        row: Value,
        pointer: &str,
        catalog: Option<usize>,
        cancelled: &Cancellation,
    ) -> Result<[Skeleton; 2], DependencyError> {
        let mut later = row.clone();
        self.empty_secondary_lists(&mut later, pointer);
        lean_later_context(
            &mut later,
            pointer,
            self.page_context,
            self.collection_routes,
        );
        let make = |value: Value| -> Result<Skeleton, DependencyError> {
            let evidence = self.dependencies(catalog, &value, cancelled)?;
            Ok(Skeleton {
                chars: size(&value)? + self.evidence_chars(&evidence)?,
                value,
                evidence,
            })
        };
        Ok([make(row)?, make(later)?])
    }

    /// Whether `kind` builds a value with an array at `pointer`: the slot a
    /// [`FragmentKind::Joined`] fills with a split's items. A slot inside a
    /// list the fragment fills itself is not checked and counts as absent,
    /// so a doubtful join starts a new part instead of losing items. A later
    /// string window keeps, of each array on its way, only the element on
    /// the way at index 0; a split's pointer passes only single-element
    /// arrays ([`collection_pointer`]), so its indexes agree there.
    pub(super) fn holds_array(&self, kind: &FragmentKind, pointer: &str) -> bool {
        let context = match kind {
            FragmentKind::Whole(index) => &self.wholes[*index],
            FragmentKind::Records { split, start, .. } => {
                &self.records[*split].contexts[usize::from(*start > 0)].value
            }
            FragmentKind::Chunk { split, start, .. } => {
                &self.splits[*split].contexts[usize::from(*start > 0)].value
            }
            FragmentKind::Text {
                split,
                string,
                shown,
                ..
            } => self.texts[*split].context(*string, shown.is_some()),
            FragmentKind::Joined { inner, .. } | FragmentKind::Continues { inner, .. } => {
                return self.holds_array(inner, pointer);
            }
        };
        context.pointer(pointer).is_some_and(Value::is_array)
    }

    pub(super) fn empty_secondary_lists(&self, row: &mut Value, pointer: &str) {
        empty_declared_siblings(row, pointer, self.collection_routes);
    }

    /// Mark the fragments after `at` whose array at `array` holds items as
    /// continuing element `index` of `array`. A fragment whose slot at `array`
    /// is empty split a sibling outside `array`, so it does not continue
    /// `array[index]` and keeps its own marker (if any) for an enclosing
    /// element. A fragment that already continues an element inside
    /// `array[index]` (planned in a copy holding the element alone, at index 0)
    /// keeps its innermost marker, moved into the joined row's coordinates.
    pub(super) fn mark_continuations(
        &self,
        array: &str,
        at: usize,
        index: usize,
        out: &mut [Planned],
    ) {
        for (fragment, size) in out.iter_mut().skip(at + 1) {
            if !self.holds_items(&fragment.kind, array) {
                continue;
            }
            if let Some(shown) = fragment.kind.shown_mut()
                && let Some(rebased) = rebase(shown, array, index)
            {
                *size = *size - text_marker_chars(shown) + text_marker_chars(&rebased);
                *shown = rebased;
            }
            if let Some((nested, nested_index)) = fragment.kind.marker_mut() {
                let before = continues_chars(nested, *nested_index);
                let inside = nested
                    .strip_prefix(array)
                    .and_then(|rest| rest.strip_prefix("/0"))
                    .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                    .map(str::to_owned);
                match inside {
                    Some(rest) => *nested = format!("{array}/{index}{rest}"),
                    None => {
                        array.clone_into(nested);
                        *nested_index = index;
                    }
                }
                *size = *size - before + continues_chars(nested, *nested_index);
                continue;
            }
            let inner = std::mem::replace(&mut fragment.kind, FragmentKind::Whole(0));
            fragment.kind = FragmentKind::Continues {
                inner: Box::new(inner),
                array: array.to_owned(),
                index,
            };
            *size += continues_chars(array, index);
        }
    }

    fn trailing_split(
        &self,
        row: &Value,
        window: Window<'_>,
        pointer: &str,
        catalog: Option<usize>,
    ) -> Result<Option<TrailingSplit>, DependencyError> {
        let price = |value: &Value| {
            Ok(size(value)?
                + self.evidence_chars(&self.dependencies(catalog, value, window.cancelled)?)?)
        };
        trailing_siblings_split(row, window.budget, pointer, self.collection_routes, &price)
    }

    fn lean_skeleton(
        &self,
        row: &mut Value,
        window: Window<'_>,
        pointer: &str,
        catalog: Option<usize>,
    ) -> Result<Option<Value>, DependencyError> {
        let price = |value: &Value| {
            Ok(size(value)?
                + self.evidence_chars(&self.dependencies(catalog, value, window.cancelled)?)?)
        };
        if let Some(rest) =
            lean_declared_skeleton(row, window.budget, pointer, self.collection_routes, &price)?
        {
            return Ok(Some(rest));
        }
        // First-only members (free text, descriptions) that outgrow the head
        // go first in their own windowed parts, when the context a later part
        // keeps fits without them: otherwise they would enlarge the part that
        // starts the collection. Identity a later part repeats stays put.
        if price(row)? > window.head {
            let mut later = row.clone();
            lean_later_context(
                &mut later,
                pointer,
                self.page_context,
                self.collection_routes,
            );
            if price(&later)? <= window.head {
                let rest = row.clone();
                empty_declared_siblings(row, pointer, self.collection_routes);
                return Ok(Some(rest));
            }
        }
        Ok(None)
    }
}

/// Give `walks` to the last fragment planned: the split's last part.
fn attach_walks(out: &mut [Planned], walks: Vec<(String, Value)>) {
    if let Some((fragment, _)) = out.last_mut() {
        fragment.walks.extend(walks);
    }
}

fn size(value: &Value) -> Result<usize, DependencyError> {
    octocode_engine::json_size::utf16_units(value).ok_or(DependencyError::Serialization)
}
