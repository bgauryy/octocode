//! structureSearch leads through the response stage: a lead whose recovery the
//! output reference states once, by its note's code, reaches the caller
//! beside the matches it qualifies.
use crate::support::{Workspace, run};
use octocode_native::runtime::ToolRuntime;
use serde_json::{Value, json};

/// Two bare calls and one on a receiver: a bare-call pattern matches two,
/// and its receiver note counts the third.
const CALLS_TS: &str = "function f(client: C) {\n  runTask(\"inside\");\n  client.runTask(\"receiver\");\n}\nrunTask(\"outside\");\n";

/// A page with matches keeps the related rule with `any` that its
/// `structural.pattern.qualified` note promises, though the note carries no
/// recovery of its own; the lead lists every spelling.
#[tokio::test]
async fn a_receiver_note_beside_matches_keeps_its_any_rule_lead() {
    let workspace = Workspace::new();
    let file = workspace.write("src/calls.ts", CALLS_TS);
    let runtime = workspace.runtime(&[]);
    let row = run(
        &runtime,
        "structureSearch",
        json!({"path": file, "operation": "match", "rule": {"pattern": "runTask($$$A)"}}),
    )
    .await;
    let data = row.data();
    assert_eq!(data["matchCount"], 2, "{data}");
    let note = data["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|diagnostic| diagnostic["code"] == "structural.pattern.qualified")
        .unwrap_or_else(|| panic!("the receiver note: {data}"));
    assert!(note.get("recovery").is_none(), "{data}");
    let spellings = |call: &Value| {
        call["input"]["queries"][0]
            .pointer("/rule/any")
            .and_then(Value::as_array)
            .map(|any| {
                any.iter()
                    .filter_map(|rule| rule["pattern"].as_str())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let lead = data["related"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|call| call["tool"] == "structureSearch" && !spellings(call).is_empty())
        .unwrap_or_else(|| panic!("the `any` lead: {data}"));
    assert!(
        spellings(lead).contains(&"$QUALIFIER.runTask($$$A)".to_owned()),
        "{lead}"
    );
    let listed = run(&runtime, "structureSearch", lead["input"].clone()).await;
    assert_eq!(listed.data()["matchCount"], 3, "{}", listed.data());
    runtime.close().await;
}

/// What structureSearch answers `input` on the MCP channel or the CLI's,
/// each hit string as the object it states.
async fn answered(runtime: &ToolRuntime, mcp: bool, input: Value) -> Value {
    use crate::support::Run as _;
    let id = format!("match-{mcp}-{}", input["queries"][0]);
    let output = if mcp {
        let result = runtime
            .run_mcp(id, "structureSearch".into(), input)
            .await
            .expect("MCP match");
        crate::support::mcp_payload(&result)
    } else {
        runtime
            .run(id, "structureSearch".into(), input)
            .await
            .expect("CLI match")
            .structured_content
            .into_value()
    };
    crate::support::hit_objects(&output)
}

/// The lines the one localFetch read of `data` delivers, walked to its end
/// (each page's source text: its `length` bytes, after the gutter of a page
/// that starts the line, joined in order), without their last line break;
/// and the pages it took.
async fn read_lines(runtime: &ToolRuntime, data: &Value, id: &str) -> (String, usize) {
    use crate::support::Run as _;
    let reads = data["related"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|call| call["tool"] == "localFetch")
        .collect::<Vec<_>>();
    assert_eq!(reads.len(), 1, "{id}: one read of its lines: {data}");
    let mut text = String::new();
    let mut next = Some(reads[0]["input"].clone());
    let mut pages = 0;
    while let Some(input) = next.take() {
        pages += 1;
        assert!(pages < 1_000, "nonterminating read");
        let out = runtime
            .run(format!("read-{id}-{pages}"), "localFetch".into(), input)
            .await
            .expect("the read runs")
            .structured_content
            .into_value();
        let page = &out["results"][0]["data"];
        let content = page["content"].as_str().expect("content");
        let shown = page["pagination"]["length"]
            .as_u64()
            .map_or(content.len(), |length| length as usize);
        text.push_str(&content[content.len() - shown..]);
        next = crate::support::next_input(&out);
    }
    if text.ends_with('\n') {
        text.pop();
    }
    (text, pages)
}

/// A structureSearch match whose node holds a line too long for a row (a
/// 300 KB declarator on one minified line) shows the head of its node on one
/// page, as localSearch shows a window of a hit there, and leads to the
/// required read of its lines. Walking that read's pages rebuilds the line
/// exactly once, on the CLI and the MCP channel.
#[tokio::test]
async fn a_match_window_reads_its_whole_line_once() {
    let workspace = Workspace::new();
    let items = (0..30_000)
        .map(|n| format!("\"item{n}\""))
        .collect::<Vec<_>>()
        .join(",");
    let line = format!("var a0=[{items}];");
    let file = workspace.write("src/huge.js", format!("{line}\nvar b=1;\n"));
    let runtime = workspace.runtime(&[]);
    for mcp in [false, true] {
        let input = json!({"queries":[{"operation":"match","path":file,
            "rule":{"kind":"variable_declarator"}}]});
        let output = answered(&runtime, mcp, input).await;
        assert!(
            output.get("next").is_none(),
            "MCP={mcp}: one page: {output}"
        );
        let row = &output["results"][0];
        assert!(row.get("rowPart").is_none(), "MCP={mcp}: a head, not parts");
        let data = &row["data"];
        let hits = data["files"][0]["matches"].as_array().expect("matches");
        assert_eq!(hits.len(), 2, "MCP={mcp}: {data}");
        let head = hits[0]["value"]
            .as_str()
            .and_then(|value| value.strip_suffix(" …"))
            .unwrap_or_else(|| panic!("MCP={mcp}: a clipped head: {data}"));
        let column = hits[0]["column"].as_u64().expect("its column") as usize;
        assert!(line[column - 1..].starts_with(head), "MCP={mcp}: {head}");
        assert!(
            head.len() < line.len() / 100,
            "MCP={mcp}: a head of the line"
        );
        let (text, pages) = read_lines(&runtime, data, &format!("window-{mcp}")).await;
        assert_eq!(
            text, line,
            "MCP={mcp}: the read rebuilds the line once, in {pages} pages"
        );
    }
    runtime.close().await;
}

/// Captures and provenance on a 450 KB line of multibyte text lose nothing
/// to the window: the row shows its head, its one read rebuilds the line
/// byte for byte, the span of the capture that holds the long text cuts
/// exactly that text out of the line read, and a short capture on the same
/// line states its text. On the CLI and the MCP channel.
#[tokio::test]
async fn what_a_windowed_row_captures_is_cut_from_the_line_its_read_rebuilds() {
    let workspace = Workspace::new();
    let literal = format!("\"{}END_OF_VALUE\"", "é😀界".repeat(50_000));
    let selected = format!("call({literal}, \"é界\", tail)");
    let line = format!("fn main() {{ /* 😀 */ {selected}; }}");
    let file = workspace.write("src/long.rs", format!("{line}\nfn after() {{}}\n"));
    let runtime = workspace.runtime(&[]);
    // A row's columns count UTF-16 units from 1.
    let cut = |line: &str, from: &Value, to: &Value| {
        let at = |column: &Value| column.as_u64().expect("a column") as usize - 1;
        let units = line.encode_utf16().collect::<Vec<_>>();
        String::from_utf16(&units[at(from)..at(to)]).expect("whole characters")
    };
    for mcp in [false, true] {
        for shape in ["includeCaptures", "includeProvenance"] {
            let input = json!({"queries":[{"operation":"match","path":file,
                "rule":{"pattern":"call($A, $B, $C)"},shape:true}]});
            let output = answered(&runtime, mcp, input).await;
            let row = &output["results"][0];
            assert!(output.get("next").is_none(), "MCP={mcp} {shape}: one page");
            assert!(row.get("rowPart").is_none(), "MCP={mcp} {shape}: a head");
            let data = &row["data"];
            let hit = &data["files"][0]["matches"][0];
            let head = hit["value"]
                .as_str()
                .and_then(|value| value.strip_suffix(" …"))
                .unwrap_or_else(|| panic!("MCP={mcp} {shape}: a head: {data}"));
            assert!(selected.starts_with(head), "MCP={mcp} {shape}: {head}");
            let (text, pages) = read_lines(&runtime, data, &format!("{shape}-{mcp}")).await;
            assert!(
                text.as_bytes() == line.as_bytes(),
                "MCP={mcp} {shape}: the read rebuilds the line, in {pages} pages"
            );
            if shape == "includeProvenance" {
                let range = &hit["sourceRange"];
                let at = |key: &str| range[key].as_u64().expect("a byte offset") as usize;
                assert!(
                    text[at("startByte")..at("endByte")] == selected,
                    "MCP={mcp}: the row's bytes cut its node out of the line"
                );
                continue;
            }
            assert!(
                cut(&text, &hit["column"], &hit["endColumn"]) == selected,
                "MCP={mcp}: the row's span cuts its node out of the line"
            );
            let captures = &hit["metavarRanges"];
            let held = &captures["A"][0];
            assert!(held.get("text").is_none(), "MCP={mcp}: {data}");
            assert!(
                cut(&text, &held["column"], &held["endColumn"]) == literal,
                "MCP={mcp}: the capture's span cuts its text out of the line"
            );
            assert_eq!(captures["B"][0]["text"], "\"é界\"", "MCP={mcp}");
            assert_eq!(captures["C"][0]["text"], "tail", "MCP={mcp}");
        }
    }
    runtime.close().await;
}
