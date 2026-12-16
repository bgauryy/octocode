//! A very large generated file and a megabyte-long minified line: every
//! page stays within its window, page 1 names its first hit's file, line
//! and declaration, and walking the pages lists every hit exactly once.
use super::*;

/// Characters a page may spend past its window: the response envelope the
/// tool's rows sit in, which the window does not hold.
const ENVELOPE: usize = 2_000;

/// The characters `page` takes as the response publishes it: each hit as
/// its string, the form its window holds.
fn published_chars(page: &serde_json::Value) -> usize {
    let public = octocode_runtime_base::test_support::published(
        octocode_runtime_base::id::ToolId::StructureSearch,
        page,
    );
    let mut data = public["results"][0]["data"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    octocode_runtime_base::response::hoist::apply_on(
        octocode_runtime_base::id::ToolId::StructureSearch,
        &mut data,
    );
    octocode_engine::json_size::utf16_units(&serde_json::Value::Object(data)).expect("size")
}

/// Walk `row` page by page under `window`: every page, in order.
fn walk(root: &Fixture, row: serde_json::Value, window: usize) -> Vec<serde_json::Value> {
    let mut pages = Vec::new();
    let mut next = Some(row);
    while let Some(call) = next.take() {
        let page = run_window(&root.0, call, window).expect("page");
        assert!(pages.len() < 500, "nonterminating walk");
        let chars = published_chars(&page);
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

/// A match whose node holds a line too long for a row (a 300 KB declarator
/// on one minified line) shows the head of its node, as localSearch shows a
/// window of a hit on such a line: one row on one page, its start column
/// kept, a margin of its text marked clipped, and the page's required
/// `readWindow` call reads its lines exactly (the walk of that read is the runtime's
/// `a_match_window_reads_its_whole_line_once`). A short node on a short
/// line stays whole.
#[test]
fn a_node_on_a_line_too_long_for_a_row_shows_its_head_and_reads_its_lines() {
    use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
    use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    let root = Fixture::new();
    let items = (0..30_000)
        .map(|n| format!("\"item{n}\""))
        .collect::<Vec<_>>()
        .join(",");
    let line = format!("var a0=[{items}];");
    assert!(line.len() > 10 * MIN_BYTE_PAGE);
    root.write("huge.js", format!("{line}\nvar b=1;\n"));
    let file = root.0.join("huge.js");
    let out = run(
        &root.0,
        json!({"operation":"match","path":file,"rule":{"kind":"variable_declarator"}}),
    )
    .expect("match");
    let rows = out["files"][0]["matches"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{out}");
    let long = &rows[0];
    let column = long["column"]
        .as_u64()
        .expect("a long line's row keeps its column");
    let value = long["value"].as_str().expect("value");
    let head = value.strip_suffix(" …").expect("a clipped head says so");
    assert!(
        !head.is_empty() && head.len() <= MATCH_MARGIN,
        "{} bytes: {value}",
        head.len()
    );
    assert!(
        line[column as usize - 1..].starts_with(head),
        "the head is the node's own text at its column: {value}"
    );
    assert_eq!(rows[1]["value"], "b=1", "{out}");
    // The page leads to the read of the long row's lines, and only those: a
    // required call, served beside the rows as localSearch serves its
    // window reads.
    let reads = out["related"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|call| call["tool"] == "localFetch")
        .collect::<Vec<_>>();
    assert_eq!(reads.len(), 1, "{out}");
    let read = reads[0];
    assert_eq!(read["required"], true, "{read}");
    let queries = read["input"]["queries"].as_array().expect("queries");
    assert_eq!(queries.len(), 1, "{read}");
    assert_eq!(queries[0]["path"], out["files"][0]["path"], "{read}");
    assert_eq!(
        queries[0]["ranges"],
        json!([{"startLine": long["line"], "endLine": long.get("endLine").unwrap_or(&long["line"])}]),
        "{read}"
    );
    assert_eq!(queries[0]["view"], "content", "read as written: {read}");
}

/// The one required localFetch read of `out`: each of its queries' path and
/// ranges, read as written.
fn window_read(out: &serde_json::Value) -> Vec<(serde_json::Value, serde_json::Value)> {
    let reads = out["related"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|call| call["tool"] == "localFetch")
        .collect::<Vec<_>>();
    assert_eq!(reads.len(), 1, "one read: {out}");
    assert_eq!(reads[0]["required"], true, "{out}");
    reads[0]["input"]["queries"]
        .as_array()
        .expect("queries")
        .iter()
        .map(|query| {
            assert_eq!(query["view"], "content", "{query}");
            (query["path"].clone(), query["ranges"].clone())
        })
        .collect()
}

/// A 300 KB-line node `huge.js` holds, and the line itself.
fn huge_line(root: &Fixture) -> (std::path::PathBuf, String) {
    let items = (0..30_000)
        .map(|n| format!("\"item{n}\""))
        .collect::<Vec<_>>()
        .join(",");
    let line = format!("var a0=[{items}];");
    root.write("huge.js", format!("{line}\nvar b=1;\n"));
    (root.0.join("huge.js"), line)
}

/// A row that states its captures, or its provenance, on a line too long for
/// a row shows its head and leads to the read of its lines as a lean row
/// does; a capture that holds such a line states its span, which the same
/// read delivers, and a short capture keeps its text.
#[test]
fn captures_and_provenance_on_a_line_too_long_for_a_row_read_it_in_windows() {
    use octocode_tools_shared::source_view::extraction::MATCH_MARGIN;
    use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    let root = Fixture::new();
    let (file, line) = huge_line(&root);
    for shape in ["includeCaptures", "includeProvenance"] {
        let out = run(
            &root.0,
            json!({"operation":"match","path":file,"rule":{"pattern":"var $N=$V"},shape:true}),
        )
        .expect("match");
        let rows = out["files"][0]["matches"].as_array().expect("rows");
        let long = rows
            .iter()
            .find(|row| row["line"] == 1)
            .expect("the long row");
        let value = long["value"].as_str().expect("value");
        let head = value.strip_suffix(" …").expect("a clipped head says so");
        assert!(head.len() <= MATCH_MARGIN, "{shape}: {} bytes", head.len());
        assert!(line.starts_with(head), "{shape}: {value}");
        assert_eq!(
            window_read(&out),
            [(
                out["files"][0]["path"].clone(),
                json!([{"startLine": 1, "endLine": 1}])
            )],
            "{shape}"
        );
        if shape == "includeCaptures" {
            let captures = &long["metavarRanges"];
            assert_eq!(captures["N"][0]["text"], "a0", "{long}");
            let held = &captures["V"][0];
            assert!(held.get("text").is_none(), "{held}");
            let column = held["column"].as_u64().expect("its column") as usize;
            let end = held["endColumn"].as_u64().expect("its end") as usize;
            assert_eq!(
                (held["line"].as_u64(), held["endLine"].as_u64()),
                (Some(1), Some(1)),
                "{held}"
            );
            assert!(end - column > MIN_BYTE_PAGE, "{held}");
            assert!(
                line[column - 1..end - 1].starts_with('[') && line[..end - 1].ends_with(']'),
                "{held}"
            );
        }
    }
}

/// The read of a windowed row covers the lines its clipped text holds: a
/// block whose header holds a line too long for a row reads its header,
/// not the body the row does not show; a node whose end is the start of
/// the next line (a `#define` with its newline) ends on its own line.
#[test]
fn a_windowed_row_reads_the_lines_its_text_holds() {
    let root = Fixture::new();
    let params = (0..600)
        .map(|n| format!("p{n} /* param {n} */"))
        .collect::<Vec<_>>()
        .join(", ");
    root.write(
        "block.js",
        format!("function g({params}) {{\n  return 1;\n}}\n// tail\n"),
    );
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("block.js"),"rule":{"kind":"function_declaration"}}),
    )
    .expect("match");
    let row = &out["files"][0]["matches"][0];
    assert_eq!(
        (row["line"].as_u64(), row["endLine"].as_u64()),
        (Some(1), Some(3)),
        "{out}"
    );
    assert_eq!(
        window_read(&out),
        [(
            out["files"][0]["path"].clone(),
            json!([{"startLine": 1, "endLine": 1}])
        )],
        "the header's line, not the body: {out}"
    );
    let define = (0..1_500)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" + ");
    root.write("d.c", format!("#define BIG {define}\nint after = 1;\n"));
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("d.c"),"rule":{"kind":"preproc_def"}}),
    )
    .expect("match");
    let row = &out["files"][0]["matches"][0];
    assert_eq!(row["line"], 1, "{out}");
    assert!(
        row.get("endLine").is_none(),
        "it ends on its own line: {out}"
    );
    assert_eq!(
        window_read(&out),
        [(
            out["files"][0]["path"].clone(),
            json!([{"startLine": 1, "endLine": 1}])
        )],
        "{out}"
    );
}

