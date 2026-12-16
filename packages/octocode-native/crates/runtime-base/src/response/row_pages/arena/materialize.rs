use super::super::{drop_empty_declared_siblings, note_materialized};
use super::{Fragment, FragmentArena, FragmentKind, RowSplit};
use serde_json::{Value, json};

impl FragmentArena {
    /// Build one planned fragment from a copy of its data: a saved plan
    /// cuts any page again.
    pub(in crate::response::row_pages) fn materialize(&self, fragment: &Fragment) -> Value {
        note_materialized();
        let later = self.later_pointers(&fragment.kind);
        let mut value = self.build(&fragment.kind);
        super::super::put_walks(&mut value, &fragment.walks);
        // Pruned once the fragment is whole: a list the skeleton emptied
        // may be the slot a joined split fills.
        for (pointer, source) in later {
            drop_empty_declared_siblings(
                &mut value,
                source,
                pointer,
                self.collection_routes,
                &|member| self.page_context.requires(member),
            );
        }
        value
    }

    /// The paged pointers of `fragment`'s later slices (a chunk past its
    /// split's first item).
    fn later_pointers(&self, fragment: &FragmentKind) -> Vec<(&str, &Value)> {
        match fragment {
            FragmentKind::Whole(_) | FragmentKind::Text { .. } => Vec::new(),
            FragmentKind::Records { split, start, .. } => (*start > 0)
                .then(|| {
                    (
                        self.records[*split].pointer.as_str(),
                        &self.records[*split].contexts[0].value,
                    )
                })
                .into_iter()
                .collect(),
            FragmentKind::Chunk { split, start, .. } => (*start > 0)
                .then(|| {
                    (
                        self.splits[*split].pointer.as_str(),
                        &self.splits[*split].contexts[0].value,
                    )
                })
                .into_iter()
                .collect(),
            FragmentKind::Joined { inner, .. } | FragmentKind::Continues { inner, .. } => {
                self.later_pointers(inner)
            }
        }
    }

    /// Whether `fragment` builds a value whose array at `pointer` holds
    /// items: a split's item starts on the fragment that holds it there,
    /// not on one that shows only the empty slot (the context it sits in,
    /// planned on a part of its own before it).
    pub(in crate::response::row_pages) fn holds_items(
        &self,
        fragment: &FragmentKind,
        pointer: &str,
    ) -> bool {
        self.build(fragment)
            .pointer(pointer)
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    }

    fn build(&self, fragment: &FragmentKind) -> Value {
        match fragment {
            FragmentKind::Whole(index) => self.wholes[*index].clone(),
            FragmentKind::Records { split, start, end } => {
                let split = &self.records[*split];
                let mut row = split.contexts[usize::from(*start > 0)].value.clone();
                if let Some(slot) = row.pointer_mut(&split.pointer) {
                    *slot = Value::Object(split.records[*start..*end].iter().cloned().collect());
                }
                row
            }
            FragmentKind::Chunk { split, start, end } => {
                let row_split = &self.splits[*split];
                let items = row_split.items[*start..*end].to_vec();
                let mut value = row_split.contexts[usize::from(*start > 0)].value.clone();
                if let Some(slot) = value.pointer_mut(&row_split.pointer) {
                    *slot = Value::Array(items);
                }
                value
            }
            FragmentKind::Joined {
                inner,
                split,
                before,
                after,
            } => {
                let mut value = self.build(inner);
                let RowSplit { pointer, items, .. } = &self.splits[*split];
                if let Some(Value::Array(slot)) = value.pointer_mut(pointer) {
                    let middle = std::mem::take(slot);
                    *slot = items[before.clone()]
                        .iter()
                        .cloned()
                        .chain(middle)
                        .chain(items[after.clone()].iter().cloned())
                        .collect();
                } else {
                    // Planning joins only onto a fragment that holds the array
                    // (`holds_array`); a missing slot would drop these items.
                    debug_assert!(false, "joined items have no array at {pointer}");
                }
                value
            }
            FragmentKind::Continues {
                inner,
                array,
                index,
            } => {
                let mut value = self.build(inner);
                // One marker per fragment: nested levels compose into it
                // when planned (`mark_continuations`).
                value["rowPart"]["continues"] = json!({"array": array, "index": index});
                value
            }
            FragmentKind::Text {
                split,
                string,
                range,
                shown,
            } => self.build_text(*split, *string, range, shown.as_ref()),
        }
    }
}
