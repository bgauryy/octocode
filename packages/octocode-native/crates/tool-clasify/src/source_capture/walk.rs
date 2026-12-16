//! The pages of one history item as one page of rows. ghGetHistoryItem
//! pages one item (a pull request, commit, comparison or issue) by its
//! sections: the item's row carries the call that reads on
//! (`next.nextPage`), and a changed file a window cuts continues on the next
//! page as the same file. Judged page by page, the first page looks like the
//! whole item, so a question about the item's changes is answered from its
//! first window. The walk reads on page by page, joins each item's rows, and
//! splits each changed file into its hunks
//! ([`crate::row_units::hunk_rows`]): one unit per hunk.
//!
//! A text a window cut (a patch, a body) is rejoined as the tool cut it: by
//! chars, anywhere in a line, its window stated beside it
//! (`patchPagination`, `bodyPagination`) or in its item's
//! `sectionPagination`. A later window that starts where the held one ends
//! is appended with nothing between, so the pages rebuild the text byte for
//! byte; the row's other fields, its identity among them, stay as first
//! stated.
//!
//! The pages share the capture's character limit, and the row's request
//! budget: the walk reads on only while the item it holds is a page the row
//! may judge ([`Admits`]), so an item past the budget is never read whole to
//! be priced and refused. A walk either stops leaves the call that reads on
//! as the page's own `next.nextPage` (the reply's top-level `next`), and the
//! page says what was not judged and why. A stop never splits a hunk across
//! replies: the hunk it would cut is set aside and the call reads on from
//! its header; the first hunk the walk holds is read whole instead, so the
//! walk always moves, and judged as one oversized unit when it alone passes
//! the budget ([`stop`]).
//!
//! The budget is checked each time the characters read have doubled since
//! the last check and where the walk ends, so the checks cost a constant
//! multiple of one check of the whole item; a check that fails finds the
//! first page past the budget by bisecting the pages read since the last
//! one that passed.
use super::SourceReader;
use crate::judgment::ClassificationError;
use crate::row_units::{hunk_rows, serialized_chars};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::paging::push_warnings;
use serde_json::{Map, Value};

/// The collections whose rows are items, matched across pages by `number`.
const ITEMS: [&str; 2] = ["pullRequests", "issues"];

/// Item fields a later page states again for what it read: the last one
/// read stands.
const RESTATED: [&str; 2] = ["sectionPagination", "next"];

/// Item fields whose lists every page adds to.
const LISTED: [&str; 4] = ["warnings", "partialReasons", "notices", "timedNotices"];

/// The call that reads on from `data`: the page's own `next.nextPage`, or
/// the first item's that has one. Taken out of the page.
fn take_walk(data: &mut Value) -> Option<Value> {
    if let Some(call) = data
        .get_mut("next")
        .and_then(Value::as_object_mut)
        .and_then(|next| next.shift_remove("nextPage"))
    {
        drop_empty_next(data);
        return Some(call);
    }
    for collection in ITEMS {
        for item in data
            .get_mut(collection)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(call) = item
                .get_mut("next")
                .and_then(Value::as_object_mut)
                .and_then(|next| next.shift_remove("nextPage"))
            {
                drop_empty_next(item);
                return Some(call);
            }
        }
    }
    None
}

fn drop_empty_next(row: &mut Value) {
    if let Some(fields) = row.as_object_mut()
        && fields
            .get("next")
            .and_then(Value::as_object)
            .is_some_and(Map::is_empty)
    {
        fields.shift_remove("next");
    }
}

/// The fields that name a child row across pages.
const IDENTITY: [&str; 3] = ["number", "id", "path"];

/// What names a child row across pages.
fn identity(row: &Value) -> Option<&Value> {
    IDENTITY
        .iter()
        .find_map(|field| row.get(*field).filter(|value| !value.is_null()))
}

/// Where a row states a text field's window: beside it as
/// `{field}Pagination` (a changed file's patch, a comment's body), or in its
/// item's `sectionPagination` (the item's own body).
fn window<'a>(row: &'a Map<String, Value>, field: &str) -> Option<&'a Map<String, Value>> {
    row.get(&format!("{field}Pagination"))
        .or_else(|| row.get("sectionPagination")?.get(field))
        .and_then(Value::as_object)
}

