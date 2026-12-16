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

#[derive(Default)]
pub(super) struct HitReads {
    yes: Vec<Span>,
    unsettled: Vec<Span>,
}

impl HitReads {
    /// Called in the same stable score order as the output. No second
    /// sort or reverse lookup by a possibly duplicated path:line is needed.
    pub(super) fn record(&mut self, span: Span, cells: &Value, any_noul: bool) {
        if any_noul {
            let score = top_noul(cells);
            if score >= combined::YES {
                self.yes.push(span);
            } else if score >= combined::NO {
                self.unsettled.push(span);
            }
        } else if cells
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
        {
            self.yes.push(span);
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
        let mut offer =
            |spans: &[Span], channel| reads(output, tool, query, data, spans, can_resume, channel);
        let yes = !self.yes.is_empty() && offer(&self.yes, "read");
        if self.unsettled.is_empty()
            || !offer(&self.unsettled, if yes { "readUnsettled" } else { "read" })
        {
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
