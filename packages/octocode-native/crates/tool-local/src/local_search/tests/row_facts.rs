//! What a served row states of its hits and its scope: the declaration of
//! every hit a merged window holds, what a narrowing filter kept out of an
//! absence, the per-term counts of a count view, and the totals a walk's
//! last page states. Read from the call's served result.
use super::*;
use octocode_runtime_base::id::ToolId;
use serde_json::{Value, json};

/// The published reply, each hit string read back as its row, and each
/// nameless declaration entry with the name its hit's line tells
/// ([`named_entries`]).
fn served(root: &std::path::Path, fields: Value) -> Value {
    crate::test_support::hit_objects(&named_entries(root, &served_published(root, fields)))
}

/// `published` with each nameless declaration entry (`"<line>-<end>:<kind>"`,
/// one a hit opens on its own line) given its name back, as a reader takes
/// it: the declaration the parser places at a word of that hit's line with
/// the entry's kind and span, whose name the hit's shown line tells
/// by itself. Panics when no such declaration exists: the entry's kind, name and
/// span must rebuild from the row and its line.
fn named_entries(root: &std::path::Path, published: &Value) -> Value {
    use octocode_runtime_base::response::symbol_outline::outline_row;
    let mut out = published.clone();
    let Some(files) = out["results"][0]["data"]["files"].as_array_mut() else {
        return out;
    };
    for file in files
        .iter_mut()
        .filter(|file| file.get("declarations").is_some())
    {
        let path = root.join(file["path"].as_str().expect("a file path"));
        let rows =
            crate::test_support::hit_objects(&json!({"matches": file["matches"]}))["matches"]
                .take();
        let Some(entries) = file["declarations"].as_array_mut() else {
            continue;
        };
        for entry in entries.iter_mut() {
            let Some((_, row)) = entry.as_str().and_then(outline_row) else {
                continue;
            };
            if row["symbolName"] != "" {
                continue;
            }
            let line = row["line"].as_u64().expect("line");
            let end = row["endLine"].as_u64().unwrap_or(line);
            let kind = row["kind"]
                .as_str()
                .expect("a nameless entry states its kind");
            let shown = rows
                .as_array()
                .into_iter()
                .flatten()
                .find(|hit| hit["line"] == line)
                .and_then(|hit| hit["value"].as_str())
                .map(|value| own_line_of(value, line))
                .unwrap_or_else(|| panic!("no hit on line {line} opens {entry}"));
            let source = fs::read_to_string(&path).expect("source");
            let outline =
                crate::local_search::enclosing::Outline::of(&source, &path.to_string_lossy())
                    .expect("an outline");
            let text = source
                .lines()
                .nth(usize::try_from(line - 1).expect("line"))
                .expect("the line");
            let opened = (0..text.len())
                .filter(|at| text.is_char_boundary(*at))
                .filter_map(|at| {
                    outline.declared(
                        u32::try_from(line).expect("line"),
                        u32::try_from(at).expect("byte"),
                        1,
                    )
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(
                opened.len(),
                1,
                "{entry}: which of the declarations line {text:?} opens?"
            );
            let name = opened
                .into_iter()
                .filter_map(|index| outline.label(index))
                .find(|declared| {
                    u64::from(declared.line) == line
                        && u64::from(declared.end_line) == end
                        && declared.kind == kind
                })
                .map(|declared| declared.symbol_name)
                .unwrap_or_else(|| panic!("no {kind} {line}-{end} declared on its line: {entry}"));
            assert!(
                octocode_engine::search::tells_name(&shown, &name),
                "{entry}: line {shown:?} does not tell {name:?}"
            );
            let mut full = String::new();
            octocode_runtime_base::response::numbered::push_span(
                &mut full,
                line,
                end,
                &format!("{kind} {name}"),
            );
            *entry = Value::String(full);
        }
    }
    out
}

/// The text of line `line` in a hit's `value`: its `:` row when the value
/// is a numbered window, else its first line.
fn own_line_of(value: &str, line: u64) -> String {
    use octocode_runtime_base::response::numbered::{Mark, numbered_row};
    let rows = value
        .split('\n')
        .map(numbered_row)
        .collect::<Option<Vec<_>>>()
        .filter(|rows| value.contains('\n') && rows.iter().any(|row| row.mark == Mark::Selected));
    match rows {
        Some(rows) => rows
            .iter()
            .find(|row| row.line == line && row.mark == Mark::Selected)
            .map(|row| row.text.to_owned())
            .unwrap_or_default(),
        None => value.split('\n').next().unwrap_or_default().to_owned(),
    }
}

/// One localSearch call over `root` with `fields`, as an agent receives it:
/// the row staged as the runtime stages it, held to the output contract.
fn served_published(root: &std::path::Path, fields: Value) -> Value {
    let (policy, security) = policy_for(root);
    let result = search_in(&ls_query(fields, None), &policy, &security, None).expect("search");
    stage(&result)
}

/// `result` as an agent receives it (an empty row says so), held to the
/// output contract.
fn stage(result: &LocalSearchResult) -> Value {
    let mut data = result.to_row().expect("row");
    if result.status == SearchStatus::Empty {
        data["status"] = json!("empty");
    }
    let out = octocode_runtime_base::test_support::staged_response(ToolId::LocalSearch, vec![data]);
    octocode_runtime_base::contracts::validate_output("localSearch", &out)
        .unwrap_or_else(|error| panic!("{error}\n{out}"));
    assert_ne!(out["results"][0]["status"], "error", "{out}");
    out
}

fn data(out: &Value) -> &Value {
    &out["results"][0]["data"]
}

/// Three functions, one hit in each, close enough that three context lines
/// around each hit join them into one window.
const THREE_FNS: &str = "fn alpha() {\n    let a = ZETA;\n}\n\n\nfn beta() {\n    let b = ZETA;\n}\n\n\nfn gamma() {\n    let c = ZETA;\n}\n";

/// A declaration's name: the served row states it as an object or, once the
/// response stage forms it (Q5), as its line-first outline string.
fn declaration_name(declaration: &Value) -> String {
    let row = match declaration.as_str() {
        Some(text) => {
            octocode_runtime_base::response::symbol_outline::outline_row(text)
                .expect("an outline line")
                .1
        }
        None => declaration.clone(),
    };
    row["symbolName"]
        .as_str()
        .expect("a declaration")
        .to_owned()
}

/// The declaration names a row's hits name, in the order of its matched
/// lines.
fn owners(file: &Value, row: &Value) -> Vec<String> {
    let name = |index: &Value| {
        let index = usize::try_from(index.as_u64().expect("an index")).expect("index");
        declaration_name(&file["declarations"][index])
    };
    match &row["enclosing"] {
        Value::Array(indexes) => indexes.iter().map(name).collect(),
        Value::Null => Vec::new(),
        index => vec![name(index)],
    }
}

/// A merged window names the declaration of each hit it holds, aligned with
/// its matched lines, and the file lists each of them; a page that ends
/// inside the window names the declarations of the hits it shows.
#[test]
fn a_merged_window_names_the_declaration_of_every_hit_it_holds() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    let names = |out: &Value, expected: &[String]| {
        let file = &data(out)["files"][0];
        let rows = file["matches"].as_array().expect("rows");
        assert_eq!(rows.len(), 1, "one merged window: {out}");
        let lines = rows[0]["matchedLines"].as_array().expect("merged lines");
        assert_eq!(lines.len(), expected.len(), "{out}");
        assert_eq!(owners(file, &rows[0]), expected, "{out}");
        let listed = file["declarations"]
            .as_array()
            .expect("declarations")
            .iter()
            .map(declaration_name)
            .collect::<Vec<_>>();
        assert_eq!(listed, expected, "{out}");
    };
    fs::create_dir_all(root.join("src")).expect("dir");
    fs::write(root.join("src/two.rs"), THREE_FNS).expect("fixture");
    let whole = served(
        &root,
        json!({
            "path": root.join("src"),
            "matchString": ["ZETA"],
            "contextLines": {"before": 3, "after": 3}
        }),
    );
    names(&whole, &["alpha", "beta", "gamma"].map(str::to_owned));
    // Forty one-hit functions whose context windows join into one: the
    // window whose page 1 ends inside it shows some of the hits, and names
    // exactly their declarations.
    let functions = 40;
    fs::create_dir_all(root.join("many")).expect("dir");
    fs::write(
        root.join("many/many.rs"),
        (0..functions)
            .map(|n| format!("fn f{n:02}() {{\n    let v = ZETA;\n}}\n"))
            .collect::<String>(),
    )
    .expect("fixture");
    let request = ls_query(
        json!({
            "path": root.join("many"),
            "matchString": ["ZETA"],
            "contextLines": {"before": 3, "after": 3}
        }),
        None,
    );
    let (policy, security) = policy_for(&root);
    let cut = super::window_where(&request, (&policy, &security), |row| {
        row["files"][0]["matches"][0]["matchedLines"]
            .as_array()
            .is_some_and(|lines| lines.len() > 1 && lines.len() < functions)
    });
    let row = search_in(&request, &policy, &security, Some(cut))
        .expect("search")
        .to_row()
        .expect("row");
    let shown = row["files"][0]["matches"][0]["matchedLines"]
        .as_array()
        .map_or(0, Vec::len);
    let expected = (0..shown).map(|n| format!("f{n:02}")).collect::<Vec<_>>();
    names(&json!({"results": [{"data": row}]}), &expected);
}

/// A row whose hits all sit in one declaration names it once, as an index.
#[test]
fn a_merged_window_inside_one_declaration_names_it_once() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(
        root.join("one.rs"),
        "fn alpha() {\n    let a = ZETA;\n    let b = ZETA;\n}\n",
    )
    .expect("fixture");
    let out = served(
        &root,
        json!({"path": root, "matchString": ["ZETA"], "contextLines": {"before": 1, "after": 1}}),
    );
    let row = &data(&out)["files"][0]["matches"][0];
    assert!(row["matchedLines"].is_array(), "{out}");
    assert!(row["enclosing"].is_u64(), "{out}");
}

