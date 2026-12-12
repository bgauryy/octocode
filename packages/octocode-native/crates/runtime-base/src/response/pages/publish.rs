//! The shared public shape of paging, which every row takes before what it
//! repeats is stated once ([`crate::response::hoist`]) and it is validated. Tools build page facts as they cut pages and read them back while
//! shaping; a caller sees one `pagination` object with one meaning per field,
//! and none at all when one page holds the complete result.
use crate::{id::ToolId, response::hoist::CALL_CHANNELS};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Keys a list or window block states about a complete page and nothing else.
const COMPLETE_KEYS: [&str; 6] = ["unit", "offset", "length", "total", "countScope", "hasMore"];
/// Units a page counts in text, not in rows: the reader cannot derive their
/// `length` from the rows listed, so such a block keeps `unit` and `length`.
const TEXT_UNITS: [&str; 4] = ["bytes", "chars", "characters", "lines"];
/// A block on a row or nested row: `pagination`, one file's patch window, or
/// one comment's or review's body window. With [`BLOCK_MAP`], every field the
/// contract types as a page block.
const BLOCKS: [&str; 3] = ["pagination", "patchPagination", "bodyPagination"];
/// A map of named blocks: one collection's page each.
const BLOCK_MAP: &str = "sectionPagination";
/// The cursors shaping stages read back from a block; `next.*` carries them.
const SHAPING_ONLY: [&str; 2] = ["nextOffset", "nextPage"];
/// The `next` calls that reach more of the list a holder's `pagination`
/// counts: its next page, the rest of a walk that stopped early, the rest
/// of a scan. Any other `next` call reads something else.
pub(crate) const LISTING_WALKS: [&str; 3] = ["nextPage", "continueWalk", "expandScan"];

pub(crate) fn publish_rows(structured: &mut Value) {
    let Some(rows) = structured.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    for row in rows {
        let Some(data) = row.get_mut("data") else {
            continue;
        };
        publish(data, false);
        if let Some(data) = data.as_object_mut() {
            drop_zero_disclosures(data);
        }
        serve_blocks(data);
    }
}

/// The last word on every block a row serves: whether more follows is the
/// reply's `next` to say (a reply that carries it is unfinished), so a block
/// states no `hasMore`; a `total` is stated only when it is exact, so a
/// floor (`countScope` other than `complete`) and the scope itself go. What
/// is left places a text window (`unit`, `offset`, `length`) or counts a
/// list exactly (`total`); a block that does neither is absent.
fn serve_blocks(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(serve_blocks),
        Value::Object(fields) => {
            for key in BLOCKS {
                if let Some(Value::Object(block)) = fields.get_mut(key)
                    && !served_block_states(block)
                {
                    fields.remove(key);
                }
            }
            if let Some(Value::Object(blocks)) = fields.get_mut(BLOCK_MAP) {
                blocks.retain(|_, block| block.as_object_mut().is_none_or(served_section_states));
                if blocks.is_empty() {
                    fields.remove(BLOCK_MAP);
                }
            }
            for (key, value) in fields.iter_mut() {
                // Calls are not evidence: their inputs are never rewritten.
                if !CALL_CHANNELS.contains(&key.as_str()) && key != BLOCK_MAP {
                    serve_blocks(value);
                }
            }
        }
        _ => {}
    }
}

/// Strips what a served block never states and says whether it still states
/// anything: a text window's place or an exact count.
fn served_block_states(block: &mut Map<String, Value>) -> bool {
    block.remove("hasMore");
    let exact = block
        .remove("countScope")
        .is_none_or(|scope| scope == "complete");
    if !exact {
        block.remove("total");
    }
    block.contains_key("unit") || block.contains_key("total") || block.contains_key("oversized")
}

/// A named section's block, served: what [`served_block_states`] strips, and
/// it stays while anything is left. A block whose count is a floor (the
/// provider capped the list) has no `unit` or `total` to state, yet its
/// place is the section's evidence: only a block that published complete is
/// absent ([`published_block_is_complete`], run before this).
fn served_section_states(block: &mut Map<String, Value>) -> bool {
    served_block_states(block) || !block.is_empty()
}

/// `enclosing` says a holder around `value` carries a listing walk.
fn publish(value: &mut Value, enclosing: bool) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|item| publish(item, enclosing)),
        Value::Object(fields) => publish_fields(fields, enclosing),
        _ => {}
    }
}

