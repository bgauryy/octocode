use super::arena::{Evidence, FragmentKind, Window, mark_continued_element};
use super::evidence::DependencyError;
use super::{Fragment, FragmentArena, Planned, continues_chars};
use serde_json::Value;
use std::ops::Range;

mod terminal;

#[derive(Clone, Copy)]
pub(super) enum Open {
    Chunk {
        start: usize,
        chars: usize,
    },
    Tail {
        at: usize,
        start: usize,
        chars: usize,
    },
}

pub(super) struct Slicer<'a> {
    pub(super) split: usize,
    pub(super) enclosing: Option<(String, usize)>,
    pub(super) pointer: String,
    pub(super) first: usize,
    pub(super) window: Window<'a>,
    pub(super) catalog: Option<usize>,
    pub(super) open: Open,
    pub(super) open_evidence: Evidence,
    pub(super) remaining_chars: usize,
    pub(super) terminal_limit: Option<usize>,
    pub(super) terminal_checked: bool,
}

impl Slicer<'_> {
    /// The room of fragment `at` when it holds item `index`, less the tail
    /// room when that item ends the split.
    fn limit(&self, arena: &FragmentArena, at: usize, index: usize) -> usize {
        if let Some(limit) = self.terminal_limit {
            return limit;
        }
        let room = if at == self.first {
            self.window.head
        } else {
            self.window.later_limit(
                self.enclosing
                    .as_ref()
                    .map_or(0, |(array, index)| continues_chars(array, *index)),
            )
        };
        let len = arena.splits[self.split].items.len();
        room.saturating_sub(self.window.tail_of(index, len)).max(1)
    }

    fn start_chunk(
        &mut self,
        arena: &FragmentArena,
        index: usize,
        item: usize,
        added: &Evidence,
    ) -> Result<(), DependencyError> {
        let context = &arena.splits[self.split].contexts[usize::from(index > 0)];
        self.open_evidence = context.evidence.clone();
        let chars = context.chars
            + item
            + arena.evidence_delta(&self.open_evidence, added, self.window.cancelled)?;
        arena.merge_evidence(&mut self.open_evidence, added, self.window.cancelled)?;
        self.open = Open::Chunk {
            start: index,
            chars,
        };
        Ok(())
    }

    pub(super) fn push(
        &mut self,
        arena: &mut FragmentArena,
        index: usize,
        item: usize,
        out: &mut Vec<Planned>,
    ) -> Result<(), DependencyError> {
        self.window.check()?;
        let remaining = self.remaining_chars;
        self.remaining_chars = self.remaining_chars.saturating_sub(item);
        self.prepare_terminal(arena, index, remaining, out)?;
        let added = arena.splits[self.split].evidence[index].clone();
        let base = &arena.splits[self.split].contexts[usize::from(index > 0)];
        if base.chars
            + item
            + arena.evidence_delta(&base.evidence, &added, self.window.cancelled)?
            > self.limit(arena, out.len(), index)
        {
            return self.oversized(arena, index, out);
        }
        let delta =
            item + arena.evidence_delta(&self.open_evidence, &added, self.window.cancelled)?;
        match self.open {
            Open::Chunk { start, chars }
                if index > start && chars + delta > self.limit(arena, out.len(), index) =>
            {
                self.flush(start, index, chars, out);
                self.start_chunk(arena, index, item, &added)?;
            }
            Open::Chunk { start, chars } => {
                arena.merge_evidence(&mut self.open_evidence, &added, self.window.cancelled)?;
                self.open = Open::Chunk {
                    start,
                    chars: chars + delta,
                };
            }
            Open::Tail { at, start, chars } if chars + delta > self.limit(arena, at, index) => {
                self.close_tail(at, start..index, chars, out);
                self.start_chunk(arena, index, item, &added)?;
            }
            Open::Tail { at, start, chars } => {
                arena.merge_evidence(&mut self.open_evidence, &added, self.window.cancelled)?;
                self.open = Open::Tail {
                    at,
                    start,
                    chars: chars + delta,
                };
            }
        }
        Ok(())
    }

    fn oversized(
        &mut self,
        arena: &mut FragmentArena,
        index: usize,
        out: &mut Vec<Planned>,
    ) -> Result<(), DependencyError> {
        if let Open::Chunk { start, chars } = self.open
            && index > start
        {
            let base = &arena.splits[self.split].contexts[usize::from(start > 0)];
            let pending = (chars - arena.evidence_chars(&self.open_evidence)?)
                - (base.chars - arena.evidence_chars(&base.evidence)?);
            let at = out.len();
            let limit = self.limit(arena, at, index);
            let mut trial = Vec::new();
            // Reserve only neighbouring JSON here. The trial may share all of
            // its descriptors; the exact union decides whether the join fits.
            let head = limit.saturating_sub(pending).max(1);
            arena.plan_in(
                self.single(arena, index, at),
                self.catalog,
                self.item_window(arena, index)
                    .with_head(head)
                    .with_continuation(continues_chars(&self.pointer, index)),
                &mut trial,
            )?;
            let extra = arena.evidence_delta(
                &trial[0].0.evidence,
                &self.open_evidence,
                self.window.cancelled,
            )?;
            // The join puts the pending items before the item in the trial's
            // first fragment: only one that starts the item takes them.
            if trial[0].1 + pending + extra <= limit
                && arena.holds_items(&trial[0].0.kind, &self.pointer)
            {
                out.extend(trial);
                arena.mark_continuations(&self.pointer, at, index, out);
                self.join_before(arena, at, start..index, pending + extra, out)?;
                self.mark_enclosing(at, out);
            } else {
                self.flush(start, index, chars, out);
                let at = out.len();
                arena.plan_in(
                    self.single(arena, index, at),
                    self.catalog,
                    self.item_window(arena, index)
                        .with_head(self.limit(arena, at, index))
                        .with_continuation(continues_chars(&self.pointer, index)),
                    out,
                )?;
                arena.mark_continuations(&self.pointer, at, index, out);
                self.mark_enclosing(at, out);
            }
        } else {
            self.close(arena, index, out);
            let at = out.len();
            let mut parts = self.plan_single(arena, index, at)?;
            // The item opens the row and does not fit a page of its own
            // beside the whole first context: the first context goes alone
            // and the item starts the next part, beside the leaner context a
            // later part repeats. So the fields a row states once are never
            // cut to make room for its first item. A part that only
            // outgrows its page is worth the extra part when both the
            // excess and what the item's first part sheds are more than the
            // fixed parts that part repeats (its context and envelope).
            // Beside the whole first context the item may not start on its
            // first part at all (the context's own sections split off
            // first): the context then goes alone too, and the item starts
            // the next part.
            let [first, later] = &arena.splits[self.split].contexts;
            let repeated = later.chars.saturating_add(self.window.envelope);
            let own_page = self
                .limit(arena, at, index)
                .max(self.limit(arena, at + 1, index));
            // A cut of the item's own strings opens beside the first
            // context; one that reaches the context's strings sends the
            // context alone.
            let cut_inside = parts[0].0.kind.opens_text()
                && arena.windows_outside(&parts[0].0.kind, &format!("{}/0", self.pointer));
            let elsewhere = !arena.holds_items(&parts[0].0.kind, &self.pointer);
            if at == self.first
                && (elsewhere
                    || ((cut_inside || parts[0].1 > own_page.saturating_add(repeated))
                        && first.chars < self.limit(arena, at, index)))
            {
                let later = self.plan_single(arena, index, at + 1)?;
                if elsewhere || cut_inside || later[0].1.saturating_add(repeated) < parts[0].1 {
                    let context = &arena.splits[self.split].contexts[0];
                    out.push((
                        Fragment {
                            kind: FragmentKind::Chunk {
                                split: self.split,
                                start: index,
                                end: index,
                            },
                            evidence: context.evidence.clone(),
                            walks: Vec::new(),
                        },
                        context.chars,
                    ));
                    parts = later;
                }
            }
            let at = out.len();
            out.extend(parts);
            arena.mark_continuations(&self.pointer, at, index, out);
            self.mark_enclosing(at, out);
        }
        let last = out.len() - 1;
        if arena.holds_array(&out[last].0.kind, &self.pointer) {
            self.open = Open::Tail {
                at: last,
                start: index + 1,
                chars: out[last].1,
            };
            self.open_evidence = out[last].0.evidence.clone();
        } else {
            // The item's last part has no slot for the next items.
            let context = &arena.splits[self.split].contexts[1];
            self.open = Open::Chunk {
                start: index + 1,
                chars: context.chars,
            };
            self.open_evidence = context.evidence.clone();
        }
        Ok(())
    }

    /// Item `index` alone, planned as the parts it takes from fragment `at`
    /// on: beside the first context when `at` opens the split, else beside
    /// the context a later part repeats.
    fn plan_single(
        &self,
        arena: &mut FragmentArena,
        index: usize,
        at: usize,
    ) -> Result<Vec<Planned>, DependencyError> {
        let mut parts = Vec::new();
        arena.plan_in(
            self.single(arena, index, at),
            self.catalog,
            self.item_window(arena, index)
                .with_head(self.limit(arena, at, index))
                .with_continuation(continues_chars(&self.pointer, index)),
            &mut parts,
        )?;
        Ok(parts)
    }

    /// Later parts of this split (from fragment `at` after `self.first`)
    /// continue the element the split lies in, unless a part already carries a
    /// narrower continuation inside it.
    fn mark_enclosing(&self, at: usize, out: &mut [Planned]) {
        if let Some((array, index)) = &self.enclosing {
            for slot in at.max(self.first + 1)..out.len() {
                mark_continued_element(array, *index, slot, out);
            }
        }
    }

    /// The window a single item plans in: the tail room only when it ends
    /// the split.
    fn item_window(&self, arena: &FragmentArena, index: usize) -> Window<'_> {
        self.window
            .for_item(index, arena.splits[self.split].items.len())
    }

    fn single(&self, arena: &FragmentArena, index: usize, at: usize) -> Value {
        let split = &arena.splits[self.split];
        let mut single = split.contexts[usize::from(at != self.first)].value.clone();
        if let Some(slot) = single.pointer_mut(&split.pointer) {
            *slot = Value::Array(vec![split.items[index].clone()]);
        }
        single
    }

    pub(super) fn close(&mut self, arena: &FragmentArena, end: usize, out: &mut Vec<Planned>) {
        match self.open {
            Open::Chunk { start, chars } => self.flush(start, end, chars, out),
            Open::Tail { at, start, chars } => self.close_tail(at, start..end, chars, out),
        }
        let context = &arena.splits[self.split].contexts[usize::from(end > 0)];
        self.open = Open::Chunk {
            start: end,
            chars: context.chars,
        };
        self.open_evidence = context.evidence.clone();
    }

    fn flush(&self, start: usize, end: usize, chars: usize, out: &mut Vec<Planned>) {
        if end <= start {
            return;
        }
        let chunk = FragmentKind::Chunk {
            split: self.split,
            start,
            end,
        };
        let element = (out.len() > self.first)
            .then(|| self.enclosing.clone())
            .flatten();
        let (kind, size) = match element {
            Some((array, index)) => {
                let size = chars - 1 + continues_chars(&array, index);
                (
                    FragmentKind::Continues {
                        inner: Box::new(chunk),
                        array,
                        index,
                    },
                    size,
                )
            }
            None => (chunk, chars - 1),
        };
        out.push((
            Fragment {
                kind,
                evidence: self.open_evidence.clone(),
                walks: Vec::new(),
            },
            size,
        ));
    }

    fn join_before(
        &self,
        arena: &FragmentArena,
        at: usize,
        before: Range<usize>,
        chars: usize,
        out: &mut [Planned],
    ) -> Result<(), DependencyError> {
        let (fragment, size) = &mut out[at];
        let inner = std::mem::replace(&mut fragment.kind, FragmentKind::Whole(0));
        fragment.kind = FragmentKind::Joined {
            inner: Box::new(inner),
            split: self.split,
            before,
            after: 0..0,
        };
        arena.merge_evidence(
            &mut fragment.evidence,
            &self.open_evidence,
            self.window.cancelled,
        )?;
        *size += chars;
        Ok(())
    }

    fn close_tail(&self, at: usize, after: Range<usize>, chars: usize, out: &mut [Planned]) {
        if after.is_empty() {
            return;
        }
        let (fragment, size) = &mut out[at];
        match &mut fragment.kind {
            FragmentKind::Joined {
                split, after: slot, ..
            } if *split == self.split => *slot = after,
            _ => {
                let inner = std::mem::replace(&mut fragment.kind, FragmentKind::Whole(0));
                fragment.kind = FragmentKind::Joined {
                    inner: Box::new(inner),
                    split: self.split,
                    before: 0..0,
                    after,
                };
            }
        }
        fragment.evidence = self.open_evidence.clone();
        *size = chars;
    }
}
