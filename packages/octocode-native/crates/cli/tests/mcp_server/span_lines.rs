//! A span read over MCP states every line's source number the way the CLI
//! prints it, so an agent cites a line by its number and never counts lines:
//! whole files, ranges, disjoint ranges, block and context reads, and every
//! page of a paged walk, which rebuilds the file exactly once.

use super::{Server, Workspace};
use serde_json::{Value, json};

/// 18 functions, the third with a long body, a blank line between them.
fn fixture() -> Vec<String> {
    let mut lines = Vec::new();
    for function in 1..=18 {
        if function > 1 {
            lines.push(String::new());
        }
        lines.push(format!("/// Function {function}."));
        lines.push(format!("fn f{function}() -> u32 {{"));
        let body = if function == 3 { 30 } else { 2 };
        for step in 1..=body {
            lines.push(format!("    let value_{step} = {function} + {step};"));
        }
        lines.push(format!("    value_{body}"));
        lines.push("}".to_owned());
    }
    lines
}

/// The page's data: a plain success folds into top-level `data`, a page
/// with a cursor keeps its one indexed row.
fn data(reply: &Value) -> &Value {
    reply.get("data").unwrap_or(&reply["results"][0]["data"])
}

/// Each numbered row of `content` as (line, text), after an optional lead
/// block (`[outline…]` or `[hits]` up to its `--`); `--` separates windows.
/// Every row's text must equal that line of the file.
fn numbered_rows(content: &str, file: &[String]) -> Vec<u64> {
    let rows = if content.starts_with('[') {
        let end = content.find("\n--\n").expect("a lead block ends at --");
        &content[end + 4..]
    } else {
        content
    };
    let mut numbers = Vec::new();
    for row in rows.lines().filter(|row| *row != "--") {
        let digits = row.bytes().take_while(u8::is_ascii_digit).count();
        assert!(digits > 0, "an unnumbered row: {row:?} in {content}");
        let line: u64 = row[..digits].parse().expect("a line number");
        assert!(
            matches!(row.as_bytes()[digits], b':' | b'-'),
            "{row:?} has no mark"
        );
        let index = usize::try_from(line - 1).expect("an index");
        assert_eq!(&row[digits + 1..], file[index], "line {line} in {content}");
        numbers.push(line);
    }
    numbers
}

fn call(server: &mut Server, input: &Value) -> Value {
    let reply = server.request(
        "tools/call",
        json!({"name": "localFetch", "arguments": input}),
    );
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("a JSON text block: {reply}"));
    serde_json::from_str(text).expect("one JSON reply")
}

#[test]
fn span_reads_carry_the_cli_line_numbers() {
    let workspace = Workspace::new();
    let file = fixture();
    std::fs::write(
        workspace.workspace.join("spans.rs"),
        file.iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let mut server = Server::start(&workspace);
    server.request(
        "initialize",
        json!({"protocolVersion": "2025-11-25", "capabilities": {},
               "clientInfo": {"name": "test", "version": "1"}}),
    );
    server.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    for read in [
        json!({"path": "spans.rs"}),
        json!({"path": "spans.rs", "ranges": [{"startLine": 12, "endLine": 40}]}),
        json!({"path": "spans.rs", "ranges": [
            {"startLine": 2, "endLine": 4}, {"startLine": 12, "endLine": 40}
        ]}),
        json!({"path": "spans.rs", "matchString": ["fn f3()"], "block": true}),
        json!({"path": "spans.rs", "matchString": ["value_15 ="],
               "contextLines": {"before": 12, "after": 12}}),
    ] {
        let input = json!({ "queries": [read] });
        let mcp = call(&mut server, &input);
        let page = data(&mcp);
        for span in ["source", "sources"] {
            assert!(page.get(span).is_none(), "{read}: {mcp}");
        }
        let content = page["content"].as_str().unwrap_or_else(|| panic!("{mcp}"));
        assert!(!numbered_rows(content, &file).is_empty(), "{read}: {mcp}");
        let cli = workspace
            .cli()
            .args(["localFetch", &input.to_string(), "--json"])
            .output()
            .expect("CLI --json");
        let cli: Value = serde_json::from_slice(&cli.stdout).expect("CLI JSON");
        assert_eq!(
            page["content"], cli["results"][0]["data"]["content"],
            "MCP and CLI number {read} differently"
        );
    }

    // Walk every page: numbers rise across pages, each states its own line,
    // and a number left out is a blank line, so the walk rebuilds the file once.
    let mut input = json!({"queries": [{"path": "spans.rs", "limit": 25}]});
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        let reply = call(&mut server, &input);
        let page = data(&reply);
        for span in ["source", "sources"] {
            assert!(page.get(span).is_none(), "page {pages}: {reply}");
        }
        let content = page["content"]
            .as_str()
            .unwrap_or_else(|| panic!("{reply}"));
        seen.extend(numbered_rows(content, &file));
        pages += 1;
        let Some(next) = reply.get("next") else {
            break;
        };
        input = next["input"].clone();
    }
    assert!(pages > 1, "the walk should span pages: {pages}");
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]), "{seen:?}");
    let total = u64::try_from(file.len()).expect("a count");
    for line in 1..=total {
        let index = usize::try_from(line - 1).expect("an index");
        assert!(
            seen.contains(&line) || file[index].is_empty(),
            "line {line} is neither shown nor blank: {seen:?}"
        );
    }
    assert!(server.finish().success());
}