/// A window's `offset` and `length`.
fn span(window: &Map<String, Value>) -> Option<(u64, u64)> {
    Some((
        window.get("offset")?.as_u64()?,
        window.get("length")?.as_u64()?,
    ))
}

/// The text fields of `more` that continue `held`'s: each states a window
/// from past its start, in the unit of the window of the same field `held`
/// holds, starting where that window ends. The tool cuts a text by chars,
/// anywhere in a line, and its next window starts at the next char.
fn continued(held: &Map<String, Value>, more: &Map<String, Value>) -> Vec<String> {
    more.iter()
        .filter(|(field, text)| text.is_string() && held.get(*field).is_some_and(Value::is_string))
        .filter(|(field, _)| {
            let (Some(known), Some(later)) = (window(held, field), window(more, field)) else {
                return false;
            };
            let Some((offset, _)) = span(later) else {
                return false;
            };
            offset > 0
                && known.get("unit") == later.get("unit")
                && span(known).is_some_and(|(at, length)| at.saturating_add(length) == offset)
        })
        .map(|(field, _)| field.clone())
        .collect()
}

/// Append the text of each of `fields` in `more` to `held`'s, exactly as
/// the tool cut it (nothing between the parts), taking it and its window
/// out of `more`. Returns each field's window over the text now held.
fn join_text(
    held: &mut Map<String, Value>,
    more: &mut Map<String, Value>,
    fields: &[String],
) -> Vec<(String, Map<String, Value>)> {
    let mut joined = Vec::new();
    for field in fields {
        let (Some(mut whole), Some(later)) =
            (window(held, field).cloned(), window(more, field).cloned())
        else {
            continue;
        };
        let (Some((_, length)), Some((_, more_length))) = (span(&whole), span(&later)) else {
            continue;
        };
        let (Some(Value::String(text)), Some(Value::String(rest))) =
            (held.get_mut(field), more.shift_remove(field))
        else {
            continue;
        };
        text.push_str(&rest);
        more.shift_remove(&format!("{field}Pagination"));
        whole.insert("length".into(), (length + more_length).into());
        // What is left after the window is the later window's to state.
        for key in ["total", "hasMore", "nextOffset"] {
            match later.get(key) {
                Some(value) => whole.insert(key.into(), value.clone()),
                None => whole.shift_remove(key),
            };
        }
        joined.push((field.clone(), whole));
    }
    joined
}

/// Set `field`'s window on `row` to `whole`, where the row states it. A
/// text the walk now holds whole restates no window beside it, as the tool
/// shows a text it never cut.
fn place(row: &mut Map<String, Value>, field: &str, whole: Map<String, Value>) {
    let beside = format!("{field}Pagination");
    if row.contains_key(&beside) {
        // A published window may leave `hasMore` to its total.
        let read_whole = span(&whole).is_some_and(|(offset, length)| {
            offset == 0
                && whole.get("hasMore").and_then(Value::as_bool).map_or_else(
                    || whole.get("total").and_then(Value::as_u64) == Some(length),
                    |more| !more,
                )
        });
        if read_whole {
            row.shift_remove(&beside);
        } else {
            row.insert(beside, Value::Object(whole));
        }
    } else if let Some(sections) = row
        .get_mut("sectionPagination")
        .and_then(Value::as_object_mut)
    {
        sections.insert(field.to_owned(), Value::Object(whole));
    }
}

