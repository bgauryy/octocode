//! Source reads for ranked search hits. Keep uncertainty separate and
//! use the ordinary readers for recovery, without re-running classification.
use super::super::combined;
use super::{Map, ToolId, Value, answer_of, json, page_row, top_noul};
use octocode_runtime_base::response::paging::push_warnings;

/// What a read of one unit opens: its file and the line ranges it was
/// judged on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) path: String,
    ranges: Vec<(u64, u64)>,
}

impl Span {
    /// The hit at `line..=last` judged on the lines `window` (its first and
    /// last; `None`: the hit's own lines only): that window, and at least
    /// [`READ_REACH`] lines either side of the hit.
    pub(super) fn hit(path: &str, (line, last): (u64, u64), window: Option<(u64, u64)>) -> Self {
        let (first, end) = window.unwrap_or((line, last));
        Self {
            path: path.to_owned(),
            ranges: vec![(
                first.min(line.saturating_sub(READ_REACH)).max(1),
                end.max(last.saturating_add(READ_REACH)),
            )],
        }
    }
}

/// What a read of one diff hunk opens: its file's lines the hunk spans,
/// as its header states them (`@@ -a,b +c,d @@`): the new side's `c..c+d-1`
/// at the item's head commit, or, for a hunk that only removes lines, the
/// old side's `a..a+b-1` at its base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Hunk {
    path: String,
    old: (u64, u64),
    new: (u64, u64),
}

/// The side a hunk's lines are read on (`true`: the new side, at the head
/// commit) and its first and last line.
type HunkLines = (bool, (u64, u64));

impl Hunk {
    /// The side the hunk's lines are read on and its first and last line
    /// ([`HunkLines`]).
    fn lines(&self) -> HunkLines {
        let span = |(start, count): (u64, u64)| (start, start + count.saturating_sub(1));
        if self.new.1 > 0 || self.old.1 == 0 {
            (true, span(self.new))
        } else {
            (false, span(self.old))
        }
    }
}

/// The hunk a history item's unit is ([`crate::row_units::hunk_rows`]): a
/// changed file's row whose `patch` is one hunk, its header first. `None`
/// for any other unit.
pub(super) fn hunk_of(state: &Value) -> Option<Hunk> {
    let file = state.get("files").unwrap_or(state);
    let path = file["path"].as_str()?;
    let header = file["patch"].as_str()?.lines().next()?;
    let ranges = header.strip_prefix("@@ -")?;
    let (ranges, _) = ranges.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    // `start,count`; a count left out is 1.
    let side = |range: &str| -> Option<(u64, u64)> {
        match range.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    Some(Hunk {
        path: path.to_owned(),
        old: side(old)?,
        new: side(new)?,
    })
}

/// Whether a unit's cells read as yes (`Some(true)`), unsettled
/// (`Some(false)`) or no (`None`): its highest `noul` against
/// [`combined::YES`] and [`combined::NO`], or, with no `noul` question, any
/// choice that does not abstain or any positive score.
fn verdict(cells: &Value, any_noul: bool) -> Option<bool> {
    if any_noul {
        let score = top_noul(cells);
        return (score >= combined::NO).then_some(score >= combined::YES);
    }
    cells
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, cell)| answer_of(cell))
        .any(|answer| {
            answer["choice"]
                .as_str()
                .is_some_and(|label| !combined::abstains(label))
                || answer["score"].as_f64().is_some_and(|score| score > 0.0)
        })
        .then_some(true)
}

#[derive(Default)]
pub(super) struct HitReads {
    yes: Vec<Span>,
    unsettled: Vec<Span>,
    yes_hunks: Vec<Hunk>,
    unsettled_hunks: Vec<Hunk>,
}

impl HitReads {
    /// Called in the same stable score order as the output. No second
    /// sort or reverse lookup by a possibly duplicated path:line is needed.
    pub(super) fn record(&mut self, span: Span, cells: &Value, any_noul: bool) {
        match verdict(cells, any_noul) {
            Some(true) => self.yes.push(span),
            Some(false) => self.unsettled.push(span),
            None => {}
        }
    }

    /// [`Self::record`] of a history item's hunk ([`hunk_of`]).
    pub(super) fn record_hunk(&mut self, hunk: Hunk, cells: &Value, any_noul: bool) {
        match verdict(cells, any_noul) {
            Some(true) => self.yes_hunks.push(hunk),
            Some(false) => self.unsettled_hunks.push(hunk),
            None => {}
        }
    }