/// A count view over two terms states each file's count per term on its
/// first page, as on any other.
#[test]
fn a_two_term_count_view_states_term_counts_on_its_first_page() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("a.txt"), "alpha beta\nalpha\n").expect("fixture");
    fs::write(root.join("b.txt"), "beta beta\n").expect("fixture");
    // The second pair holds a term no file holds, which counts zero.
    for (view, terms) in [
        ("countMatches", json!(["alpha", "beta"])),
        ("countLines", json!(["alpha", "beta"])),
        ("countMatches", json!(["beta", "zzq_absent\\b"])),
    ] {
        let out = served(
            &root,
            json!({"path": root, "matchString": terms, "view": view}),
        );
        let files = crate::test_support::flat_files(&data(&out)["files"]);
        assert!(!files.is_empty(), "{view}: {out}");
        for file in &files {
            let counts = file["termCounts"]
                .as_array()
                .unwrap_or_else(|| panic!("{view}: each file states its term counts: {out}"));
            assert_eq!(counts.len(), 2, "{view}: {out}");
        }
        assert_eq!(
            data(&out)["terms"],
            terms,
            "{view}: the counts' terms, in order: {out}"
        );
    }
    // One count needs no legend, and hits show their own terms.
    for (view, terms) in [
        ("countMatches", json!(["alpha"])),
        ("files", json!(["alpha", "beta"])),
    ] {
        let out = served(
            &root,
            json!({"path": root, "matchString": terms, "view": view}),
        );
        assert!(data(&out).get("terms").is_none(), "{view}: {out}");
    }
}