fn publish_fields(fields: &mut Map<String, Value>, enclosing: bool) {
    let enclosing = state_has_more(fields, enclosing) || enclosing;
    for key in BLOCKS {
        if let Some(Value::Object(block)) = fields.get_mut(key)
            && published_block_is_complete(block)
        {
            fields.remove(key);
        }
    }
    if let Some(Value::Object(block)) = fields.get_mut("pagination") {
        drop_row_unit(block);
    }
    if let Some(Value::Object(blocks)) = fields.get_mut(BLOCK_MAP) {
        blocks.retain(|_, block| {
            block
                .as_object_mut()
                .is_none_or(|block| !published_block_is_complete(block))
        });
        for block in blocks.values_mut().filter_map(Value::as_object_mut) {
            drop_row_unit(block);
        }
        if blocks.is_empty() {
            fields.remove(BLOCK_MAP);
        }
    }
    for (key, value) in fields.iter_mut() {
        // Calls are not evidence: their inputs are never rewritten.
        if !CALL_CHANNELS.contains(&key.as_str()) && key != BLOCK_MAP {
            publish(value, enclosing);
        }
    }
}

/// A page that remains counts rows: the rows listed are its length, and the
/// operation names the unit. Only a text window states them.
fn drop_row_unit(block: &mut Map<String, Value>) {
    if block
        .get("unit")
        .and_then(Value::as_str)
        .is_some_and(|unit| !TEXT_UNITS.contains(&unit))
    {
        block.remove("unit");
        block.remove("length");
    }
}

/// The one owner of a published `pagination.hasMore`: it is true only when
/// a call reaches more of that list ([`LISTING_WALKS`], in a `next` or a
/// producer's private `calls`). The object that holds the block and holds
/// such a call states true, whatever the tool wrote. A holder with no call
/// of its own (a file inside a row) has its list continued, if at all, by
/// the call of a holder around it (`enclosing`): there the producer's flag
/// says whether that call reaches this list, and with no call around it the
/// flag is false. A row the response page later splits keeps the flag: its
/// walk moves to `responsePagination.next`, and a part before the row's
/// last states true (`row_pages`). Returns whether this holder carries a
/// listing walk.
fn state_has_more(fields: &mut Map<String, Value>, enclosing: bool) -> bool {
    let continues = ["next", "calls"].iter().any(|channel| {
        fields
            .get(*channel)
            .and_then(Value::as_object)
            .is_some_and(|calls| LISTING_WALKS.iter().any(|walk| calls.contains_key(*walk)))
    });
    if let Some(Value::Object(block)) = fields.get_mut("pagination")
        && let Some(has_more) = block.get_mut("hasMore")
    {
        *has_more = Value::Bool(continues || (enclosing && *has_more == Value::Bool(true)));
    }
    continues
}

/// Drops the shaping-only keys and says whether what is left is a complete page.
fn published_block_is_complete(block: &mut Map<String, Value>) -> bool {
    for key in SHAPING_ONLY {
        block.remove(key);
    }
    complete(block)
}

/// One first page with nothing after it, stating only its own size: it
/// starts at 0, holds the whole `total` (when stated), and counts all of it
/// (`countScope` absent or `complete`). A total larger than the page, or a
/// floor (`loaded`, `partial`, `capped`), keeps the block.
fn complete(block: &Map<String, Value>) -> bool {
    block.get("hasMore") == Some(&Value::Bool(false))
        && block.get("offset").is_none_or(|offset| offset == 0)
        && block
            .get("total")
            .is_none_or(|total| Some(total) == block.get("length"))
        && block
            .get("countScope")
            .is_none_or(|scope| scope == "complete")
        && block
            .keys()
            .all(|key| COMPLETE_KEYS.contains(&key.as_str()))
}

/// A row whose page lies past the end of its list or body states it as the
/// row's `status:"outOfRange"`; its `pagination` keeps the size (`total`).
/// The one place a page's `outOfRange` fact becomes the row status, run
/// before notices are placed (an `outOfRange` row states guidance in hints).
pub(crate) fn state_out_of_range(structured: &mut Value) {
    let Some(rows) = structured.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    for row in rows {
        let Some(data) = row.get_mut("data").and_then(Value::as_object_mut) else {
            continue;
        };
        // A section past its end leaves the row's other sections standing:
        // its block's offset at its total says so, and the row keeps its
        // status.
        if let Some(Value::Object(sections)) = data.get_mut(BLOCK_MAP) {
            for block in sections.values_mut().filter_map(Value::as_object_mut) {
                block.remove("outOfRange");
            }
        }
        let past_end = data
            .get_mut("pagination")
            .and_then(Value::as_object_mut)
            .and_then(|block| block.remove("outOfRange"))
            == Some(Value::Bool(true));
        if past_end && row.get("status").is_none_or(|status| status == "empty") {
            row["status"] = Value::String("outOfRange".into());
        }
    }
}