/// Restate, beside each changed file of `page` whose own window the tool
/// left to its holder's stream window, that window. The tool pages an
/// item's patches as one stream (`sectionPagination.patches`), and a file
/// whose own window equals the stream's states none beside it: the file is
/// the whole stream, as when `include` narrows the item to one file with a
/// patch. Its cut is then stated only on the item, so without this the
/// walk saw neither the cut it must not judge as whole nor the next
/// page's part that continues it. That is the only file with patch text
/// on its page, holding as many chars as the stream window does, on a
/// window that leaves text before or after it; any other file without its
/// own window is whole.
fn restate_stream_windows(page: &mut Value) {
    for at in holders(page) {
        let holder = holder_mut(page, at);
        let Some(stream) = holder["sectionPagination"]["patches"].as_object() else {
            continue;
        };
        let (Some((offset, length)), Some(total)) =
            (span(stream), stream.get("total").and_then(Value::as_u64))
        else {
            continue;
        };
        if offset == 0 && offset.saturating_add(length) >= total {
            continue;
        }
        let unit = stream
            .get("unit")
            .cloned()
            .unwrap_or_else(|| "chars".into());
        let Some(files) = holder["files"].as_array_mut() else {
            continue;
        };
        let mut texts = files
            .iter_mut()
            .filter(|row| row["patch"].as_str().is_some_and(|patch| !patch.is_empty()));
        let (Some(row), None) = (texts.next(), texts.next()) else {
            continue;
        };
        let held = row["patch"]
            .as_str()
            .map_or(0, |patch| patch.chars().count());
        if row.get("patchPagination").is_some() || u64::try_from(held).ok() != Some(length) {
            continue;
        }
        row["patchPagination"] = serde_json::json!({"unit": unit, "offset": offset,
            "length": length, "total": total, "hasMore": offset.saturating_add(length) < total});
    }
}

/// `row`'s `field`, unless null.
fn named<'a>(row: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    row.get(field).filter(|value| !value.is_null())
}

/// Whether two child rows name the same child: the same identity fields,
/// each equal, and at least one.
fn same_child(last: &Map<String, Value>, next: &Map<String, Value>) -> bool {
    IDENTITY.iter().any(|field| named(last, field).is_some())
        && IDENTITY
            .iter()
            .all(|field| named(last, field) == named(next, field))
}

/// Join `next`, a child row on a later page, into `last`, the last child
/// the item held, when it continues it: it names the same child (the same
/// identity fields, each equal), and a text a window cut
/// continues on it ([`continued`]). Only that text joins; each other field
/// `last` already states stands, so its identity stays single.
fn continue_child(last: &mut Map<String, Value>, next: &mut Map<String, Value>) -> bool {
    if !same_child(last, next) {
        return false;
    }
    let fields = continued(last, next);
    if fields.is_empty() {
        return false;
    }
    for (field, whole) in join_text(last, next, &fields) {
        place(last, &field, whole);
    }
    for (key, value) in std::mem::take(next) {
        last.entry(key).or_insert(value);
    }
    true
}

/// Append `more` (a later page's child rows) to `rows`. An item lists a
/// child once, so a first row that continues the cut text of the last row
/// naming the same child ([`continue_child`]) is joined into it; any other
/// row is its own. Rows a window lists without text (a changed file with no
/// patch, which the first window lists in file order) may stand after the
/// row it cut.
fn join_children(rows: &mut Vec<Value>, more: Vec<Value>) {
    let mut more = more.into_iter();
    let Some(mut first) = more.next() else {
        return;
    };
    let joined = match &mut first {
        Value::Object(next) => rows
            .iter_mut()
            .rev()
            .filter_map(Value::as_object_mut)
            .find(|last| same_child(last, next))
            .is_some_and(|last| continue_child(last, next)),
        _ => false,
    };
    if !joined {
        rows.push(first);
    }
    rows.extend(more);
}