/// A later page's counts are read as page 1's are: it names their terms too,
/// though it leaves the scope's totals to page 1.
#[test]
fn every_page_of_a_term_count_names_the_terms() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    let (policy, security) = policy_for(&root);
    for file in 0..60 {
        let name = format!("a_file_with_a_long_name_{file:02}.txt");
        fs::write(root.join(name), "alpha beta\n").expect("fixture");
    }
    let asked = json!({"path": root, "matchString": ["alpha", "beta"], "view": "countMatches"});
    let page = |query: Value| {
        search_in(&ls_query(query, None), &policy, &security, Some(1_000))
            .expect("page")
            .to_row()
            .expect("row")
    };
    let first = page(asked.clone());
    // The next page as the runtime asks it: the caller's query at that place.
    let mut second = first["next"]["nextPage"]["input"]["queries"][0].clone();
    for field in ["matchString", "regexEngine", "caseMode"] {
        second[field] = asked[field].clone();
    }
    let second = page(second);
    assert_ne!(first["files"], second["files"]);
    for row in [first, second] {
        assert_eq!(row["terms"], asked["matchString"], "{row}");
    }
}

/// Two literal terms that overlap in a line each count their own matches, as
/// `rg -o -F` per term counts them: the term found only inside the other's
/// match counts too.
#[test]
fn overlapping_literal_terms_count_as_each_alone_counts() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(
        root.join("a.rs"),
        "m.insert(\"snapshot\".into(), v);\nm.insert(\"snapshot\", w);\n",
    )
    .expect("fixture");
    let out = served(
        &root,
        json!({"path": root, "matchString": ["\"snapshot\".into()", "insert(\"snapshot\""], "view": "countMatches"}),
    );
    let files = crate::test_support::flat_files(&data(&out)["files"]);
    assert_eq!(files.len(), 1, "{out}");
    assert_eq!(files[0]["termCounts"], json!([1, 2]), "{out}");
}

/// Every page of a walk from `fields`, each as its row, following its
/// `next.nextPage`; the last one also as served.
fn walk(root: &std::path::Path, fields: Value, window: Option<usize>) -> (Vec<Value>, Value) {
    let (policy, security) = policy_for(root);
    let mut query = fields;
    let mut rows = Vec::new();
    loop {
        let result = search_in(&ls_query(query, None), &policy, &security, window).expect("page");
        let row = result.to_row().expect("row");
        let next = row["next"]["nextPage"]["input"]["queries"][0].clone();
        rows.push(row);
        if next.is_null() {
            return (rows, stage(&result));
        }
        assert!(rows.len() < 50, "the walk ends");
        query = next;
    }
}

/// A walk over several pages states the search's totals on its last page
/// (what the walk counted), the same as one page that holds the whole walk
/// states, whether its pages end between files or inside one; the pages
/// before it state the files walked so far, and its first offers the count
/// of the whole scope as a call, whose totals are the same.
#[test]
fn a_walk_states_files_walked_so_far_and_its_totals_on_its_last_page() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    // Three files without a hit walk first; then twelve with two hit lines
    // and three occurrences each.
    for file in 0..3 {
        fs::write(root.join(format!("e{file:02}.txt")), "nothing\n").expect("fixture");
    }
    for file in 0..12 {
        fs::write(
            root.join(format!("f{file:02}.txt")),
            "needle needle\nother\nneedle\n",
        )
        .expect("fixture");
    }
    let start = json!({"path": root, "matchString": ["needle"]});
    let (whole, _) = walk(&root, start.clone(), None);
    assert_eq!(whole.len(), 1, "one page holds the walk: {whole:?}");
    let totals = |row: &Value| {
        (
            row["matchCount"].clone(),
            row.get("matchedLineCount").cloned(),
            row["matchedFiles"].clone(),
            row["filesScanned"].clone(),
        )
    };
    assert_eq!(
        totals(&whole[0]),
        (json!(36), Some(json!(24)), json!(12), json!(15)),
        "{}",
        whole[0]
    );
    for window in [300, 400, 500] {
        let (pages, last) = walk(&root, start.clone(), Some(window));
        assert!(pages.len() > 2, "window {window}: {pages:?}");
        assert!(
            pages[0].get("matchCount").is_none(),
            "window {window}: {}",
            pages[0]
        );
        let count = pages[0]["related"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(
                pages[0]["next"]
                    .as_object()
                    .into_iter()
                    .flat_map(|calls| calls.values()),
            )
            .map(|call| call["input"]["queries"][0].clone())
            .find(|query| query["view"] == "countMatches")
            .expect("page 1 offers the whole-scope count");
        let (policy, security) = policy_for(&root);
        let counted = search_in(&ls_query(count, None), &policy, &security, None)
            .expect("count")
            .to_row()
            .expect("row");
        assert_eq!(
            (
                counted["matchCount"].clone(),
                counted["matchedFiles"].clone()
            ),
            (
                whole[0]["matchCount"].clone(),
                whole[0]["matchedFiles"].clone()
            ),
            "window {window}: the offered count states the scope's totals: {counted}"
        );
        let mut walked = 0;
        for page in &pages[..pages.len() - 1] {
            let scanned = page["filesScanned"].as_u64().expect("filesScanned");
            assert!(
                scanned >= walked,
                "window {window}: files walked so far: {pages:?}"
            );
            walked = scanned;
            assert!(page.get("matchCount").is_none(), "window {window}: {page}");
        }
        assert_eq!(
            totals(&data(&last).clone()),
            totals(&whole[0]),
            "window {window}: the last page states the walk's totals: {last}"
        );
    }
}