/// Every row cut to its head states where its node ends: two nodes that
/// start at one column of a line too long for a row differ in nothing else.
/// The end is exclusive, in UTF-16 units on the row's last line, and with
/// the start column cuts exactly the node out of the line its read delivers;
/// a node that takes its newline ends where its own line does. A whole row
/// states no end column.
#[test]
fn a_windowed_row_states_where_its_node_ends() {
    let root = Fixture::new();
    let call = format!("foo(\"{}\")", "é😀x".repeat(2_000));
    let sum = format!("{call}+bar(1)");
    let line = format!("/* 😀 */ {sum};");
    root.write("two.js", format!("{line}\nfoo(2);\n"));
    let cut = |line: &str, row: &serde_json::Value| {
        let at = |key: &str| row[key].as_u64().expect("a column") as usize - 1;
        let units = line.encode_utf16().collect::<Vec<_>>();
        String::from_utf16(&units[at("column")..at("endColumn")]).expect("whole characters")
    };
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("two.js"),
            "rule":{"any":[{"pattern":"foo($A)"},{"pattern":"$L + $R"}]}}),
    )
    .expect("match");
    let rows = out["files"][0]["matches"].as_array().expect("rows");
    let long = rows
        .iter()
        .filter(|row| row["line"] == 1)
        .collect::<Vec<_>>();
    assert_eq!(long.len(), 2, "{rows:?}");
    assert_eq!(long[0]["column"], long[1]["column"], "{long:?}");
    assert_eq!(long[0]["value"], long[1]["value"], "{long:?}");
    let mut nodes = long.iter().map(|row| cut(&line, row)).collect::<Vec<_>>();
    nodes.sort_by_key(String::len);
    assert!(nodes == [call, sum], "each row's span cuts its own node");
    let whole = rows.iter().find(|row| row["line"] == 2).expect("foo(2)");
    assert!(whole.get("endColumn").is_none(), "{whole}");

    // A node whose exclusive end is the start of the next line.
    for ending in ["\n", "\r\n"] {
        let define = format!("#define BIG {}", "1 + ".repeat(1_500) + "1");
        root.write("d.c", format!("{define}{ending}int after = 1;{ending}"));
        let out = run(
            &root.0,
            json!({"operation":"match","path":root.0.join("d.c"),"rule":{"kind":"preproc_def"}}),
        )
        .expect("match");
        let row = &out["files"][0]["matches"][0];
        assert!(row.get("endLine").is_none(), "{ending:?}: {row}");
        assert!(cut(&define, row) == define, "{ending:?}: {row}");
    }
}