/// Whether `data` states a partial reason.
fn states_reasons(data: &Map<String, Value>) -> bool {
    data.get("partialReasons")
        .and_then(Value::as_array)
        .is_some_and(|reasons| !reasons.is_empty())
}

/// A fact that says nothing happened is absent; the row states it when it did.
fn drop_zero_disclosures(data: &mut Map<String, Value>) {
    state_partial_once(data);
    data.retain(|key, value| match key.as_str() {
        "isPartial" => value != &Value::Bool(false),
        "filesSkipped" => value != 0,
        "diagnostics" | "warnings" | "partialReasons" => {
            value.as_array().is_none_or(|items| !items.is_empty())
        }
        _ => true,
    });
}

/// A partial page states it once. `partialReasons` already say so, and a
/// count that is a floor only because pages remain (`loaded`) is no partial
/// answer: then `isPartial` is absent. A count the provider capped or could
/// only partly read keeps `isPartial`, since the served block states no
/// scope; `coverage.state:"partial"` never stands beside another statement.
fn state_partial_once(data: &mut Map<String, Value>) {
    if data.get("isPartial") != Some(&Value::Bool(true)) {
        return;
    }
    let reasons = states_reasons(data);
    // More pages are the reply's `next` to say, not a partial answer.
    let loading = data
        .get("pagination")
        .and_then(|page| page.get("countScope"))
        .and_then(Value::as_str)
        .is_some_and(|scope| scope == "loaded");
    if reasons || loading {
        data.remove("isPartial");
    }
    if let Some(Value::Object(coverage)) = data.get_mut("coverage")
        && coverage.get("state").and_then(Value::as_str) == Some("partial")
    {
        coverage.remove("state");
        if coverage.is_empty() {
            data.remove("coverage");
        }
    }
}

/// Removes from each row the fields that repeat its query unchanged: `index`
/// already maps the row to its query. Only the first response to a fresh
/// request applies it; a page read through a cursor keeps them, because its
/// request names none of them. A value the tool resolved or changed differs
/// and stays. A file read can echo a commit-pinned ref as `commitSha`.
/// A member the form the row takes requires (a run read's `runId`) is never
/// an echo, so the published reply validates against its own schema
/// ([`needed_echoes`]).
pub fn drop_echoes(tool: ToolId, structured: &mut Value, queries: &[Value], row_indices: &[usize]) {
    let echoes = Echoes::of(tool, structured, queries, row_indices);
    if echoes.shared_whole {
        if let Some(envelope) = structured.as_object_mut() {
            envelope.shift_remove("shared");
        }
    } else if let Some(shared) = structured
        .pointer_mut("/shared/data")
        .and_then(Value::as_object_mut)
    {
        for key in &echoes.shared {
            shared.shift_remove(key);
        }
    }
    let Some(rows) = structured.get_mut("results").and_then(Value::as_array_mut) else {
        return;
    };
    for row in &echoes.rows {
        if let Some(data) = rows
            .get_mut(row.position)
            .and_then(|row| row.get_mut("data"))
            .and_then(Value::as_object_mut)
        {
            row.apply(data);
        }
    }
}

/// The UTF-16 units [`drop_echoes`] removes from `structured`'s compact
/// rendering: `structured` published measures its own size less these,
/// with no copy of it made to drop them.
#[must_use]
pub fn echo_units(
    tool: ToolId,
    structured: &Value,
    queries: &[Value],
    row_indices: &[usize],
) -> usize {
    let echoes = Echoes::of(tool, structured, queries, row_indices);
    let mut units = 0;
    if echoes.shared_whole {
        if let Some(envelope) = structured.as_object() {
            units += members_units(envelope, ["shared"].into_iter());
        }
    } else if let Some(shared) = structured
        .pointer("/shared/data")
        .and_then(Value::as_object)
    {
        units += members_units(shared, echoes.shared.iter().map(String::as_str));
    }
    let rows = structured.get("results").and_then(Value::as_array);
    for row in &echoes.rows {
        if let Some(data) = rows
            .and_then(|rows| rows.get(row.position))
            .and_then(|row| row.get("data"))
            .and_then(Value::as_object)
        {
            units += row.units(data);
        }
    }
    units
}