/// A search in any order but traversal, and every count view, reads its
/// whole scope before page 1: page 1 states the scope's totals and coverage
/// as one page holding the whole answer states them, and each later page
/// states only its own rows, which every page together lists once.
#[test]
fn a_sorted_or_count_search_states_its_scope_facts_on_page_one_only() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    for file in 0..3 {
        fs::write(root.join(format!("e{file:02}.txt")), "nothing\n").expect("fixture");
    }
    for file in 0..12 {
        fs::write(
            root.join(format!("f{file:02}.txt")),
            "needle needle\nother\nneedle\n",
        )
        .expect("fixture");
    }
    // A masked secret and a test file the scope leaves out: coverage facts
    // of the whole scope.
    fs::write(
        root.join("k.txt"),
        "needle\ntoken: ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    )
    .expect("fixture");
    fs::create_dir_all(root.join("tests")).expect("fixture dir");
    fs::write(root.join("tests/t.txt"), "needle\n").expect("fixture");
    settle();
    let stated = |row: &Value| {
        crate::local_search::types::SCOPE_FACTS
            .iter()
            .filter_map(|name| Some((*name, row.get(*name)?.clone())))
            .collect::<Vec<_>>()
    };
    // Each hit line under its file, or each file entry of a list or count
    // view, in page order.
    let rows = |pages: &[Value]| {
        pages
            .iter()
            .flat_map(|page| crate::test_support::flat_files(&page["files"]))
            .flat_map(|file| match file["matches"].as_array() {
                Some(matches) => matches
                    .iter()
                    .map(|hit| json!([file["path"], hit["line"]]))
                    .collect(),
                None => vec![file],
            })
            .collect::<Vec<_>>()
    };
    for order in [
        json!({"view": "countMatches"}),
        json!({"view": "countLines"}),
        json!({"view": "files", "sort": {"by": "path", "order": "desc"}}),
        json!({"sort": {"by": "path"}}),
    ] {
        let mut fields = json!({"path": root, "matchString": ["needle"], "testCode": "exclude"});
        for (key, value) in order.as_object().expect("order") {
            fields[key] = value.clone();
        }
        let (whole, _) = walk(&root, fields.clone(), None);
        assert_eq!(whole.len(), 1, "{order}: one page holds it: {whole:?}");
        for name in ["filesScanned", "maskedSpans", "testCodeExcluded"] {
            assert!(
                whole[0].get(name).is_some(),
                "{order}: {name}: {}",
                whole[0]
            );
        }
        // The smallest window: one row or file entry a page.
        let (pages, _) = walk(&root, fields, Some(1));
        assert!(pages.len() > 2, "{order}: {pages:?}");
        assert_eq!(
            stated(&pages[0]),
            stated(&whole[0]),
            "{order}: page 1 states the scope's facts: {}",
            pages[0]
        );
        for page in &pages[1..] {
            assert_eq!(stated(page), [], "{order}: a later page: {page}");
        }
        assert_eq!(rows(&pages), rows(&whole), "{order}: every row once");
    }
}

/// A finished walk lists what it skipped with no `sampled` key: absent
/// means every skipped path is listed.
#[test]
fn a_finished_walk_writes_no_sampled_key() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join(".gitignore"), "build/\n").expect("fixture");
    fs::create_dir_all(root.join(".git")).expect("git dir");
    fs::create_dir_all(root.join("build")).expect("dir");
    fs::write(root.join("build/out.txt"), "needle\n").expect("fixture");
    fs::write(root.join("a.txt"), "needle\n").expect("fixture");
    let (policy, security) = policy_for(&root);
    let searched = served(&root, json!({"path": root, "matchString": ["needle"]}));
    let listed = list_structure(
        json!({"operation": "tree", "path": root}),
        &policy,
        &security,
    );
    for out in [data(&searched).to_string(), listed] {
        assert!(out.contains("skippedPaths"), "{out}");
        assert!(!out.contains("sampled"), "{out}");
    }
}

/// The declaration rows a row's `declaration` names, in order.
fn declared(file: &Value, row: &Value) -> Vec<Value> {
    let listed = |index: &Value| {
        let index = usize::try_from(index.as_u64().expect("an index")).expect("index");
        let declaration = &file["declarations"][index];
        match declaration.as_str() {
            Some(text) => {
                octocode_runtime_base::response::symbol_outline::outline_row(text)
                    .expect("an outline line")
                    .1
            }
            None => declaration.clone(),
        }
    };
    match &row["declaration"] {
        Value::Array(indexes) => indexes.iter().map(listed).collect(),
        // A hit on the line its declaration opens on leaves `declares` out:
        // the declaration row stating that line is the one it declares.
        Value::Null => file["declarations"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, _)| listed(&Value::from(index)))
            .filter(|declaration| declaration["line"] == row["line"])
            .collect(),
        index => vec![listed(index)],
    }
}

/// A function holding two local bindings, a top-level constant and a class
/// with a method.
const DECLARING_TS: &str = "export function outer(a: number) {\n  const inner = a + 1;\n  let other = inner;\n  return other;\n}\nexport const top = 1;\nclass Box {\n  run() { return 1; }\n}\n";