    pub(super) fn attach(
        &self,
        output: &mut Value,
        tool: ToolId,
        query: &Value,
        data: &Value,
        can_resume: bool,
    ) {
        let (yes, unsettled) = if tool == ToolId::GhGetHistoryItem {
            let mut offer = |hunks: &[Hunk], channel| {
                hunk_reads(output, query, data, hunks, can_resume, channel)
            };
            let yes = !self.yes_hunks.is_empty() && offer(&self.yes_hunks, "read");
            let unsettled = !self.unsettled_hunks.is_empty()
                && offer(
                    &self.unsettled_hunks,
                    if yes { "readUnsettled" } else { "read" },
                );
            (yes, unsettled)
        } else {
            let mut offer = |spans: &[Span], channel| {
                reads(output, tool, query, data, spans, can_resume, channel)
            };
            let yes = !self.yes.is_empty() && offer(&self.yes, "read");
            let unsettled = !self.unsettled.is_empty()
                && offer(&self.unsettled, if yes { "readUnsettled" } else { "read" });
            (yes, unsettled)
        };
        if !unsettled {
            return;
        }
        let note = match (can_resume, yes) {
            (true, true) => "next.readUnsettled opens unsettled hits separately from yes hits.",
            (true, false) => {
                "No hit scored yes. next.read opens unsettled hits with context. Inspect the action before judging again."
            }
            (false, _) => {
                "Related source reads include unsettled hits. Inspect their context before judging again."
            }
        };
        push_warnings(output, [note.to_owned()]);
    }
}