/// Join `more`, one item's row on a later page, into `item`.
fn join_item(item: &mut Map<String, Value>, mut more: Map<String, Value>) {
    let fields = continued(item, &more);
    let windows = join_text(item, &mut more, &fields);
    for (key, value) in more {
        if RESTATED.contains(&key.as_str()) {
            item.insert(key, value);
            continue;
        }
        match (item.get_mut(&key), value) {
            (None, value) => {
                item.insert(key, value);
            }
            (Some(Value::Bool(known)), Value::Bool(more)) => *known |= more,
            (Some(Value::Array(known)), Value::Array(more)) if LISTED.contains(&key.as_str()) => {
                for entry in more {
                    if !known.contains(&entry) {
                        known.push(entry);
                    }
                }
            }
            (Some(Value::Array(known)), Value::Array(more)) if ITEMS.contains(&key.as_str()) => {
                for row in more {
                    let found = known.iter_mut().find(|known| {
                        identity(known).is_some() && identity(known) == identity(&row)
                    });
                    match (found.and_then(Value::as_object_mut), row) {
                        (Some(known), Value::Object(row)) => join_item(known, row),
                        (_, row) => known.push(row),
                    }
                }
            }
            (Some(Value::Array(known)), Value::Array(more))
                if more.iter().all(Value::is_object) =>
            {
                join_children(known, more);
            }
            // A scalar the first page stated stands.
            (Some(_), _) => {}
        }
    }
    // After the restated windows, so a joined text states its own.
    for (field, whole) in windows {
        place(item, &field, whole);
    }
}

/// Each item's changed files as their hunks.
fn split_hunks(data: &mut Value) {
    let split = |row: &mut Value| {
        if let Some(files) = row.get_mut("files").and_then(Value::as_array_mut) {
            *files = std::mem::take(files)
                .into_iter()
                .flat_map(|file| hunk_rows(&file).unwrap_or_else(|| vec![file]))
                .collect();
        }
    };
    split(data);
    for collection in ITEMS {
        for item in data
            .get_mut(collection)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            split(item);
        }
    }
}

/// The windows an item's sections stood at when the walk stopped.
fn stopped_at(data: &Value) -> Vec<String> {
    let mut windows = Vec::new();
    let mut state = |row: &Value, of: Option<String>| {
        for (section, block) in row["sectionPagination"].as_object().into_iter().flatten() {
            let (Some(offset), Some(length)) = (block["offset"].as_u64(), block["length"].as_u64())
            else {
                continue;
            };
            let unit = block["unit"].as_str().unwrap_or("chars");
            let total = block["total"]
                .as_u64()
                .map_or_else(|| "more".to_owned(), |total| total.to_string());
            let item = of.as_ref().map_or_else(String::new, |of| format!("{of} "));
            windows.push(format!(
                "{item}{section} {unit} {} of {total} read",
                offset.saturating_add(length)
            ));
        }
    };
    state(data, None);
    for collection in ITEMS {
        for item in data[collection].as_array().into_iter().flatten() {
            state(item, identity(item).map(ToString::to_string));
        }
    }
    windows
}

/// The item as the last budget check that passed left it (its call that
/// reads on still in it), how many pages it joins, and the pages read past
/// it, by the call that read them.
struct Checked {
    data: Value,
    pages: usize,
    since: Vec<Vec<Value>>,
}

impl Checked {
    /// The checked item with the pages of its first `calls` calls since
    /// joined, as the walk joined them, and how many pages that is.
    fn rebuilt(&self, calls: usize) -> (Value, usize) {
        let mut data = self.data.clone();
        let mut pages = self.pages;
        for read in &self.since[..calls] {
            take_walk(&mut data);
            for page in read {
                if let (Some(item), Value::Object(page)) = (data.as_object_mut(), page.clone()) {
                    join_item(item, page);
                }
                pages += 1;
            }
        }
        (data, pages)
    }

    /// The item as far as `admits` passes it: the checked item and the most
    /// calls since whose pages joined to it pass, found by bisection (the
    /// checked item passes; all the calls since do not), with its call that
    /// reads on still in it, how many pages it joins, and `bound`, what
    /// `admits` said of the next call's pages.
    fn at_budget(self, admits: Admits<'_>, bound: String) -> (Value, usize, String) {
        let (mut fits, mut past, mut bound) = (0, self.since.len(), bound);
        while past - fits > 1 {
            let mid = fits + (past - fits) / 2;
            match admits(&self.rebuilt(mid).0) {
                Ok(()) => fits = mid,
                Err(named) => {
                    past = mid;
                    bound = named;
                }
            }
        }
        let (data, pages) = self.rebuilt(fits);
        (data, pages, bound)
    }
}