/// P5: a hit on a declared name names that declaration by index, and its
/// row states where it ends, so the read after it needs no guessed range.
/// `enclosing` stays the declaration around the hit. The outline is the one
/// source: a hit it does not list (a local binding, a file of a language
/// with no outline) carries no `declaration`.
#[test]
fn a_declaring_hit_names_its_own_declaration_and_where_it_ends() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("a.ts"), DECLARING_TS).expect("fixture");
    fs::write(root.join("b.txt"), "function plain() {\n}\nlet y = 2\n").expect("fixture");
    let out = served(
        &root,
        json!({
            "path": root,
            "matchString": ["outer", "inner", "run", "plain", "y"],
            "wholeWord": true
        }),
    );
    let files = data(&out)["files"].as_array().expect("files");
    let file = |name: &str| {
        files
            .iter()
            .find(|file| {
                file["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with(name))
            })
            .unwrap_or_else(|| panic!("{name}: {out}"))
    };
    let source = file("a.ts");
    let row = |line: u64| {
        source["matches"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["line"] == line)
            .unwrap_or_else(|| panic!("line {line}: {out}"))
    };
    let spans = |row: &Value| {
        declared(source, row)
            .iter()
            .map(|d| {
                (
                    d["symbolName"].as_str().expect("name").to_owned(),
                    d["line"].as_u64().expect("line"),
                    d["endLine"]
                        .as_u64()
                        .unwrap_or_else(|| d["line"].as_u64().expect("line")),
                )
            })
            .collect::<Vec<_>>()
    };
    // The function's name line: its own declaration and its last line.
    assert_eq!(spans(row(1)), [("outer".to_owned(), 1, 5)], "{out}");
    assert!(row(1).get("enclosing").is_none(), "{out}");
    // A method: its own declaration, inside its class.
    assert_eq!(spans(row(8)), [("run".to_owned(), 8, 8)], "{out}");
    assert_eq!(owners(source, row(8)), ["Box"], "{out}");
    // A local binding the outline does not list declares nothing here; a
    // use is no declaration either.
    assert!(row(2).get("declaration").is_none(), "{out}");
    assert_eq!(owners(source, row(2)), ["outer"], "{out}");
    assert!(row(3).get("declaration").is_none(), "{out}");
    // A file without an outline: no declaration to point at.
    let text = file("b.txt");
    assert!(text.get("declarations").is_none(), "{out}");
    for row in text["matches"].as_array().expect("rows") {
        assert!(row.get("declaration").is_none(), "{out}");
    }
}

/// A merged window holding several declaring hits names each one's
/// declaration, in hit order; each declaration's name line is its hit line.
#[test]
fn a_merged_window_names_every_declaration_its_hits_declare() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("two.rs"), THREE_FNS).expect("fixture");
    let out = served(
        &root,
        json!({
            "path": root,
            "matchString": ["alpha", "beta", "gamma"],
            "contextLines": {"before": 3, "after": 3}
        }),
    );
    let file = &data(&out)["files"][0];
    let rows = file["matches"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "one merged window: {out}");
    let lines = rows[0]["matchedLines"].as_array().expect("merged lines");
    let named = declared(file, &rows[0]);
    assert_eq!(
        named.iter().map(|d| d["line"].clone()).collect::<Vec<_>>(),
        *lines,
        "{out}"
    );
    assert_eq!(
        named
            .iter()
            .map(|d| d["symbolName"].as_str())
            .collect::<Vec<_>>(),
        [Some("alpha"), Some("beta"), Some("gamma")],
        "{out}"
    );
}

/// Every declaration entry states its span and kind; it leaves its name out
/// only when a hit opens it on its own line and that line tells the name,
/// so kind, name and span rebuild from the entry and the hit row
/// ([`named_entries`] panics otherwise). A decorator hit on the line above
/// a declaration, or a hit inside one, leaves its entry named.
#[test]
fn a_nameless_entry_rebuilds_its_kind_name_and_span_from_its_hit_line() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(
        root.join("lib.rs"),
        "pub fn alpha_beta() {\n    let x = 1;\n}\n\npub struct Pass {\n    pub field: u8,\n}\n",
    )
    .expect("fixture");
    fs::write(
        root.join("app.py"),
        "@route\ndef handler(event):\n    return event\n\n\nclass Shape:\n    @property\n    def area(self):\n        return 1\n",
    )
    .expect("fixture");
    let entries = |reply: &Value| {
        data(reply)["files"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|file| {
                let path = file["path"].as_str().expect("path").to_owned();
                file["declarations"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |entry| format!("{path} {}", entry.as_str().expect("an entry")))
            })
            .collect::<Vec<_>>()
    };
    let published = served_published(
        &root,
        json!({"path": root, "matchString": ["fn alpha_beta", "struct Pass", "@route", "@property"]}),
    );
    let raw = entries(&published);
    let named = entries(&named_entries(&root, &published));
    // A self-declared hit's line tells the name: the entry is span and kind.
    assert!(
        raw.contains(&"lib.rs 1-3:function".to_owned()),
        "{published}"
    );
    assert!(
        named.contains(&"lib.rs 1-3:function alpha_beta".to_owned()),
        "{named:?}"
    );
    assert!(
        named.contains(&"lib.rs 5-7:struct Pass".to_owned()),
        "{named:?}"
    );
    // The decorated function and method: their hits sit above or inside
    // them, so their entries keep their names.
    for entry in ["app.py 2-3:function handler", "app.py 8-9:method area"] {
        assert!(raw.contains(&entry.to_owned()), "{entry}: {published}");
    }
    // Rebuilding only fills names in: each raw entry is its named entry or
    // that entry less " <name>".
    assert_eq!(raw.len(), named.len(), "{published}");
    for (raw, named) in raw.iter().zip(&named) {
        assert!(
            raw == named
                || named
                    .strip_prefix(raw.as_str())
                    .is_some_and(|name| name.starts_with(' ')),
            "{raw} -> {named}"
        );
    }
}