/// What [`drop_echoes`] removes, decided once for both applying and
/// measuring it.
#[derive(Default)]
struct Echoes {
    /// The `shared.data` members every row's query repeats.
    shared: Vec<String>,
    /// Every `shared.data` member goes, and `shared` with it.
    shared_whole: bool,
    rows: Vec<RowEchoes>,
}

impl Echoes {
    fn of(tool: ToolId, structured: &Value, queries: &[Value], row_indices: &[usize]) -> Self {
        let query_of = |row: &Value| {
            let index = row["index"]
                .as_u64()
                .map(octocode_engine::num::saturating_usize)?;
            row_indices
                .iter()
                .position(|original| *original == index)
                .and_then(|position| queries.get(position))
                .and_then(Value::as_object)
        };
        let mut echoes = Self::default();
        let shared = structured
            .pointer("/shared/data")
            .and_then(Value::as_object);
        let rows = structured["results"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        // What the response states once for every row (`shared.data`) echoes
        // the request when every row's query states it: each row reads it from
        // its query, the reading rule's last step.
        let asked = rows
            .iter()
            .map(query_of)
            .collect::<Option<Vec<_>>>()
            .filter(|asked| !asked.is_empty());
        let shared_echoes: BTreeSet<&str> = match (&asked, shared) {
            (Some(asked), Some(shared)) => shared
                .iter()
                .filter(|(key, value)| asked.iter().all(|query| echoed(tool, key, value, query)))
                .map(|(key, _)| key.as_str())
                .collect(),
            _ => BTreeSet::new(),
        };
        // What a row needs of them stays, stated once for every row.
        let mut kept = BTreeSet::new();
        for (position, row) in rows.iter().enumerate() {
            let Some(query) = query_of(row) else {
                continue;
            };
            if let Some(data) = row.get("data").and_then(Value::as_object) {
                let (row, needs) =
                    RowEchoes::of(tool, position, data, query, (shared, &shared_echoes));
                kept.extend(needs);
                if !row.fields.is_empty() || !row.sources.is_empty() {
                    echoes.rows.push(row);
                }
            }
        }
        if let Some(shared) = shared.filter(|_| asked.is_some()) {
            echoes.shared = shared_echoes
                .difference(&kept)
                .map(|key| (*key).to_owned())
                .collect();
            echoes.shared_whole = echoes.shared.len() == shared.len();
        }
        echoes
    }
}

/// What one row's `data` repeats of its query: whole members, and the
/// `source` of each resource its query names unchanged.
struct RowEchoes {
    position: usize,
    fields: Vec<String>,
    sources: Vec<String>,
}

impl RowEchoes {
    fn of(
        tool: ToolId,
        position: usize,
        data: &Map<String, Value>,
        query: &Map<String, Value>,
        (shared, shared_echoes): (Option<&Map<String, Value>>, &BTreeSet<&str>),
    ) -> (Self, BTreeSet<&'static str>) {
        let mut echoes: BTreeSet<&str> = shared_echoes
            .iter()
            .copied()
            .filter(|key| !data.contains_key(*key))
            .collect();
        echoes.extend(
            data.iter()
                .filter(|(key, value)| echoed(tool, key, value, query))
                .map(|(key, _)| key.as_str()),
        );
        let kept = needed_echoes(tool, data, shared, &echoes);
        let fields: Vec<String> = data
            .keys()
            .filter(|key| echoes.contains(key.as_str()) && !kept.contains(key.as_str()))
            .cloned()
            .collect();
        // A resource's `source` repeats the row's `resources.<key>` when
        // unchanged; resources that go whole leave none to drop.
        let sources = data
            .get("resources")
            .and_then(Value::as_object)
            .filter(|_| !fields.iter().any(|field| field == "resources"))
            .map(|resources| {
                resources
                    .iter()
                    .filter(|(key, resource)| {
                        resource.as_object().is_some_and(|resource| {
                            resource.contains_key("source")
                                && query.get("resources").and_then(|asked| asked.get(*key))
                                    == resource.get("source")
                        })
                    })
                    .map(|(key, _)| key.clone())
                    .collect()
            })
            .unwrap_or_default();
        let row = Self {
            position,
            fields,
            sources,
        };
        (row, kept)
    }

    fn apply(&self, data: &mut Map<String, Value>) {
        for field in &self.fields {
            data.shift_remove(field);
        }
        if let Some(resources) = data.get_mut("resources").and_then(Value::as_object_mut) {
            for key in &self.sources {
                if let Some(resource) = resources.get_mut(key).and_then(Value::as_object_mut) {
                    resource.remove("source");
                }
            }
        }
    }

