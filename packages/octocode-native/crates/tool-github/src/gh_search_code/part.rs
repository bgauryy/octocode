//! The part of one search page a response window holds: its rows are read in
//! rank order until the window is full, so a page that shows a few rows reads
//! a few files. The rest of the page is the next part: the same page's
//! continuation lists it from the same code-search answer ([`super::listed`]).
use super::code_output::{LinePlan, Resolution, shape_files};
use super::cut::{Cut, HitRuns, MAX_RANGES, Ranked, Unlisted};
use super::leads::unlisted_read;
use super::lines::{FileHits, SharedHits, Window};
use super::page_facts::reads_per_call;
use super::{GhSearchCodeQuery, Withholds};
use crate::gh_shared::{field_names, pick_rows};
use octocode_engine::json_size::utf16_units;
use octocode_github::{FILES_PER_REQUEST, GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::{Map, Value, json};

/// The chars a page's rows may fill: the row's share of the response page
/// less what the page states besides its rows, shown whole (`whole`) or as a
/// part that also carries the continuation to the rest of the page (`part`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Room {
    pub(super) whole: usize,
    pub(super) part: usize,
}

/// The [`Room`] `window` leaves once `skeleton(continues)`, the chars the
/// page states besides its rows, is taken. `None` (every row of the page,
/// read at once) without a window.
pub(super) fn budget(window: Option<usize>, skeleton: impl Fn(bool) -> usize) -> Option<Room> {
    window.map(|window| Room {
        whole: window.saturating_sub(skeleton(false)),
        part: window.saturating_sub(skeleton(true)),
    })
}

/// How many rows a batch may read for each row already shown. A larger
/// factor reads a page in fewer round trips (each costs a provider round
/// trip of latency) and may read more files a small window does not show
/// (each costs one core-quota request, and the next part shows it unread).
const READ_AHEAD: usize = 2;

/// Read the files of the leading rows of `items` that `room` holds, in rank
/// order, and return how many rows the page shows (at least one) and the
/// run of hits each lists ([`Shown`]): every row when all of them fit
/// `room.whole`, else the rows that fit `room.part`. A row fits at its
/// smallest cut ([`Runs`]), so a file with many hit lines pushes no row to a
/// later part while every row's smallest run fits; [`share`] then lists
/// each row as fully as the room allows.
///
/// Each batch holds as many rows as the room left holds at the largest row
/// measured so far, and no more than [`READ_AHEAD`] times the rows already
/// shown (the first, [`FILES_PER_REQUEST`]: the files one GraphQL request
/// reads in one round trip, whether three or ten are read; batches of three
/// and six took 4.7–5.8 s cold, 2026-12-04). So batches grow
/// 10, 20, 60, …, the reads of a batch go out together, and a batch read
/// past the window costs at most [`READ_AHEAD`] times the rows shown (the
/// first, one request), in about `log3` round trips of the rows it reads.
/// A row read past the window is not shown: the next part shows it. A row's
/// size is what it adds to the published page; the first row's counts only
/// until a second is measured, since it alone adds the page's identity. Past the part's cut, reading goes on only while the rest of
/// the page, at the smallest row measured, may still fit whole.
pub(super) async fn read(
    plan: &mut LinePlan,
    items: &[Value],
    query: &GhSearchCodeQuery,
    withholds: Withholds<'_>,
    room: Option<Room>,
    provider: &GitHubProvider,
    context: &RequestContext,
    security: &(impl ContentScan + Sync),
) -> Result<Shown, ProviderError> {
    let total = items.len();
    // A symlink's target is judged as a row's own path is.
    let read_withholds = withholds;
    let Some(room) = room else {
        plan.read(provider, 0..total, context, security, &read_withholds)
            .await?;
        return Ok(Shown {
            rows: total,
            cuts: Vec::new(),
        });
    };
    let window = plan.window();
    // `cut`: the rows a part shows, set once a row does not fit `room.part`;
    // reading then goes on only while the whole page may still fit. Rows
    // fit at their smallest cut ([`Runs`]); [`share`] then lists each as
    // fully as the room left allows.
    let (mut shown, mut used, mut cut) = (0, Used::default(), None);
    let mut read_sizes = ReadSizes::default();
    let mut measured: Vec<(Measured, Runs)> = Vec::new();
    let (mut largest, mut smallest) = (0_usize, 0_usize);
    while shown < total {
        let left = |limit: usize| limit.saturating_sub(used.fitted());
        let ahead = shown.saturating_mul(READ_AHEAD);
        let take = match cut {
            _ if shown == 0 => FILES_PER_REQUEST,
            None => read_sizes.fitting(shown, ahead.min(total - shown), largest, left(room.part)),
            Some(_) if !read_sizes.fits(shown, total - shown, smallest, left(room.whole)) => 0,
            Some(_) => {
                read_sizes.fitting(shown, ahead.min(total - shown), largest, left(room.whole))
            }
        };
        if take == 0 {
            if cut.is_none() {
                cut = Some(shown);
                continue;
            }
            break;
        }
        let end = shown.saturating_add(take).min(total);
        plan.read(provider, shown..end, context, security, &read_withholds)
            .await?;
        let resolution = plan.resolution(shown..end);
        for (row, hit) in items[shown..end].iter().zip(resolution.hits) {
            let runs = Runs::of(row, &hit, query, window);
            let measured_row = row_chars(
                row,
                hit,
                resolution.reference.clone(),
                query,
                withholds,
                &mut read_sizes,
            );
            let before = used.fitted();
            let next = used.with(&measured_row, runs.floor());
            let added = next
                .fitted()
                .saturating_sub(before)
                .saturating_sub(measured_row.read_chars);
            (largest, smallest) = if shown <= 1 {
                (added, added)
            } else {
                (largest.max(added), smallest.min(added))
            };
            if shown > 0 && next.fitted() > room.whole {
                return Ok(share(&measured, cut.unwrap_or(shown), room, total));
            }
            if shown > 0 && cut.is_none() && next.fitted() > room.part {
                cut = Some(shown);
            }
            used = next;
            measured.push((measured_row, runs));
            shown += 1;
        }
    }
    let rows = if shown == total {
        total
    } else {
        cut.unwrap_or(shown).max(1)
    };
    Ok(share(&measured, rows, room, total))
}