/// A hit on a line that opens several declarations says which one it
/// declares, by index and name: declarators, destructured names, members of
/// a one-line body, functions side by side; also on each window of a line
/// too long to show whole, where a row that only calls something claims none.
#[test]
fn a_hit_on_a_line_of_several_declarations_names_the_one_it_declares() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(
        root.join("a.ts"),
        "export const alpha = 1, beta = 2;\nconst [state, setState] = useState(0);\nfunction one() {} function two() { one(); }\nexport const alone = 1;\n",
    )
    .expect("fixture");
    let filler = "x".repeat(9_000);
    fs::write(
        root.join("min.js"),
        format!("function gamma(){{return \"{filler}\"}}function delta(){{return NEEDLE()}}\n"),
    )
    .expect("fixture");
    let file = |name: &str, pattern: Value| {
        let published = served_published(
            &root,
            json!({"path": root, "matchString": pattern, "include": [name]}),
        );
        data(&published)["files"][0].clone()
    };
    for (word, entry, line) in [
        ("alpha", "1:constant alpha", 1),
        ("beta", "1:constant beta", 1),
        ("setState", "2:constant setState", 2),
        ("two", "3:function two", 3),
    ] {
        let found = file("a.ts", json!([word]));
        assert_eq!(found["declarations"], json!([entry]), "{found}");
        let row = found["matches"][0].as_str().expect("a hit string");
        assert!(
            row.starts_with(&format!("{line}:")) && row.ends_with(" (declares 0)"),
            "{found}"
        );
    }
    // Alone on its line: the line names it.
    let found = file("a.ts", json!(["alone"]));
    assert_eq!(found["declarations"], json!(["4:constant"]), "{found}");
    assert_eq!(
        found["matches"],
        json!(["4:export const alone = 1;"]),
        "{found}"
    );
    let found = file("min.js", json!(["gamma", "NEEDLE"]));
    assert_eq!(
        found["declarations"],
        json!(["1:function gamma", "1:function delta"]),
        "{found}"
    );
    let rows = found["matches"].as_array().expect("rows");
    assert!(
        rows.len() == 2
            && rows[0]
                .as_str()
                .is_some_and(|row| row.contains(" (declares 0, col "))
            && rows[1]
                .as_str()
                .is_some_and(|row| row.contains(" (in 1, col ")),
        "{found}"
    );
}

/// A row split over reply parts names its declarations as the whole row
/// does: an entry a hit of a later part names by index keeps its name on the
/// part that lists it.
#[test]
fn a_split_row_keeps_the_name_a_later_part_refers_to() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    let calls = (0..60)
        .map(|at| format!("    needle_call_{at}(\"a line long enough to fill a part\");\n"))
        .collect::<String>();
    fs::write(
        root.join("a.rs"),
        format!("fn needle_holder() {{\n{calls}}}\nfn needle_alone() {{}}\n"),
    )
    .expect("fixture");
    let (policy, security) = policy_for(&root);
    let query = ls_query(json!({"path": root, "matchString": ["needle_"]}), None);
    let result = search_in(&query, &policy, &security, None).expect("search");
    let part = octocode_runtime_base::test_support::staged_response_at(
        ToolId::LocalSearch,
        vec![result.to_row().expect("row")],
        1_200,
    );
    let row = &part["results"][0];
    assert_eq!(row["rowPart"]["part"], 1, "{part}");
    let file = &row["data"]["files"][0];
    assert_eq!(
        file["declarations"],
        json!(["1-62:function needle_holder", "63:function"]),
        "{part}"
    );
    let rows = file["matches"].as_array().expect("rows").len();
    assert!(
        (1..61).contains(&rows),
        "the later hits are on later parts: {part}"
    );
}

/// Every page alone answers "which function is this hit in": wherever a
/// page boundary falls, the declaration an `in N` (or `declares N`) names
/// states its name on that page, also when the hit that opens it is on an
/// earlier page; and every page rebuilds its nameless entries from its own
/// hits ([`named_entries`] panics otherwise).
#[test]
fn every_page_alone_resolves_each_index_to_a_name() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    // Functions of one hit (their own line) and of many hits inside, so a
    // page ends between a function's line and its later hits.
    let mut source = String::new();
    for at in 0..12 {
        source.push_str(&format!("fn needle_holder_{at}() {{\n"));
        for line in 0..(at % 3) * 9 {
            source.push_str(&format!("    needle_call_{at}_{line}();\n"));
        }
        source.push_str("}\n");
    }
    fs::write(root.join("holders.rs"), &source).expect("fixture");
    let (policy, security) = policy_for(&root);
    let (mut opened_earlier, mut nameless, mut seen) = (0, 0, 0);
    let mut query = ls_query(json!({"path": root, "matchString": ["needle_"]}), None);
    loop {
        let result = search_in(&query, &policy, &security, Some(900)).expect("search");
        // The page's rows as the response stage states them (its calls stay
        // the tool's own, not cursors, so the walk can follow them).
        let mut row = result
            .to_row()
            .expect("row")
            .as_object()
            .expect("a row")
            .clone();
        octocode_runtime_base::response::hoist::apply_on(ToolId::LocalSearch, &mut row);
        let published = json!({"results": [{"index": 0, "data": row}]});
        named_entries(&root, &published);
        for file in data(&published)["files"].as_array().expect("files") {
            let entries = file["declarations"].as_array().expect("declarations");
            let outline = |at: usize| {
                octocode_runtime_base::response::symbol_outline::outline_row(
                    entries[at].as_str().expect("an entry"),
                )
                .expect("an outline line")
                .1
            };
            let rows = crate::test_support::hit_objects(&json!({"matches": file["matches"]}));
            let rows = rows["matches"].as_array().expect("rows");
            seen += rows.len();
            nameless += (0..entries.len())
                .filter(|at| outline(*at)["symbolName"] == "")
                .count();
            for row in rows {
                for index in ["enclosing", "declaration"].map(|key| &row[key]) {
                    let Some(at) = index.as_u64() else { continue };
                    let entry = outline(usize::try_from(at).expect("index"));
                    assert_ne!(entry["symbolName"], "", "{row} on {published}");
                    opened_earlier +=
                        usize::from(!rows.iter().any(|other| other["line"] == entry["line"]));
                }
            }
        }
        match crate::test_support::next_page(&result) {
            Some(next) => query = next,
            None => break,
        }
    }
    assert_eq!(seen, source.matches("needle_").count(), "every hit once");
    assert!(opened_earlier > 0, "a page must go on inside a function");
    assert!(
        nameless > 0,
        "a one-hit function leaves its name to its hit"
    );
}

