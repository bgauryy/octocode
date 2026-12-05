//! A very large generated file and a megabyte-long minified line: every
//! page stays within its window, page 1 names its first hit's file, line
//! and declaration, and walking the pages lists every hit exactly once.
use super::*;

/// Characters a page may spend past its window: the response envelope the
/// tool's rows sit in, which the window does not hold.
const ENVELOPE: usize = 2_000;

/// Walk `row` page by page under `window`: every page, in order.
fn walk(root: &Fixture, row: serde_json::Value, window: usize) -> Vec<serde_json::Value> {
    let mut pages = Vec::new();
    let mut next = Some(row);
    while let Some(call) = next.take() {
        let page = run_window(&root.0, call, window).expect("page");
        assert!(pages.len() < 500, "nonterminating walk");
        let chars = page.to_string().len();
        assert!(chars <= window + ENVELOPE, "{chars} chars: {page}");
        next = page["next"]
            .get("nextPage")
            .map(|call| call["input"]["queries"][0].clone());
        pages.push(page);
    }
    pages
}

#[test]
fn a_huge_generated_file_pages_every_hit_once_with_its_location() {
    let root = Fixture::new();
    let lines = 200_000;
    let mut source = String::with_capacity(lines * 24);
    source.push_str("export function main(): void {\n");
    for line in 2..lines {
        if line % 20_000 == 0 {
            source.push_str(&format!("  process.exit({line});\n"));
        } else {
            // Two tokens a line: the file stays within the parse budget of
            // the smallest host ([`octocode_syntax::structural::parse_cost`]).
            source.push_str("  v;\n");
        }
    }
    source.push_str("}\n");
    root.write("gen.ts", &source);
    let row = json!({"operation":"match","path":root.0,"parser":"typescript","rule":{"pattern":"process.exit($X)"}});
    let pages = walk(&root, row, 2_000);
    let first = &pages[0];
    assert_eq!(first["matchCount"], 9, "{first}");
    let file = &first["files"][0];
    assert!(
        file["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("gen.ts")),
        "{first}"
    );
    let hit = &file["matches"][0];
    assert_eq!(
        (hit["line"].as_u64(), hit["value"].as_str()),
        (Some(20_000), Some("process.exit(20000)")),
        "{first}"
    );
    assert_eq!(
        file["declarations"][hit["enclosing"].as_u64().expect("enclosing") as usize]["symbolName"],
        "main",
        "{first}"
    );
    let rows = ast_rows(&pages);
    let distinct = rows.iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!((rows.len(), distinct.len()), (9, 9), "{rows:?}");
}

#[test]
fn a_megabyte_minified_line_pages_every_hit_once_by_column() {
    let root = Fixture::new();
    let calls = 600;
    let line = (0..calls).map(|n| format!("f({n});")).collect::<String>();
    assert!(line.len() > 4_000);
    let padded = format!("{line}var pad=\"{}\";\n", "x".repeat(1024 * 1024));
    root.write("min.js", &padded);
    let row =
        json!({"operation":"match","path":root.0,"parser":"javascript","rule":{"pattern":"f($X)"}});
    let pages = walk(&root, row, 8_000);
    assert_eq!(pages[0]["matchCount"], calls, "{}", pages[0]);
    let rows = pages
        .iter()
        .flat_map(|page| {
            page["files"][0]["matches"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), calls);
    // One line holds every hit: each states its column, all distinct.
    let columns = rows
        .iter()
        .map(|row| {
            assert_eq!(row["line"], 1, "{row}");
            row["column"].as_u64().expect("a column on a shared line")
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(columns.len(), calls);
}

/// A lone hit on a line read in byte windows states its column: the line
/// alone does not say where on it the hit is.
#[test]
fn a_lone_hit_on_a_megabyte_line_states_its_column() {
    let root = Fixture::new();
    let pad = "x".repeat(1024 * 1024);
    root.write(
        "one.js",
        format!("var pad=\"{pad}\";g(1);\nvar short=1;g(2);\n"),
    );
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("one.js"),"parser":"javascript","rule":{"pattern":"g($X)"}}),
    )
    .expect("match");
    let rows = out["files"][0]["matches"].as_array().expect("rows");
    let long = rows
        .iter()
        .find(|row| row["line"] == 1)
        .expect("the long line's hit");
    let column = long["column"].as_u64().expect("its column");
    assert!(column as usize > pad.len(), "{long}");
    let short = rows
        .iter()
        .find(|row| row["line"] == 2)
        .expect("the short line's hit");
    assert!(
        short.get("column").is_none(),
        "a short line's lone hit needs none: {short}"
    );
}