/// The rows a page shows, and the run each lists ([`share`]).
pub(super) struct Shown {
    pub(super) rows: usize,
    /// Per shown row, its cut; `None` (or past the end): listed whole.
    pub(super) cuts: Vec<Option<Cut>>,
}

/// The first `rows` of the `measured` rows, each listed as fully as the
/// room allows: the room of a whole page when they are all `total` rows,
/// else of a part. No row is cut while every row fits whole; else each
/// row is listed up to one level of chars (a row that fits under it whole,
/// a larger row cut to the most hits that fit it), the highest level whose
/// rows fit the room, so the largest rows are cut and every row keeps its
/// share. A row cut below its smallest run keeps that run. The room that
/// level leaves goes to hit lines: the cut rows list one more hit each, in
/// rank order, round after round, while the page still fits, so the page
/// leaves unused less than any cut row's next hit takes.
fn share(measured: &[(Measured, Runs)], rows: usize, room: Room, total: usize) -> Shown {
    // Only the shown rows share the room; a row measured past them is the
    // next part's, listed there.
    let measured = &measured[..rows.min(measured.len())];
    let limit = if rows == total { room.whole } else { room.part };
    let used = measured
        .iter()
        .fold(Used::default(), |used, (row, _)| used.with(row, 0));
    let chars = used.chars();
    let whole = || Shown {
        rows,
        cuts: Vec::new(),
    };
    if chars <= limit {
        return whole();
    }
    // A page with a cut row also says it is partial.
    let limit = limit.saturating_sub(cut_page_chars());
    // The page with cuts saving `saved` chars on `cut` rows: less the
    // `readHits` calls their reads open beside the reads whole rows offer.
    let page = |(saved, cut): (usize, usize)| {
        let calls = ReadSizes { reads: used.reads }.add(cut);
        chars.saturating_sub(saved).saturating_add(calls)
    };
    let saved_at = |runs: &Runs, pick: Option<usize>| pick.map_or(0, |at| runs.cuts[at].0);
    let at = |level: usize| {
        let picks = measured
            .iter()
            .map(|(row, runs)| runs.pick(row.full, level))
            .collect::<Vec<_>>();
        let totals =
            measured
                .iter()
                .zip(&picks)
                .fold((0, 0), |(saved, cut), ((_, runs), &pick)| {
                    (
                        saved + saved_at(runs, pick),
                        cut + usize::from(pick.is_some()),
                    )
                });
        (picks, totals)
    };
    let (mut low, mut high) = (
        0,
        measured.iter().map(|(row, _)| row.full).max().unwrap_or(0),
    );
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if page(at(mid).1) <= limit {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let (mut picks, (mut saved, mut cut)) = at(low);
    // Round after round, each cut row in rank order lists its next hit (its
    // next larger cut, or the row whole) while the page still fits.
    loop {
        let mut grew = false;
        for ((_, runs), pick) in measured.iter().zip(picks.iter_mut()) {
            let Some(now) = *pick else {
                continue;
            };
            let next = (now + 1 < runs.cuts.len()).then_some(now + 1);
            let after = (
                (saved - runs.cuts[now].0) + saved_at(runs, next),
                cut - usize::from(next.is_none()),
            );
            if page(after) <= limit {
                (*pick, (saved, cut), grew) = (next, after, true);
            }
        }
        if !grew {
            break;
        }
    }
    let cuts = measured
        .iter()
        .zip(&picks)
        .map(|((_, runs), pick)| pick.map(|at| runs.cuts[at].1))
        .collect::<Vec<_>>();
    if cuts.iter().all(Option::is_none) {
        return whole();
    }
    Shown { rows, cuts }
}

/// What a page with a cut row states besides its rows: that it is partial
/// for the hit lines it leaves to reads (`hitLinesNotListed`), the most
/// [`super::page_facts::disclose_completeness`] adds for them, as the
/// response stage publishes it (its `partialReasons` say the page is
/// partial, so no `isPartial` stands beside them): the page's own fields
/// measured with the mark and without it.
fn cut_page_chars() -> usize {
    let published =
        |page: &Value| octocode_runtime_base::response::read_share::published_chars(page).row;
    let bare = json!({"files": []});
    let mut page = bare.clone();
    octocode_runtime_base::response::paging::mark_partial(
        &mut page,
        octocode_runtime_base::response::paging::PartialReason::HitLinesNotListed,
        &[],
    );
    published(&page).saturating_sub(published(&bare))
}

/// What listing a measured row cut to `count` of its hits saves, for each
/// count it can be cut to ([`Ranked::cut`]: with several keywords, the lines
/// holding every keyword first): the chars its unlisted lines take, less
/// what the cut adds (its `matchCount` and every hit's number). Its read
/// rides a `readHits` call the page prices once for the cut rows it holds
/// (a call's handle is one length whatever reads it holds). Only a cut
/// that saves chars is kept. A cut whose read would name more line ranges
/// than one read takes ([`MAX_RANGES`]) is never offered.
struct Runs {
    /// `(chars saved, cut)`, by the hits listed, ascending.
    cuts: Vec<(usize, Cut)>,
}

impl Runs {
    fn of(
        row: &Value,
        (sha, hits): &(String, SharedHits),
        query: &GhSearchCodeQuery,
        window: Window,
    ) -> Self {
        let none = Self { cuts: Vec::new() };
        let FileHits::Lines {
            lines,
            matched,
            subsets,
            best,
            line_count,
            declared,
            ..
        } = hits.as_ref()
        else {
            return none;
        };
        let partial = &subsets.partial;
        let listed = query.fields.is_empty()
            || query
                .fields
                .iter()
                .any(|field| field.to_string() == "matches");
        let Some(row) = row.as_object().filter(|_| listed && matched.len() > 1) else {
            return none;
        };
        let count = u32::try_from(*line_count).unwrap_or(u32::MAX);
        if unlisted_read(query, row, sha, &Unlisted::widest(count)).is_none() {
            return none;
        }
        // Each listed entry; and the number of each hit a cut leaves out,
        // which a cut row states in `matchedLines` ([`shape_files`]): a
        // listed hit states its number by its `:` mark, as a whole row's do.
        let entries = prefix(lines.iter().map(|line| utf16_units(line).unwrap_or(0) + 1));
        let numbers = prefix(matched.iter().map(|hit| {
            octocode_engine::json_size::decimal_digits(usize::try_from(*hit).unwrap_or(usize::MAX))
                + 1
        }));
        let all_numbers = numbers[matched.len()];
        // What a cut keeps of the row's `declarations` ([`Cut::apply`]):
        // each entry one of its hits states, once. One several hits state (a
        // section) leaves with the last of them, so every cut is priced by
        // the distinct entries its own hits state. An entry is priced named
        // unless the row states it by kind and lines alone
        // ([`declared_rows`](super::code_output::declared_rows)): its start
        // line listed, and no other entry starting there.
        let distinct = super::code_output::distinct_declarations(declared);
        let ids = distinct
            .iter()
            .enumerate()
            .map(|(id, (own, _))| (own.key(), id))
            .collect::<std::collections::HashMap<_, _>>();
        // No declaration means no per-hit work during pricing. Keep
        // only the hits that can actually contribute a declaration.
        let stated = declared
            .iter()
            .filter_map(|entry| {
                let index = matched.binary_search(&entry.hit).ok()?;
                Some((index, *ids.get(&entry.key())?))
            })
            .collect::<Vec<_>>();
        let priced = distinct
            .iter()
            .map(|&(own, shared)| {
                (
                    declaration_chars(own, true),
                    declaration_chars(own, false),
                    own.line,
                    !shared && super::code_output::lists_line(lines, own.line),
                )
            })
            .collect::<Vec<_>>();
        let all_declarations = priced
            .iter()
            .map(|&(named, unnamed, _, short)| if short { unnamed } else { named })
            .sum::<usize>();
        // The cut that last counted each entry: a cut counts an entry once.
        let mut counted = vec![0_usize; distinct.len()];
        let all_entries = entries[lines.len()];
        let ranked = Ranked::new(matched, partial, *best);
        let runs = HitRuns::new(matched, partial);
        let cuts = (1..matched.len())
            .filter_map(|listed| {
                let cut = ranked.cut(listed);
                let segments = runs.segments(cut)?;
                let spans = segments
                    .iter()
                    .map(|run| Cut::span(run, matched, window, count))
                    .collect::<Vec<_>>();
                if Cut::gaps(&segments, &spans, matched.len(), count).len() > MAX_RANGES {
                    return None;
                }
                // Spans ascend and do not overlap.
                let in_spans = |line: u32| {
                    let after = spans.partition_point(|&(first, _)| first <= line);
                    after > 0 && line < spans[after - 1].1
                };
                let kept_lines = Cut::listed(lines, &spans)
                    .into_iter()
                    .map(|range| entries[range.end] - entries[range.start])
                    .sum::<usize>();
                let kept_declarations = segments
                    .iter()
                    .flat_map(|run| {
                        let first = stated.partition_point(|&(hit, _)| hit < run.start);
                        let end = stated.partition_point(|&(hit, _)| hit < run.end);
                        stated[first..end].iter().map(|(_, id)| id)
                    })
                    .filter(|&&entry| std::mem::replace(&mut counted[entry], listed) != listed)
                    .map(|&entry| {
                        let (named, unnamed, line, short) = priced[entry];
                        // Priced named unless the cut surely lists its line.
                        if short && in_spans(line) {
                            unnamed
                        } else {
                            named
                        }
                    })
                    .sum::<usize>();
                // The numbers of the hits the cut leaves out (the last has
                // no comma after it). Its read rides a `readHits` call the
                // page prices once for every cut row it holds ([`share`],
                // [`Used::fitted`]).
                let listed_numbers = segments
                    .iter()
                    .map(|run| numbers[run.end] - numbers[run.start])
                    .sum::<usize>();
                let added = match all_numbers.saturating_sub(listed_numbers) {
                    0 => 0,
                    left => left - 1 + MATCHED_LINES_CHARS,
                };
                let kept = kept_lines + kept_declarations;
                let saved = (all_entries + all_declarations)
                    .saturating_sub(kept)
                    .checked_sub(added)?;
                (saved > 0).then_some((saved, cut))
            })
            .collect();
        Self { cuts }
    }

    /// The most a cut saves: what the row takes at its smallest run.
    fn floor(&self) -> usize {
        self.cuts.iter().map(|&(saved, _)| saved).max().unwrap_or(0)
    }

    /// The cut (its index in `cuts`; `None`: whole) of a row of `full`
    /// chars listed up to `level`: whole when it fits, else its largest cut
    /// that fits, else its smallest.
    fn pick(&self, full: usize, level: usize) -> Option<usize> {
        if full <= level || self.cuts.is_empty() {
            return None;
        }
        (0..self.cuts.len())
            .rev()
            .find(|&at| full.saturating_sub(self.cuts[at].0) <= level)
            .or_else(|| (0..self.cuts.len()).max_by_key(|&at| self.cuts[at].0))
    }
}

/// The chars one declaration takes in its row's `declarations`, with its
/// comma, `named` or by kind and lines alone: the line-first outline string
/// the response stage states it as
/// ([`octocode_runtime_base::response::symbol_outline::outline_lines`], the
/// function this prices through). Never more than the row measured for it
/// ([`row_chars`] counts the object or the string), so a cut never saves
/// less than this states.
fn declaration_chars(declared: &super::lines::Declared, named: bool) -> usize {
    let rows = [super::code_output::declaration_row(declared, named)];
    octocode_runtime_base::response::symbol_outline::outline_lines(&rows)
        .first()
        .map_or(0, |line| utf16_units(line).unwrap_or(0) + 1)
}

/// `"matchedLines":[]` and the comma before it: what a cut row adds besides
/// the numbers of the hits it leaves out.
const MATCHED_LINES_CHARS: usize = r#","matchedLines":[]"#.len();

/// Every executable source or hit read is published as a handle of this
/// length, regardless of the path, revision or ranges stored under it.
static READ_CURSOR_CHARS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| {
    let call = octocode_runtime_base::response::result::Continuation::cursor(
        ToolId::GhGetFileContent.as_str(),
        octocode_runtime_base::response::cursor::issued::placeholder(),
    );
    // The pager measures the kind before the public envelope removes it.
    utf16_units(&call).unwrap_or(0)
});

