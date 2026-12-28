//! A content walk's pages are cut by what they publish: each page but the
//! last holds every row its budget allows, each row priced as the response
//! states it (its hit string, the column it keeps and its enclosing tag),
//! so a walk takes no more calls than its rows need.
use super::super::test_rows::run_window;
use octocode_engine::json_size::utf16_units;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::test_support::Fixture;
use serde_json::{Map, Value, json};

/// `files` Rust files, each with calls of `hit` whose arguments grow, so
/// rows differ in size.
fn hits(files: usize, per_file: usize) -> Fixture {
    let root = Fixture::new();
    for file in 0..files {
        let calls = (0..per_file)
            .map(|n| format!("    hit({});\n", "a".repeat(1 + (n * 7 + file) % 40)))
            .collect::<String>();
        root.write(
            &format!("f{file:02}.rs"),
            format!("fn caller_{file}() {{\n{calls}}}\n"),
        );
    }
    root
}

/// A page's data as the response publishes it: its paths named as the
/// response names them (from the workspace, `root`).
fn published(root: &std::path::Path, asked: &Value, page: &Value) -> Map<String, Value> {
    let mut page = page.clone();
    let (paths, _) = octocode_runtime_base::test_support::simple_policy(root);
    octocode_runtime_base::response::paths::shown_paths(false, &mut page, &paths, asked);
    let public = octocode_runtime_base::test_support::published(ToolId::StructureSearch, &page);
    let mut data = public["results"][0]["data"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    octocode_runtime_base::response::hoist::apply_on(ToolId::StructureSearch, &mut data);
    data
}

/// Chars a published value takes in its page: with its comma.
fn chars(value: &Value) -> usize {
    utf16_units(value).expect("size") + 1
}

/// [`hits`], beside `unparsed` files no grammar reads: page 1's census
/// names each.
fn hits_beside_unparsed(files: usize, per_file: usize, unparsed: usize) -> Fixture {
    let root = hits(files, per_file);
    for file in 0..unparsed {
        root.write(&format!("NOTES_{file:02}"), "plain notes\n");
    }
    root
}

/// `files` Rust files, each with `per_file` functions of long names, each
/// calling `hit` once: every row names a declaration of its own, which
/// costs more than the row, as in a library of small methods.
fn declared_hits(files: usize, per_file: usize) -> Fixture {
    let root = Fixture::new();
    for file in 0..files {
        let functions = (0..per_file)
            .map(|n| {
                format!(
                    "fn checks_its_argument_before_use_{file}_{n}() {{\n    hit({});\n}}\n",
                    "a".repeat(1 + (n * 7 + file) % 40)
                )
            })
            .collect::<String>();
        root.write(&format!("f{file:02}.rs"), functions);
    }
    root
}

/// Walks `root`'s `hit($A)` matches under `window` and checks every page
/// but the last holds every row its budget allows (the next row, with its
/// file's header and declaration when it opens its file, would not fit),
/// page 1 beside the census it reserves room for, and that no page passes
/// the window: the scan cut each window's pages as they are published, so
/// no window ends in a short page.
fn walk_is_full(root: &Fixture, window: usize) {
    let mut input = json!({
        "operation": "match",
        "path": root.0,
        "rule": {"pattern": "hit($A)"}
    });
    let first = input.clone();
    let mut pages = Vec::new();
    loop {
        let out = run_window(&root.0, input.clone(), window).expect("page");
        let data = published(&root.0, &input, &out);
        let more = data
            .get("next")
            .and_then(|next| next.get("nextPage"))
            .is_some();
        pages.push(data);
        if !more {
            break;
        }
        input =
            octocode_runtime_base::test_support::published_next_page(ToolId::StructureSearch, &out);
    }
    assert!(pages.len() > 2, "{} pages", pages.len());
    let rows = |data: &Map<String, Value>| -> usize {
        data.get("files")
            .and_then(Value::as_array)
            .map_or(0, |files| files.iter().map(chars).sum::<usize>())
    };
    let budget = super::content_budget_of(&root.0, window, &first);
    for (at, pair) in pages.windows(2).enumerate() {
        let (page, after) = (&pair[0], &pair[1]);
        let next_cost = next_row_chars(page, &after["files"][0]);
        // Page 1 keeps room for the census only the whole scan knows
        // ([`super::stream::census_reserve`]), or holds the census as
        // published when it takes more.
        let census = census_chars(page);
        let reserve = if at == 0 {
            census.max(super::stream::census_reserve(budget))
        } else {
            census
        };
        let filled = rows(page) + reserve + unlisted_separators(page);
        assert!(
            filled + next_cost > budget,
            "page {} of {}: {filled} chars of rows, and the next row ({next_cost} chars) fits a {budget}-char budget",
            at + 1,
            pages.len()
        );
        let whole = utf16_units(&Value::Object(page.clone())).expect("size");
        assert!(whole <= window, "page {}: {whole} chars > {window}", at + 1);
    }
}

/// The characters a page's census takes as published, with its fields.
fn census_chars(page: &Map<String, Value>) -> usize {
    let census = [
        "skippedPaths",
        "warnings",
        "skippedGrammars",
        "skippedFormats",
    ]
    .into_iter()
    .filter_map(|key| Some((key.to_owned(), page.get(key)?.clone())))
    .collect::<Map<_, _>>();
    if census.is_empty() {
        return 0;
    }
    utf16_units(&Value::Object(census)).expect("size")
}

/// What the first row of `opened` (the next page's first file) would add
/// to `page`: the row, its `enclosing` tag numbered as this page would list
/// its declaration, the declaration when this page lists it not yet, and
/// its file's header when it opens its file here.
fn next_row_chars(page: &Map<String, Value>, opened: &Value) -> usize {
    let row = opened["matches"][0].as_str().expect("a hit string");
    // The row without its tags, the declaration it names, and the tags after.
    let (bare, declaration, tags) = match row.rsplit_once(" (in ") {
        Some((bare, named)) => {
            let digits = named.bytes().take_while(u8::is_ascii_digit).count();
            let (index, tags) = named.split_at(digits);
            let index = index.parse::<usize>().expect("a declaration index");
            (bare, opened["declarations"].get(index), tags)
        }
        None => (row, None, ""),
    };
    let last = page["files"]
        .as_array()
        .and_then(|files| files.last())
        .filter(|last| last["path"] == opened["path"]);
    let listed = last
        .and_then(|last| last["declarations"].as_array().cloned())
        .unwrap_or_default();
    let Some(declaration) = declaration else {
        return chars(&json!(bare))
            + last.map_or_else(
                || chars(&json!({"path": opened["path"], "matches": []})),
                |_| 0,
            );
    };
    let (index, new) = match listed.iter().position(|known| known == declaration) {
        Some(index) => (index, false),
        None => (listed.len(), true),
    };
    let tagged =
        chars(&json!(format!("{bare} (in {index}{tags}"))) + joined_tags(&opened["matches"][0]);
    let declared = if new { chars(declaration) } else { 0 };
    let header = match last {
        Some(_) => 0,
        None => chars(&json!({"path": opened["path"], "declarations": [], "matches": []})),
    };
    tagged + declared + header
}

/// What pricing each tag of hit string `row` as a group of its own
/// (` (in 0) (col 5)`) charges beyond the one group it prints
/// (` (in 0, col 5)`).
fn joined_tags(row: &Value) -> usize {
    use octocode_runtime_base::response::symbol_outline::hit_row;
    let read = row.as_str().and_then(hit_row).expect("a hit string");
    let tags = read
        .as_object()
        .expect("a row")
        .keys()
        .filter(|key| !matches!(key.as_str(), "line" | "value"))
        .count();
    (" ()".len() - ", ".len()) * tags.saturating_sub(1)
}

/// The separators a page's prices charge that it does not print: each
/// file's last row and last declaration end their lists without a comma,
/// a file that lists no declaration prints no `declarations` field, and each
/// row joins its tags ([`joined_tags`]).
fn unlisted_separators(page: &Map<String, Value>) -> usize {
    page["files"].as_array().map_or(0, |files| {
        files
            .iter()
            .map(|file| {
                let rows = file["matches"].as_array().into_iter().flatten();
                let lists = match file["declarations"].as_array() {
                    Some(_) => 2,
                    None => 1 + super::enclosing::DECLARATIONS_FIELD_CHARS,
                };
                lists + rows.map(joined_tags).sum::<usize>()
            })
            .sum()
    })
}

#[test]
fn every_content_page_but_the_last_holds_all_its_budget_allows() {
    walk_is_full(&hits(30, 12), 8_000);
}

#[test]
fn page_one_holds_what_its_census_as_published_leaves() {
    walk_is_full(&hits_beside_unparsed(30, 12, 8), 8000);
}

#[test]
fn rows_that_each_name_a_declaration_fill_every_page_but_the_last() {
    walk_is_full(&declared_hits(40, 12), 8_000);
}

/// `files` Rust files, each with `per_file` calls of `hit` on lines too
/// long for a row: every row is cut to its head and states its columns.
fn windowed_hits(files: usize, per_file: usize) -> Fixture {
    use octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE;
    let root = Fixture::new();
    for file in 0..files {
        let calls = (0..per_file)
            .map(|n| format!("    hit({});\n", "a".repeat(MIN_BYTE_PAGE + n * 7 + file)))
            .collect::<String>();
        root.write(
            &format!("f{file:02}.rs"),
            format!("fn caller_{file}() {{\n{calls}}}\n"),
        );
    }
    root
}

#[test]
fn rows_cut_to_their_heads_fill_every_page_but_the_last() {
    walk_is_full(&windowed_hits(20, 12), 8_000);
}