    fn units(&self, data: &Map<String, Value>) -> usize {
        let mut units = members_units(data, self.fields.iter().map(String::as_str));
        if let Some(resources) = data.get("resources").and_then(Value::as_object) {
            for key in &self.sources {
                if let Some(resource) = resources.get(key).and_then(Value::as_object) {
                    units += members_units(resource, ["source"].into_iter());
                }
            }
        }
        units
    }
}

/// Which of a row's `echoes` (members of its `data`, or of `shared`, what the
/// response states once for every row) stay: the ones the form it takes
/// requires, and of the forms that accept the row without its other echoes
/// the one needing the fewest. Holding a form's required members is not yet
/// taking it (a run names its `pullRequests` by number, another form lists
/// them as records), so where forms need different echoes the contract
/// decides.
fn needed_echoes(
    tool: ToolId,
    data: &Map<String, Value>,
    shared: Option<&Map<String, Value>>,
    echoes: &BTreeSet<&str>,
) -> BTreeSet<&'static str> {
    if echoes.is_empty() {
        return BTreeSet::new();
    }
    let held =
        |name: &str| data.contains_key(name) || shared.is_some_and(|all| all.contains_key(name));
    let mut needs: Vec<BTreeSet<&'static str>> =
        crate::contracts::output_fields::data_required_sets(tool)
            .iter()
            .filter(|set| set.iter().all(|name| held(name)))
            .map(|set| {
                set.iter()
                    .map(String::as_str)
                    .filter(|name| echoes.contains(name))
                    .collect()
            })
            .collect();
    needs.sort_by(|one, other| (one.len(), one).cmp(&(other.len(), other)));
    needs.dedup();
    if needs.len() < 2 {
        return needs.pop().unwrap_or_default();
    }
    let accepted = |need: &BTreeSet<&'static str>| {
        let row: Map<String, Value> = shared
            .into_iter()
            .flatten()
            .chain(data)
            .filter(|(name, _)| !echoes.contains(name.as_str()) || need.contains(name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let reply = serde_json::json!({"results": [{"index": 0, "data": row}]});
        crate::contracts::validate_output(tool.as_str(), &reply).is_ok()
    };
    match needs.iter().position(accepted) {
        Some(least) => needs.swap_remove(least),
        None => needs.into_iter().flatten().collect(),
    }
}

/// Whether `data`'s member `key` repeats `query` unchanged.
fn echoed(tool: ToolId, key: &str, value: &Value, query: &Map<String, Value>) -> bool {
    tool.echo_query_field(key, query.get("operation").and_then(Value::as_str))
        .and_then(|field| query.get(field))
        == Some(value)
}

/// The units removing the members `keys` names takes from `map`'s compact
/// rendering: each `"key":value`, and a comma each, less one when none is
/// left.
fn members_units<'a>(map: &Map<String, Value>, keys: impl Iterator<Item = &'a str>) -> usize {
    let (mut units, mut removed) = (0, 0);
    for key in keys {
        if let Some(value) = map.get(key) {
            units += octocode_engine::json_size::utf16_units(key).unwrap_or(0)
                + 1
                + octocode_engine::json_size::utf16_units(value).unwrap_or(0);
            removed += 1;
        }
    }
    let commas = if removed == map.len() {
        removed.saturating_sub(1)
    } else {
        removed
    };
    units + commas
}

/// Removes from one row's `data` the members that repeat its `query`
/// unchanged ([`drop_echoes`]).
fn drop_row_echoes(tool: ToolId, data: &mut Map<String, Value>, query: &Map<String, Value>) {
    let (echoes, _) = RowEchoes::of(tool, 0, data, query, (None, &BTreeSet::new()));
    echoes.apply(data);
}

/// A row's `data` without the members that repeat its `query`, as a fresh
/// request's first page publishes it ([`drop_echoes`]); `None` when no
/// member repeats it.
#[must_use]
pub fn without_echoes(tool: ToolId, data: &Value, query: &Value) -> Option<Value> {
    let (Some(fields), Some(query)) = (data.as_object(), query.as_object()) else {
        return None;
    };
    let mut kept = fields.clone();
    drop_row_echoes(tool, &mut kept, query);
    let kept = Value::Object(kept);
    (kept != *data).then_some(kept)
}

#[cfg(test)]
mod tests;