/// A declaration search's hit starts at the head's first word: it still
/// names the declaration the head declares.
#[test]
fn a_declaration_search_names_the_declaration_it_found() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("two.rs"), THREE_FNS).expect("fixture");
    let out = served(&root, json!({"path": root, "matchString": ["fn beta"]}));
    let file = &data(&out)["files"][0];
    let rows = file["matches"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{out}");
    let named = declared(file, &rows[0]);
    assert_eq!(named.len(), 1, "{out}");
    assert_eq!(named[0]["symbolName"], "beta", "{out}");
    assert_eq!(named[0]["line"], rows[0]["line"], "{out}");
    assert_eq!(named[0]["endLine"], 8, "{out}");
}

/// Whatever pattern found a declaration's head, a hit whose match covers
/// the name names the declaration the one-literal search names, with the
/// same extent: a regex, one term of several, a case-insensitive pattern,
/// PCRE2, the head up to its brace, part of the name, with context lines.
/// A hit on the head before the name (the keyword alone) declares it too.
#[test]
fn any_hit_covering_a_declarations_name_states_its_extent() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("two.rs"), THREE_FNS).expect("fixture");
    // (name, name line, last line) of each declaration the rows declare.
    let named = |fields: Value| {
        let mut query = fields;
        query["path"] = json!(root);
        let out = served(&root, query);
        let file = &data(&out)["files"][0];
        file["matches"]
            .as_array()
            .unwrap_or_else(|| panic!("rows: {out}"))
            .iter()
            .flat_map(|row| declared(file, row))
            .map(|d| {
                (
                    d["symbolName"].as_str().expect("name").to_owned(),
                    d["line"].as_u64().expect("line"),
                    d["endLine"].as_u64().expect("last line"),
                )
            })
            .collect::<Vec<_>>()
    };
    let literal = named(json!({"matchString": ["fn beta"]}));
    assert_eq!(literal.len(), 1, "{literal:?}");
    for fields in [
        json!({"matchString": ["fn\\s+beta"], "regexEngine": "rust"}),
        json!({"matchString": ["^fn beta\\b"], "regexEngine": "pcre2"}),
        json!({"matchString": ["FN BETA"], "caseMode": "insensitive"}),
        json!({"matchString": ["fn beta() {"]}),
        json!({"matchString": ["fn bet"]}),
        json!({"matchString": ["fn beta"], "contextLines": {"before": 0, "after": 1}}),
    ] {
        assert_eq!(named(fields.clone()), literal, "{fields}");
    }
    // Each term of a multi-term search names its own declaration.
    let both = named(json!({"matchString": ["fn alpha() {", "fn beta"]}));
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(both[1], literal[0], "{both:?}");
    // The keyword alone heads each declaration on its line: it declares it.
    let keyword = named(json!({"matchString": ["fn"], "wholeWord": true}));
    assert!(keyword.contains(&literal[0]), "{keyword:?}");
    assert_eq!(
        keyword.len(),
        THREE_FNS.matches("fn ").count(),
        "{keyword:?}"
    );
}

/// A guide whose sections nest: hits in an intro, a section, a subsection,
/// a fenced block and on a heading line.
const GUIDE_MD: &str = "# Guide\n\nIntro needle.\n\n## Setup\n\nRun needle.\n\n### Keys\n\nA needle key.\n\n```sh\n# needle in a fence\n```\n\n## Usage needle\n\nCall it.\n";