/// The `readHits` calls a page's reads take: as few as hold them,
/// [`reads_per_call`] reads each ([`super::page_facts::add_reads`]).
#[derive(Clone, Copy, Default)]
struct ReadSizes {
    reads: usize,
}

impl ReadSizes {
    /// The chars `reads` reads take on a page: their `readHits` call entries
    /// (the enclosing `next` object with the first), and, when they ride
    /// several calls, each row's name of the call that holds its read
    /// ([`super::code_output::shape_files`]).
    fn chars(reads: usize) -> usize {
        let per_call = reads_per_call();
        let key = |position: usize| octocode_runtime_base::id::numbered("readHits", position);
        let calls = (0..reads.div_ceil(per_call))
            .map(|index| {
                key(index).len()
                    + 3
                    + *READ_CURSOR_CHARS
                    + if index == 0 { r#","next":{}"#.len() } else { 1 }
            })
            .sum::<usize>();
        let named = if reads > per_call {
            (0..reads)
                .map(|position| r#","readHits":"""#.len() + key(position / per_call).len())
                .sum()
        } else {
            0
        };
        calls + named
    }

    /// The chars `reads` more reads add to the page.
    fn add(&mut self, reads: usize) -> usize {
        let before = Self::chars(self.reads);
        self.reads += reads;
        Self::chars(self.reads) - before
    }

    /// Rows still to show pay for their reads when every row shown so far
    /// offered one: the estimate the page's room is planned with.
    fn fits(self, shown: usize, count: usize, row_chars: usize, room: usize) -> bool {
        let mut next = self;
        let guidance = if shown > 0 && self.reads == shown {
            next.add(count)
        } else {
            0
        };
        count.saturating_mul(row_chars).saturating_add(guidance) <= room
    }

    fn fitting(self, shown: usize, ahead: usize, row_chars: usize, room: usize) -> usize {
        let upper = ahead.min(room / row_chars.max(1));
        (1..=upper)
            .rev()
            .find(|&count| self.fits(shown, count, row_chars, room))
            .unwrap_or(0)
    }
}

/// Running sums of `costs`, from 0: `sums[i]` is the cost of the first `i`.
fn prefix(costs: impl Iterator<Item = usize>) -> Vec<usize> {
    std::iter::once(0)
        .chain(costs.scan(0_usize, |sum, cost| {
            *sum += cost;
            Some(*sum)
        }))
        .collect()
}

/// The chars one shaped row takes: `full` as the row states its own
/// identity, `moved` once the page states it, and the page-level fields a
/// page of this row alone would state
/// ([`octocode_runtime_base::response::hoist::apply_on`]).
struct Measured {
    full: usize,
    moved: usize,
    read_chars: usize,
    /// The `readHits` reads the row offers listed whole (a row whose lines
    /// were not resolved).
    reads: usize,
    stated: Map<String, Value>,
}

/// The chars the rows shown so far take as the response stage publishes
/// them: while every row would state the same page identity, the page states
/// it once and each row takes its `moved` size; else each keeps its own. It
/// never counts less than the published rows take, so a part never overflows
/// its window.
#[derive(Default)]
struct Used {
    full: usize,
    moved: usize,
    /// What the rows' smallest cuts save ([`Runs::floor`]).
    saved: usize,
    /// The reads the rows offer listed whole ([`Measured::reads`]), and the
    /// rows a cut leaves a read of their own.
    reads: usize,
    cut: usize,
    /// The first row's page-level fields and the chars they take on the page.
    stated: Option<(Map<String, Value>, usize)>,
    shared: bool,
}

impl Used {
    fn with(self, row: &Measured, saved: usize) -> Self {
        let (stated, shared) = match self.stated {
            None => {
                let once = if row.stated.is_empty() {
                    0
                } else {
                    // `{…}` less its braces, plus the comma that joins it.
                    utf16_units(&row.stated).unwrap_or(0).saturating_sub(1)
                };
                (Some((row.stated.clone(), once)), true)
            }
            Some((first, once)) => {
                let shared = self.shared && row.stated == first;
                (Some((first, once)), shared)
            }
        };
        Self {
            full: self.full + row.full,
            moved: self.moved + row.moved,
            saved: self.saved + saved,
            reads: self.reads + row.reads,
            cut: self.cut + usize::from(saved > 0),
            stated,
            shared,
        }
    }

    fn chars(&self) -> usize {
        match &self.stated {
            Some((_, once)) if self.shared => self.moved + once,
            _ => self.full,
        }
    }

    /// The fewest chars the rows can take: listed whole, or each at its
    /// smallest cut with what a page of cut rows states besides them
    /// ([`cut_page_chars`]) and the `readHits` calls their reads open,
    /// whichever is smaller. Rows that fit whole need no cut, so a page
    /// never reserves a cut's statements for rows [`share`] lists whole.
    fn fitted(&self) -> usize {
        match self.saved {
            0 => self.chars(),
            saved => self.chars().min(
                self.chars().saturating_sub(saved)
                    + cut_page_chars()
                    + ReadSizes { reads: self.reads }.add(self.cut),
            ),
        }
    }
}

/// The response chars `row` takes once shaped with `hit` as the page shapes
/// it: the row as its `fields` pick lists it and the read lead an
/// unresolved row adds.
fn row_chars(
    row: &Value,
    hit: (String, SharedHits),
    reference: Option<String>,
    query: &GhSearchCodeQuery,
    withholds: Withholds<'_>,
    read_sizes: &mut ReadSizes,
) -> Measured {
    let mut rows = vec![row.clone()];
    let resolution = Resolution {
        sha: None,
        reference,
        hits: vec![hit],
        unlisted: Vec::new(),
    };
    let reads = shape_files(&mut rows, query, withholds, Some(resolution));
    let mut page = Value::Object(Map::from_iter([("files".to_owned(), Value::Array(rows))]));
    let fields = field_names(&query.fields);
    pick_rows(&mut page, "files", &super::row_id(&fields), &fields);
    let leads = read_sizes.add(reads.hits.len());
    let full = utf16_units(&page["files"][0]).unwrap_or(0) + 1 + leads;
    let mut data = Map::new();
    data.insert("files".into(), page["files"].take());
    octocode_runtime_base::response::hoist::apply_on(ToolId::GhSearchCode, &mut data);
    let moved = utf16_units(&data["files"][0]).unwrap_or(0) + 1 + leads;
    data.remove("files");
    Measured {
        full,
        moved,
        read_chars: leads,
        reads: reads.hits.len(),
        stated: data,
    }
}