/// Why a walk stopped before the item's last page.
enum Stop {
    /// Judging the next page too would pass the row's request budget,
    /// which the bound names.
    Budget(String),
    /// The pages read passed the capture's character limit.
    Capture,
}

/// The pages one walk reads: each call's through `read`, with its private
/// progress apart, every page kept by the query that read it.
struct Reader<R> {
    read: R,
    private: &'static std::collections::BTreeSet<String>,
    served: std::collections::HashMap<String, Value>,
    used: usize,
}

impl<R> Reader<R>
where
    R: FnMut(&Value, &Map<String, Value>) -> Result<Value, ClassificationError>,
{
    /// The pages of `call`, read and joined into `data` in order. A page the
    /// walk already read is a reader that loops, unless `again` (a stop
    /// reading on to the end of a hunk takes pages a budget check read and
    /// set aside): then it is the page as read.
    fn read_call(
        &mut self,
        data: &mut Value,
        call: &Value,
        again: bool,
    ) -> Result<Vec<Value>, ClassificationError> {
        let mut pages = Vec::new();
        for query in call["input"]["queries"].as_array().into_iter().flatten() {
            let key = query.to_string();
            let mut page = match self.served.get(&key) {
                Some(page) if again => page.clone(),
                Some(_) => {
                    return Err(ClassificationError::new(
                        ErrorCode::ClassificationContextFailed,
                        "The source reader offered a page it already served; nothing was judged.",
                        super::page::RERUN_HINT,
                    ));
                }
                None => {
                    let (progress, public): (Map<String, Value>, Map<String, Value>) = query
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(field, value)| (field.clone(), value.clone()))
                        .partition(|(field, _)| self.private.contains(field));
                    let page = (self.read)(&Value::Object(public), &progress)?;
                    self.used = self.used.saturating_add(serialized_chars(&page));
                    self.served.insert(key, page.clone());
                    page
                }
            };
            restate_stream_windows(&mut page);
            pages.push(page.clone());
            if let (Some(item), Value::Object(page)) = (data.as_object_mut(), page) {
                join_item(item, page);
            }
        }
        Ok(pages)
    }
}

