//! A row served as written (structureSearch code shape, lspSearch) shows its
//! file's source as written (docs/SECURITY.md "Source as written"), never
//! the caller's path text as written: a credential-shaped directory name in
//! a path the row names, echoes or continues reads as a read of the same
//! file names it, on every operation of both tools, on every page, on the
//! CLI and MCP surfaces alike. The token is fake.

use super::lsp_rows::{fake_server, node_available};
use crate::support::{Run as _, Workspace, mcp_payload};
use octocode_native::runtime::ToolRuntime;
use serde_json::{Value, json};

const A: &str =
    "export function hello(name: string) {\n  return name;\n}\nexport const x = hello(\"a\");\n";
const B: &str = "import { hello } from \"./a\";\nexport const y = hello(\"b\");\n";

/// Every string of `value`, object keys included.
fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
        Value::Object(fields) => {
            for (key, field) in fields {
                out.push(key.clone());
                strings(field, out);
            }
        }
        _ => {}
    }
}

/// Every page of `query` on `tool`, following the reply's `next` until none.
async fn pages(runtime: &ToolRuntime, mcp: bool, tool: &str, query: &Value) -> Vec<Value> {
    let mut input = json!({"queries": [query], "responseChars": 1200});
    let mut out = Vec::new();
    for page in 0.. {
        assert!(page < 200, "{tool} {query}: the walk terminates");
        let id = format!("written-paths-{page}");
        let reply = if mcp {
            let result = runtime
                .run_mcp(id, tool.into(), input.clone())
                .await
                .unwrap_or_else(|error| panic!("{tool} {query}: {error:?}"));
            mcp_payload(&result)
        } else {
            runtime
                .run(id, tool.into(), input.clone())
                .await
                .unwrap_or_else(|error| panic!("{tool} {query}: {error:?}"))
                .structured_content
                .into_value()
        };
        let next = reply.get("next").map(|next| next["input"].clone());
        out.push(reply);
        match next {
            Some(next) => input = next,
            None => break,
        }
    }
    out
}

#[tokio::test]
async fn a_credential_shaped_path_reads_as_a_read_names_it_on_every_written_row() {
    if !node_available() {
        return;
    }
    let token = format!("ghp_{}", "Fk9Zx9Lm2Vp4Kd8Rt7Yb6Nc3Fk9Zx9Lm2Vp4");
    let workspace = Workspace::new();
    // Enough hits and nodes that every view pages under its window.
    let long = A.repeat(40);
    let a = workspace.write(&format!("{token}/src/a.ts"), &long);
    let b = workspace.write(&format!("{token}/src/b.ts"), B);
    let src = a.parent().expect("src").to_owned();
    let top = src.parent().expect("token dir").to_owned();
    fake_server(
        &workspace,
        &src,
        (".ts", "typescript"),
        &[("a.ts", 3, 17), ("b.ts", 1, 16)],
        ("a.ts", 0, 16),
    );
    let runtime = workspace.runtime(&[]);
    // A read names the file with the token hidden: the form every row matches.
    let read = pages(&runtime, false, "localFetch", &json!({"path": a})).await;
    let named = read[0]["results"][0]["data"]["path"]
        .as_str()
        .unwrap_or_else(|| panic!("a read names its file: {}", read[0]))
        .to_owned();
    assert!(
        !named.contains(&token) && named.contains("[REDACTED"),
        "{named}"
    );
    let shown = named
        .strip_suffix("a.ts")
        .unwrap_or_else(|| panic!("{named}"))
        .to_owned();
    let hello = |operation: &str| json!({"operation": operation, "path": a, "symbolName": "hello", "line": 1});
    let queries = [
        ("structureSearch", json!({"operation":"tree","path":top})),
        ("structureSearch", json!({"operation":"files","path":top})),
        (
            "structureSearch",
            json!({"operation":"match","path":top,"rule":{"pattern":"hello($A)"}}),
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":top,"rule":{"pattern":"hello($A)"},"includeCaptures":true}),
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":top,"rule":{"pattern":"hello($A)"},"view":"paths"}),
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":top,"rule":{"pattern":"hello($A)"},"view":"countMatches"}),
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":a,"rule":{"pattern":"hello($A)"}}),
        ),
        ("structureSearch", json!({"operation":"symbols","path":a})),
        ("structureSearch", json!({"operation":"symbols","path":top})),
        (
            "structureSearch",
            json!({"operation":"syntaxTree","path":b}),
        ),
        (
            "structureSearch",
            json!({"operation":"syntaxTree","path":a}),
        ),
        ("lspSearch", hello("definition")),
        ("lspSearch", hello("typeDefinition")),
        ("lspSearch", hello("implementation")),
        ("lspSearch", hello("references")),
        ("lspSearch", hello("callers")),
        ("lspSearch", hello("callees")),
        ("lspSearch", hello("supertypes")),
        ("lspSearch", hello("subtypes")),
        ("lspSearch", hello("hover")),
        ("lspSearch", json!({"operation":"documentSymbols","path":a})),
        ("lspSearch", json!({"operation":"diagnostic","path":b})),
        (
            "lspSearch",
            json!({"operation":"workspaceSymbol","path":a,"symbolName":"hello"}),
        ),
    ];
    for mcp in [false, true] {
        for (tool, query) in &queries {
            let replies = pages(&runtime, mcp, tool, query).await;
            let mut texts = Vec::new();
            for reply in &replies {
                strings(reply, &mut texts);
            }
            for text in &texts {
                assert!(
                    !text.contains(&token),
                    "mcp={mcp} {tool} {query}: the path's token reached the reply in {text:?}"
                );
                // A path of the token's folder reads as the read names it.
                if text.contains("/src/") && text.contains("[REDACTED") {
                    assert!(
                        text.contains(&shown),
                        "mcp={mcp} {tool} {query}: {text:?} names the folder otherwise than the read ({shown})"
                    );
                }
            }
        }
    }
    runtime.close().await;
}