/// A Markdown hit names one section, the innermost holding it, by the
/// range the shared sections function gives (the range a `block:true` read
/// of that heading returns): a hit in the text as `enclosing`, a hit on a
/// heading line as the `declaration` that heading opens. The file lists
/// only the sections its rows name, never the sections around them.
#[test]
fn a_markdown_hit_names_its_innermost_section_alone() {
    use octocode_tools_shared::source_view::sections::{innermost, sections};
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("GUIDE.md"), GUIDE_MD).expect("fixture");
    let shared = sections(GUIDE_MD, "GUIDE.md").expect("markdown sections");
    assert!(shared.iter().any(|section| section.level > 2), "nested");
    let out = served(&root, json!({"path": root, "matchString": ["needle"]}));
    let file = &data(&out)["files"][0];
    let listed = |index: &Value| {
        let index = usize::try_from(index.as_u64().expect("one index")).expect("index");
        let entry = &file["declarations"][index];
        let row = match entry.as_str() {
            Some(text) => {
                octocode_runtime_base::response::symbol_outline::outline_row(text)
                    .expect("an outline line")
                    .1
            }
            None => entry.clone(),
        };
        (
            row["kind"].as_str().expect("kind").to_owned(),
            row["symbolName"].as_str().expect("name").to_owned(),
            row["line"].as_u64().expect("line"),
            row["endLine"]
                .as_u64()
                .or(row["line"].as_u64())
                .expect("end"),
        )
    };
    let rows = file["matches"].as_array().expect("rows");
    let hit_lines = GUIDE_MD
        .lines()
        .zip(1u64..)
        .filter(|(text, _)| text.contains("needle"))
        .map(|(_, line)| line)
        .collect::<Vec<_>>();
    assert_eq!(
        rows.iter()
            .map(|row| row["line"].as_u64().expect("line"))
            .collect::<Vec<_>>(),
        hit_lines,
        "{out}"
    );
    let mut named = std::collections::BTreeSet::new();
    for row in rows {
        let line = usize::try_from(row["line"].as_u64().expect("line")).expect("line");
        let section = innermost(&shared, line).expect("a section holds every hit");
        // A heading hit declares its section; any other hit sits in one.
        let (field, other) = if section.line == line {
            ("declaration", "enclosing")
        } else {
            ("enclosing", "declaration")
        };
        assert!(row.get(other).is_none(), "line {line}: {out}");
        // A heading hit is on its section's own line: the section row states
        // that line, so the hit leaves its `declares` index out.
        let index = match row.get(field) {
            Some(index) => index.clone(),
            None if field == "declaration" => Value::from(
                (0..file["declarations"].as_array().map_or(0, Vec::len))
                    .find(|at| listed(&Value::from(*at)).2 == line as u64)
                    .expect("a section opening on the heading's line"),
            ),
            None => panic!("line {line}: {out}"),
        };
        let (kind, name, first, last) = listed(&index);
        assert_eq!(kind, "section", "line {line}: {out}");
        assert_eq!(
            (name.as_str(), first, last),
            (
                section.name.as_str(),
                section.line as u64,
                section.end as u64
            ),
            "line {line}: {out}"
        );
        named.insert(first);
    }
    assert!(named.len() > 1, "hits in several sections: {out}");
    assert_eq!(
        file["declarations"].as_array().expect("declarations").len(),
        named.len(),
        "only the sections the rows name: {out}"
    );
}

/// The files view states how many files hold a hit, though its rows list
/// them: rows group by directory, so the count a claim cites is
/// `matchedFiles`, never a tally of the rows.
#[test]
fn the_files_view_states_how_many_files_hold_a_hit() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::create_dir_all(root.join("sub")).expect("fixture");
    for file in ["a.txt", "b.txt", "sub/c.txt"] {
        fs::write(root.join(file), "needle\n").expect("fixture");
    }
    fs::write(root.join("miss.txt"), "nothing\n").expect("fixture");
    let row = &served(
        &root,
        json!({"path": root, "matchString": ["needle"], "view": "files"}),
    )["results"][0]["data"];
    assert_eq!(row["matchedFiles"], 3, "{row}");
    assert_eq!(row["filesScanned"], 4, "{row}");
}

/// Under invertMatch a counted line holds no term, so a count view states
/// no per-term counts.
#[test]
fn an_inverted_count_states_no_term_counts() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("a.txt"), "alpha\nbeta\ngamma\n").expect("fixture");
    let (policy, security) = policy_for(&root);
    let row = search_in(
        &ls_query(
            json!({"path": root, "matchString": ["alpha", "beta"], "view": "countLines", "invertMatch": true}),
            None,
        ),
        &policy,
        &security,
        None,
    )
    .expect("count")
    .to_row()
    .expect("row");
    let files = crate::test_support::flat_files(&row["files"]);
    assert!(!files.is_empty(), "{row}");
    assert!(
        files.iter().all(|file| file.get("termCounts").is_none()),
        "{row}"
    );
}

/// `-c` counts as ripgrep counts it: lines, except under `-U` with a
/// pattern that can match a line break, where `rg -c` is `--count-matches`
/// (`rg --help`, `-c/--count`). Such a count states each file's matches and
/// the row's matchCount exactly as the count-matches view does; a pattern
/// that cannot cross a line, and an inverted count, count lines.
#[test]
fn a_multiline_count_of_a_pattern_that_can_cross_lines_counts_matches_as_rg_does() {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("real root");
    fs::write(root.join("c.txt"), "pub pub\nx\npub\nab\ncd\n").expect("fixture");
    fs::write(
        root.join("d.txt"),
        "struct A {\n    pub a: u8,\n}\nstruct B { pub b: u8 }\n",
    )
    .expect("fixture");
    // The command as an agent writes it, decoded as every request is.
    let counted = |flags: &str, pattern: &str| {
        let command = format!("rg {flags} '{pattern}'");
        let mut fields = octocode_runtime_base::contracts::rg_command::decode(&command)
            .unwrap_or_else(|error| panic!("{command}: {error}"));
        fields.insert("path".to_owned(), json!(root));
        let (policy, security) = policy_for(&root);
        let row = search_in(
            &ls_query(Value::Object(fields), None),
            &policy,
            &security,
            None,
        )
        .expect("search")
        .to_row()
        .expect("row");
        (
            row["files"].clone(),
            row["matchCount"].clone(),
            row["matchedLineCount"].clone(),
        )
    };
    for pattern in [
        r"pub\s",
        r"b\nc",
        "[^x]",
        "(?s)pub.",
        r"struct\s+\w+\s*\{\s*pub",
    ] {
        let counts = counted("-U -c", pattern);
        assert_eq!(
            counts,
            counted("-U --count-matches", pattern),
            "-U -c {pattern} counts matches"
        );
        assert!(counts.1.is_u64(), "-U -c {pattern} states matchCount");
    }
    for pattern in ["pub", r"\w+"] {
        let counts = counted("-U -c", pattern);
        assert_eq!(
            counts,
            counted("-c", pattern),
            "-U -c {pattern} counts lines"
        );
        assert!(counts.1.is_null(), "-U -c {pattern} states no matchCount");
    }
    assert!(
        counted("-U -v -c", r"pub\s").1.is_null(),
        "-U -v -c counts lines"
    );
}