/// What a hit unit was judged on, from what the judge read of it
/// ([`super::hits`]): the lines of its window (the hit and the context the
/// source listed around it), at least [`READ_REACH`] lines either side of
/// the hit, and the first line of the declaration it was judged inside.
pub(super) fn hit_span(state: &Value) -> Option<Span> {
    let path = state["path"].as_str()?;
    let target = &state["target"];
    let line = target["line"].as_u64()?;
    let last = target["lastLine"].as_u64().unwrap_or(line).max(line);
    let window = state["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry[0].as_u64())
        .fold(None, |held: Option<(u64, u64)>, at| {
            Some(held.map_or((at, at), |(first, end)| (first.min(at), end.max(at))))
        });
    let mut span = Span::hit(path, (line, last), window);
    if let Some(heading) = target["enclosing"]["line"].as_u64() {
        span.ranges.push((heading, heading));
    }
    Some(span)
}

/// Lines either side of a deciding hit a read adds at least, and the gap
/// below which two ranges of one file read as one.
const READ_REACH: u64 = 2;

/// Read each file in batches within the reader range limit (each unit's
/// [`Span`], overlapping or near ranges merged): `next.read`, `next.read2`,
/// … in the order the files' first deciding hits rank; without saved work,
/// required related reads. A GitHub code page's file is read at the commit
/// the page names; a local one rereads its path. Other tools' units have
/// no file to read.
pub(super) fn reads(
    output: &mut Value,
    tool: ToolId,
    query: &Value,
    data: &Value,
    deciding: &[Span],
    can_resume: bool,
    channel: &str,
) -> bool {
    let reader = match tool {
        ToolId::GhSearchCode => ToolId::GhGetFileContent,
        // A structureSearch listing (tree, files) names files, no lines.
        ToolId::StructureSearch
            if matches!(query["operation"].as_str(), Some("tree" | "files")) =>
        {
            return false;
        }
        ToolId::LocalSearch | ToolId::StructureSearch | ToolId::LspSearch => ToolId::LocalFetch,
        _ => return false,
    };
    let mut files: Vec<(&str, Vec<(u64, u64)>)> = Vec::new();
    for span in deciding {
        match files.iter_mut().find(|(known, _)| *known == span.path) {
            Some((_, spans)) => spans.extend(&span.ranges),
            None => files.push((&span.path, span.ranges.clone())),
        }
    }
    let mut calls = Map::new();
    for (path, mut spans) in files {
        spans.sort_unstable();
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for (start, end) in spans {
            match ranges.last_mut() {
                Some(last) if start <= last.1.saturating_add(READ_REACH + 1) => {
                    last.1 = last.1.max(end);
                }
                _ => ranges.push((start, end)),
            }
        }
        let mut row = json!({"path": path});
        if reader == ToolId::GhGetFileContent {
            // The file's own repository and commit, else the page's.
            let file = page_row(data, path);
            let field = |name: &str| {
                file.and_then(|file| file[name].as_str())
                    .or_else(|| data[name].as_str())
                    .or_else(|| query[name].as_str())
            };
            let (Some(owner), Some(repo)) = (field("owner"), field("repo")) else {
                continue;
            };
            row["owner"] = json!(owner);
            row["repo"] = json!(repo);
            if let Some(sha) = file
                .and_then(|file| file["commitSha"].as_str())
                .or_else(|| data["commitSha"].as_str())
            {
                row["ref"] = json!(sha);
            }
        }
        for batch in ranges.chunks(octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS) {
            let mut request = row.clone();
            request["ranges"] = batch
                .iter()
                .map(|(start, end)| json!({"startLine":start,"endLine":end}))
                .collect();
            let call = if can_resume {
                octocode_runtime_base::response::result::Continuation::continued(reader, request)
            } else {
                octocode_runtime_base::response::result::Continuation::related(reader, request)
                    .required()
            };
            let name = match calls.len() {
                0 => channel.to_owned(),
                at => format!("{channel}{}", at + 1),
            };
            calls.insert(name, call.build());
        }
    }
    if calls.is_empty() {
        return false;
    }
    octocode_runtime_base::response::result::attach_calls(output, Value::Object(calls));
    true
}

/// The commits a history item's hunks are numbered at, as its page states
/// them: the head its new lines are at, and the base its removed lines are
/// at (a pull request's or comparison's base, a commit's parent).
fn item_commits(data: &Value) -> (Option<&str>, Option<&str>) {
    let item = &data["pullRequests"][0];
    let sha = |field: &str| data[field].as_str().or_else(|| item[field].as_str());
    (
        sha("headCommitSha").or_else(|| data["commitSha"].as_str()),
        sha("baseCommitSha").or_else(|| data["parentCommitShas"][0].as_str()),
    )
}

/// Read each file's `hunks` of the history item `query` names: the lines
/// each hunk spans ([`Hunk::lines`]), each file one ghGetFileContent read at
/// the item's head commit, and one at its base for hunks that only remove
/// lines, in the order the files' first hunks rank: `next.read`,
/// `next.read2`, …; without saved work, required related reads. `false`
/// when the page names no commit to read them at.
fn hunk_reads(
    output: &mut Value,
    query: &Value,
    data: &Value,
    hunks: &[Hunk],
    can_resume: bool,
    channel: &str,
) -> bool {
    let (Some(owner), Some(repo)) = (query["owner"].as_str(), query["repo"].as_str()) else {
        return false;
    };
    let (head, base) = item_commits(data);
    let mut files: Vec<(&str, Vec<HunkLines>)> = Vec::new();
    for hunk in hunks {
        let lines = hunk.lines();
        match files.iter_mut().find(|(path, _)| *path == hunk.path) {
            Some((_, held)) => held.push(lines),
            None => files.push((&hunk.path, vec![lines])),
        }
    }
    let mut calls = Map::new();
    for (path, held) in files {
        for (new_side, at) in [(true, head), (false, base)] {
            let Some(sha) = at else { continue };
            let mut spans = held
                .iter()
                .filter(|(side, _)| *side == new_side)
                .map(|(_, span)| *span)
                .collect::<Vec<_>>();
            spans.sort_unstable();
            let mut ranges: Vec<(u64, u64)> = Vec::new();
            for (start, end) in spans {
                match ranges.last_mut() {
                    Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
                    _ => ranges.push((start, end)),
                }
            }
            for batch in ranges.chunks(octocode_runtime_base::id::MAX_INPUT_ARRAY_ITEMS) {
                let request = json!({"owner": owner, "repo": repo, "path": path, "ref": sha,
                    "ranges": batch
                        .iter()
                        .map(|(start, end)| json!({"startLine": start, "endLine": end}))
                        .collect::<Vec<_>>()});
                let call = if can_resume {
                    octocode_runtime_base::response::result::Continuation::continued(
                        ToolId::GhGetFileContent,
                        request,
                    )
                } else {
                    octocode_runtime_base::response::result::Continuation::related(
                        ToolId::GhGetFileContent,
                        request,
                    )
                    .required()
                };
                let name = match calls.len() {
                    0 => channel.to_owned(),
                    at => format!("{channel}{}", at + 1),
                };
                calls.insert(name, call.build());
            }
        }
    }
    if calls.is_empty() {
        return false;
    }
    octocode_runtime_base::response::result::attach_calls(output, Value::Object(calls));
    true
}