/// Where a row of `files` stands: on the page itself (`None`), or on one of
/// its items.
type Holder = Option<(&'static str, usize)>;

/// The rows that hold changed files, in page order.
fn holders(data: &Value) -> Vec<Holder> {
    std::iter::once(None)
        .chain(ITEMS.into_iter().flat_map(|collection| {
            (0..data[collection].as_array().map_or(0, Vec::len))
                .map(move |index| Some((collection, index)))
        }))
        .collect()
}

fn holder(data: &Value, at: Holder) -> &Value {
    match at {
        None => data,
        Some((collection, index)) => &data[collection][index],
    }
}

fn holder_mut(data: &mut Value, at: Holder) -> &mut Value {
    match at {
        None => data,
        Some((collection, index)) => &mut data[collection][index],
    }
}

/// A hunk a stop may set aside: the last hunk of the last changed file the
/// walk holds. When a window cut that file (its patch has more), the text
/// past it is unread, so the hunk may go on there; one more header line
/// starts the next hunk.
struct Cut {
    at: Holder,
    file: usize,
    /// The byte the hunk's header starts at in the held patch.
    header: usize,
    /// The chars from the header to the held patch's end.
    tail: u64,
    /// No changed file before it holds patch text: the hunk is the first
    /// the walk holds.
    first: bool,
    /// The file's path.
    path: String,
}

/// Whether the held patch text from a line start is a hunk header, or as
/// much of one as a window left.
fn header_at(rest: &str) -> bool {
    const HEADER: &str = "@@ -";
    rest.starts_with(HEADER) || (!rest.is_empty() && HEADER.starts_with(rest))
}

/// The last hunk the walk holds ([`Cut`]): of the last changed file with
/// patch text, or, when `cut_only`, only if a window cut that file.
fn last_hunk(data: &Value, cut_only: bool) -> Option<Cut> {
    let mut last = None;
    let mut earlier = false;
    for at in holders(data) {
        for (file, row) in holder(data, at)["files"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let patch = row["patch"].as_str().unwrap_or_default();
            if patch.is_empty() {
                continue;
            }
            let cut = row["patchPagination"].as_object().is_some_and(|window| {
                window.get("hasMore") == Some(&Value::Bool(true))
                    || span(window)
                        .zip(window.get("total").and_then(Value::as_u64))
                        .is_some_and(|((offset, length), total)| {
                            offset.saturating_add(length) < total
                        })
            });
            last = (cut || !cut_only).then_some((at, file, earlier));
            earlier = true;
        }
    }
    let (at, file, earlier) = last?;
    let row = &holder(data, at)["files"][file];
    let patch = row["patch"].as_str()?;
    let header = std::iter::once(0)
        .chain(patch.match_indices('\n').map(|(at, _)| at + 1))
        .rfind(|&start| patch.get(start..).is_some_and(header_at))?;
    Some(Cut {
        at,
        file,
        header,
        tail: u64::try_from(patch.get(header..)?.chars().count()).unwrap_or(u64::MAX),
        first: header == 0 && !earlier,
        path: row["path"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Set `cut`'s hunk aside: `call` then reads on from its header (its
/// stream `offset` moved back by the chars set aside), and the held patch
/// ends before it (its row dropped when the hunk is all it held), so the
/// next page judges the hunk whole. `false`, and nothing changed, when the
/// call states no stream offset to move back.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "the text cut off is the hunk set aside: the call left reads it again, whole, from its header"
    )
)]
fn set_aside(data: &mut Value, cut: &Cut, call: &mut Value) -> bool {
    let Some([query]) = call["input"]["queries"]
        .as_array_mut()
        .map(Vec::as_mut_slice)
    else {
        return false;
    };
    let Some(was) = query["offset"].as_u64() else {
        return false;
    };
    let Some(from) = was.checked_sub(cut.tail) else {
        return false;
    };
    query["offset"] = from.into();
    if let Some(files) = holder_mut(data, cut.at)["files"].as_array_mut() {
        if cut.header == 0 {
            files.remove(cut.file);
        } else if let Some(row) = files.get_mut(cut.file) {
            if let Some(Value::String(patch)) = row.get_mut("patch") {
                patch.truncate(cut.header);
            }
            if let Some(window) = row["patchPagination"].as_object_mut()
                && let Some((_, length)) = span(window)
            {
                window.insert("length".into(), length.saturating_sub(cut.tail).into());
            } else if let Some(held) = row["patch"].as_str().map(|patch| patch.chars().count()) {
                // A file held whole until now: its window from its start.
                let held = u64::try_from(held).unwrap_or(u64::MAX);
                row["patchPagination"] = serde_json::json!({"unit": "chars", "offset": 0,
                    "length": held, "total": held.saturating_add(cut.tail), "hasMore": true});
            }
        }
    }
    // The stream window the item states now ends where the walk reads on.
    for at in holders(data) {
        if let Some(window) = holder_mut(data, at)["sectionPagination"]["patches"].as_object_mut()
            && let Some((offset, length)) = span(window)
            && offset.saturating_add(length) == was
        {
            let offset = offset.min(from);
            window.insert("offset".into(), offset.into());
            window.insert("length".into(), (from - offset).into());
            if window.contains_key("nextOffset") {
                window.insert("nextOffset".into(), from.into());
            }
        }
    }
    true
}

/// `data`, `pages` pages of an item, stopped (`why`) before the call in it
/// that reads on. A stop never cuts a hunk: one the stop would cut is set
/// aside for the next page to read whole, or, when it is the first the walk
/// holds (setting it aside would leave the next page where this one
/// started), read on to its end past the budget and judged alone, every
/// hunk after it set aside; only one past the capture limit stays cut, and
/// says so. The call left becomes the page's own
/// `next.nextPage` (the reply's top-level `next`), and a warning says where
/// the walk stopped, why, and what is not judged.
fn stop<R>(
    mut data: Value,
    mut pages: usize,
    why: &Stop,
    reader: &mut Reader<R>,
    max_chars: usize,
) -> Result<Value, ClassificationError>
where
    R: FnMut(&Value, &Map<String, Value>) -> Result<Value, ClassificationError>,
{
    let Some(mut call) = take_walk(&mut data) else {
        return Ok(data);
    };
    let mut whole = None;
    let mut cut = None;
    let mut ended = false;
    let mut again = std::collections::HashSet::new();
    loop {
        match last_hunk(&data, true) {
            Some(hunk) if !hunk.first => {
                if whole.is_none() && !set_aside(&mut data, &hunk, &mut call) {
                    cut = Some((hunk.path, false));
                }
                break;
            }
            Some(hunk) if matches!(why, Stop::Budget(_)) && reader.used <= max_chars => {
                if !again.insert(call.to_string()) {
                    return Err(ClassificationError::new(
                        ErrorCode::ClassificationContextFailed,
                        "The source reader offered a page it already served; nothing was judged.",
                        super::page::RERUN_HINT,
                    ));
                }
                whole.get_or_insert(hunk.path);
                pages += reader.read_call(&mut data, &call, true)?.len();
                if let Some(next) = take_walk(&mut data) {
                    call = next;
                    continue;
                }
                // The item ends within the pages just read: what follows the
                // hunk reads on from the end of their patch stream.
                let end = holders(&data).into_iter().find_map(|at| {
                    let (offset, length) =
                        span(holder(&data, at)["sectionPagination"]["patches"].as_object()?)?;
                    Some(offset.saturating_add(length))
                });
                match (end, call["input"]["queries"].as_array_mut()) {
                    (Some(end), Some(queries)) if queries.len() == 1 => {
                        queries[0]["offset"] = end.into();
                        ended = true;
                    }
                    _ => {
                        oversized(&mut data, why, whole.as_deref(), None);
                        return Ok(data);
                    }
                }
                break;
            }
            Some(hunk) => {
                cut = Some((hunk.path, true));
                break;
            }
            None => break,
        }
    }
    if whole.is_some() {
        // A hunk read on past the budget is judged alone: every hunk after
        // it is set aside for the next page.
        let mut moved = false;
        while let Some(hunk) = last_hunk(&data, false)
            && !hunk.first
            && set_aside(&mut data, &hunk, &mut call)
        {
            moved = true;
        }
        if ended && !moved {
            oversized(&mut data, why, whole.as_deref(), None);
            return Ok(data);
        }
    }
    data["next"]["nextPage"] = call;
    let windows = stopped_at(&data).join(", ");
    let stopped = match why {
        Stop::Budget(bound) => format!(
            "The walk of this item read {pages} pages and stopped before the next: judging it too would pass the row's request budget ({bound}). What is past it is not judged ({windows}); the reply's top-level `next` reads on from the first hunk not judged."
        ),
        Stop::Capture => format!(
            "The walk of this item read {pages} pages ({} characters) and stopped at the {max_chars}-character capture limit: what is past it is not judged ({windows}). The reply's top-level `next` reads on from the first hunk not judged.",
            reader.used
        ),
    };
    push_warnings(&mut data, [stopped]);
    oversized(&mut data, why, whole.as_deref(), cut);
    Ok(data)
}

/// Say how a hunk escaped the rule that a stop never cuts one: read
/// `whole` past the budget because it alone passes it, so no reply splits
/// it; or left `cut` (its path, and whether it alone passes the capture
/// limit, else the reader's next page states no stream offset to read it
/// whole from).
fn oversized(data: &mut Value, why: &Stop, whole: Option<&str>, cut: Option<(String, bool)>) {
    let mut notes = Vec::new();
    if let (Some(path), Stop::Budget(bound)) = (whole, why) {
        notes.push(format!(
            "The first hunk of {path} this page holds passes the row's request budget ({bound}) alone: it was read whole, so it is judged as one oversized unit (priced, or refused with its price) and never split across replies."
        ));
    }
    if let Some((path, alone)) = cut {
        let why = if alone {
            "it passes the capture limit alone"
        } else {
            "the reader's next page states no stream offset to read it whole from"
        };
        notes.push(format!(
            "The last hunk of {path} this page holds is cut where the walk stopped ({why}): this page judges its first part, and the reply's top-level `next` judges the rest as a unit of its own."
        ));
    }
    push_warnings(data, notes);
}

/// Whether a page of rows is one the row may judge within its request
/// budget; `Err` names the bound it passes.
pub type Admits<'a> = &'a dyn Fn(&Value) -> Result<(), String>;

/// Read the pages of one history item from `first`, its first page read
/// for `row`, through `read` (the reader row of the next page and its
/// private progress), and join them as one page: a text a window cut is
/// rebuilt as the tool cut it. The walk stops before the first page the row
/// may not judge with the pages before it (`admits`), and pages past
/// `max_chars` characters of page data are not read: either way the page's
/// `next.nextPage` then reads on from a hunk's start ([`stop`]), and a
/// warning says where the walk stopped.
pub(crate) fn walk(
    first: Value,
    row: &Value,
    read: impl FnMut(&Value, &Map<String, Value>) -> Result<Value, ClassificationError>,
    max_chars: usize,
    admits: Admits<'_>,
) -> Result<Value, ClassificationError> {
    let mut first = first;
    restate_stream_windows(&mut first);
    let mut reader = Reader {
        read,
        private: octocode_runtime_base::contracts::state_fields(ToolId::GhGetHistoryItem),
        served: std::collections::HashMap::from([(row.to_string(), first.clone())]),
        used: serialized_chars(&first),
    };
    if let Err(bound) = admits(&first) {
        return stop(first, 1, &Stop::Budget(bound), &mut reader, max_chars);
    }
    let mut checked = Checked {
        data: first.clone(),
        pages: 1,
        since: Vec::new(),
    };
    let mut check_at = reader.used.saturating_mul(2);
    let mut data = first;
    let mut pages = 1_usize;
    let at_budget = |checked: Checked, bound: String, reader: &mut Reader<_>| {
        let (data, pages, bound) = checked.at_budget(admits, bound);
        stop(data, pages, &Stop::Budget(bound), reader, max_chars)
    };
    while let Some(call) = take_walk(&mut data) {
        if reader.used > max_chars {
            if !checked.since.is_empty()
                && let Err(bound) = admits(&data)
            {
                // The call is back in the checked pages it came from.
                return at_budget(checked, bound, &mut reader);
            }
            data["next"]["nextPage"] = call;
            return stop(data, pages, &Stop::Capture, &mut reader, max_chars);
        }
        let read_pages = reader.read_call(&mut data, &call, false)?;
        pages += read_pages.len();
        checked.since.push(read_pages);
        if reader.used >= check_at {
            match admits(&data) {
                Ok(()) => {
                    checked = Checked {
                        data: data.clone(),
                        pages,
                        since: Vec::new(),
                    };
                    check_at = reader.used.saturating_mul(2);
                }
                Err(bound) => return at_budget(checked, bound, &mut reader),
            }
        }
    }
    if !checked.since.is_empty()
        && let Err(bound) = admits(&data)
    {
        return at_budget(checked, bound, &mut reader);
    }
    Ok(data)
}

/// [`walk`] through `dispatcher`'s ghGetHistoryItem reader, each changed
/// file split into its hunks; `admits` judges the item as it is judged,
/// split.
pub(super) fn whole_item(
    first: Value,
    row: &Value,
    admits: Admits<'_>,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
) -> Result<Value, ClassificationError> {
    let split = |data: &Value| {
        let mut data = data.clone();
        split_hunks(&mut data);
        admits(&data)
    };
    let mut data = walk(
        first,
        row,
        |next, progress| {
            super::page::read_one(
                ToolId::GhGetHistoryItem,
                next,
                Some(progress),
                dispatcher,
                context,
            )
            .map(|(data, _)| data)
        },
        dispatcher.text_capture_limit(),
        &split,
    )?;
    split_hunks(&mut data);
    Ok(data)
}

#[cfg(test)]
mod tests;
