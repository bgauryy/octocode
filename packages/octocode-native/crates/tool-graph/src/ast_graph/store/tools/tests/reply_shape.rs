//! What a graphQuery row states once: a file and a symbol named by the row's
//! `id`, an edge's kind and its detail apart, a count of sites by its count
//! name, a site by its UTF-16 column, a cycle with the import line of each
//! edge, and no request echo the caller already holds.
use super::*;

/// Three files: `a.ts` and `b.ts` import each other (a module-load cycle),
/// `main.ts` imports `a.ts`; `run` calls `helper`, `Box.open` and the `Box`
/// constructor on a line that spells a two-byte character before them.
fn app() -> Fixture {
    let dir = Fixture::new();
    dir.write(
        "app/a.ts",
        "import { b } from './b';\nexport class Box { open() { return b(); } }\nexport function helper() { return 2; }\nexport function run() { const é = 1; return helper() + new Box().open() + é; }\n",
    );
    dir.write(
        "app/b.ts",
        "import { run } from './a';\nexport function b() { return 1; }\nexport function c() { return run(); }\n",
    );
    dir.write("app/main.ts", "import { run } from './a';\nrun();\n");
    dir
}

fn built(dir: &Fixture) -> Value {
    call(&dir.0, ToolId::GraphBuild, json!({"path": "app"}))
}

fn query(dir: &Fixture, row: Value) -> Value {
    call(&dir.0, ToolId::GraphQuery, row)
}

/// Every node object an answer states: its rows, target, node, candidates
/// and path hops.
fn nodes(data: &Value) -> Vec<&serde_json::Map<String, Value>> {
    ["rows", "candidates", "hops", "path"]
        .iter()
        .flat_map(|key| data[key].as_array().into_iter().flatten())
        .chain(["target", "node"].iter().map(|key| &data[*key]))
        .filter_map(Value::as_object)
        .collect()
}

/// The line `line` (one-based) of a fixture file.
fn line_of(dir: &Fixture, path: &str, line: u64) -> String {
    let text = std::fs::read_to_string(dir.0.join(path)).expect("fixture file");
    text.lines()
        .nth(usize::try_from(line - 1).expect("line"))
        .expect("line in file")
        .to_owned()
}

/// `text` from the one-based UTF-16 `column`, to the exclusive `end` when given.
fn utf16_slice(text: &str, column: u64, end: Option<u64>) -> String {
    let units = text.encode_utf16().collect::<Vec<_>>();
    let from = usize::try_from(column - 1).expect("column");
    let to = end.map_or(units.len(), |end| usize::try_from(end - 1).expect("end"));
    String::from_utf16(&units[from..to]).expect("whole characters")
}

/// A symbol node's `id` is `path#name` (a member `path#Parent.name`): a node
/// with that `id` states neither its file nor its name again.
#[test]
fn a_node_names_its_file_and_symbol_once_in_its_id() {
    let dir = app();
    built(&dir);
    let mut checked = 0;
    for row in [
        json!({"operation":"find","path":"app","target":"open"}),
        json!({"operation":"symbols","path":"app","target":"app/a.ts"}),
        json!({"operation":"callers","path":"app","target":"app/a.ts#helper"}),
        json!({"operation":"callees","path":"app","target":"app/a.ts#run"}),
        json!({"operation":"node","path":"app","target":"app/a.ts#Box.open"}),
    ] {
        let data = query(&dir, row.clone());
        for node in nodes(&data) {
            let Some((file, qualified)) = node
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| id.split_once('#'))
            else {
                continue;
            };
            assert!(dir.0.join(file).is_file(), "{row}: {data}");
            assert!(
                node.get("path").is_none(),
                "{row}: path beside its id: {data}"
            );
            let name = qualified.rsplit('.').next().unwrap_or(qualified);
            assert!(
                node.get("symbolName").is_none_or(|stated| stated != name),
                "{row}: symbolName beside its id: {data}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 5, "{checked} symbol nodes checked");
}

/// The `path` operation lists its hops under `hops` (a path is a file on
/// every other row); their count states the length.
#[test]
fn the_path_operation_lists_its_hops_without_a_length() {
    let dir = app();
    built(&dir);
    let data = query(
        &dir,
        json!({"operation":"path","path":"app","target":"app/main.ts","to":"app/b.ts"}),
    );
    assert_eq!(data["found"], true, "{data}");
    let hops = data["hops"].as_array().expect("hops");
    assert!(hops.len() >= 2, "{data}");
    assert!(data.get("path").is_none(), "{data}");
    assert!(data.get("length").is_none(), "{data}");
    assert_eq!(hops[0]["id"], "app/main.ts", "{data}");
    assert_eq!(hops[hops.len() - 1]["id"], "app/b.ts", "{data}");
}

/// A cycle row cites each import of one ring through its members, in ring
/// order: each hop names its file and the line where it imports the next
/// hop's file (the last imports the first), so `to` is never repeated.
#[test]
fn a_cycle_row_cites_the_import_line_of_each_edge_of_its_ring() {
    let dir = app();
    built(&dir);
    let data = query(&dir, json!({"operation":"cycles","path":"app"}));
    let rows = data["rows"].as_array().expect("cycle rows");
    assert_eq!(rows.len(), 1, "{data}");
    for row in rows {
        let members = row["nodes"].as_array().expect("members");
        let ring = row["witness"].as_array().expect("witness ring");
        assert!(ring.len() >= 2, "{row}");
        for (at, hop) in ring.iter().enumerate() {
            assert!(hop.get("to").is_none(), "the next hop names it: {row}");
            let from = hop["from"].as_str().expect("from");
            let to = ring[(at + 1) % ring.len()]["from"].as_str().expect("next");
            assert!(
                members.contains(&json!(from)) && members.contains(&json!(to)),
                "{row}"
            );
            let line = hop["line"].as_u64().expect("import line");
            let stem = std::path::Path::new(to)
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("stem");
            let text = line_of(&dir, from, line);
            assert!(
                text.contains("import") && text.contains(&format!("./{stem}")),
                "{from}:{line} imports {to}: {text}"
            );
        }
    }
}

/// A site row places its site by line and one-based UTF-16 column, as every
/// tool does, never by byte offsets: the column points at the call itself
/// past a two-byte character, and the end column closes it.
#[test]
fn a_site_row_places_its_site_by_utf16_column() {
    let dir = app();
    built(&dir);
    let data = query(
        &dir,
        json!({"operation":"witnesses","path":"app","target":"app/a.ts#run"}),
    );
    let rows = data["rows"].as_array().expect("witness rows");
    assert!(rows.len() >= 3, "{data}");
    for row in rows {
        assert!(
            row.get("sourceRange").is_none(),
            "byte span on a lean row: {row}"
        );
        let line = row["line"].as_u64().expect("line");
        let column = row["column"].as_u64().expect("column");
        let end = row["endColumn"].as_u64().expect("endColumn");
        assert!(row.get("endLine").is_none_or(|end| end == line), "{row}");
        let text = line_of(&dir, "app/a.ts", line);
        let site = utf16_slice(&text, column, Some(end));
        let name = row["to"]
            .as_str()
            .and_then(|to| to.rsplit(['#', '.']).next())
            .expect("callee");
        assert!(
            (site.starts_with(name) || site.starts_with("new ")) && site.ends_with(')'),
            "{row}: {site:?} in {text:?}"
        );
    }
}

/// A count of an edge's sites is `siteCount`, the registry's count name;
/// `sites` names a position list on lspSearch.
#[test]
fn a_count_of_sites_is_named_site_count() {
    let dir = app();
    built(&dir);
    let mut counted = 0;
    for row in [
        json!({"operation":"callers","path":"app","target":"app/a.ts#helper"}),
        json!({"operation":"deps","path":"app","target":"app/main.ts"}),
        json!({"operation":"hubs","path":"app"}),
    ] {
        let data = query(&dir, row.clone());
        for found in data["rows"].as_array().expect("rows") {
            assert!(found.get("sites").is_none(), "{row}: {data}");
            assert!(
                found["siteCount"].as_u64().is_some_and(|count| count >= 1),
                "{row}: {data}"
            );
            counted += 1;
        }
    }
    assert!(counted >= 3, "{counted}");
}

/// Every row that names how it was reached states the edge kind in `edge`
/// and its detail (an import kind, a call resolution) in `via`: impact rows
/// too, and witnesses name the detail `via` as traversal rows do. A changed
/// file's own row (risk changed) states no edge.
#[test]
fn every_row_states_its_edge_kind_and_its_detail_apart() {
    let dir = app();
    built(&dir);
    let impact = query(
        &dir,
        json!({"operation":"impact","path":"app","target":"app/b.ts"}),
    );
    let rows = impact["rows"].as_array().expect("impact rows");
    assert!(rows.len() >= 3, "{impact}");
    for row in rows {
        assert!(
            row["via"].as_str().is_none_or(|via| !via.contains(':')),
            "{row}"
        );
        if row["risk"] == "changed" {
            assert!(
                row.get("via").is_none() && row.get("edge").is_none(),
                "{row}"
            );
        } else {
            assert_eq!(row["edge"], "imports", "{row}");
            assert_eq!(row["via"], "static-import", "{row}");
        }
    }
    let witnesses = query(
        &dir,
        json!({"operation":"witnesses","path":"app","target":"app/a.ts#run"}),
    );
    for row in witnesses["rows"].as_array().expect("witness rows") {
        assert!(row.get("detail").is_none(), "{row}");
        assert!(row["via"].is_string(), "{row}");
    }
}

/// A build of the path it was sent for does not restate it as `root`. A
/// query names the snapshot that answered (`graph.id`) whether or not the
/// request named it: a batch states that snapshot's facts once by it.
#[test]
fn a_build_does_not_echo_the_path_it_was_sent_for() {
    let dir = app();
    let build = built(&dir);
    assert!(build.get("root").is_none(), "{build}");
    let id = build["graph"].as_str().expect("graph id");
    for row in [
        json!({"operation":"stats","path":"app","graph":id}),
        json!({"operation":"stats","path":"app"}),
    ] {
        let data = query(&dir, row.clone());
        assert_eq!(data["graph"]["id"], id, "{row}: {data}");
    }
}

/// Witness and unresolved rows rest on what `coverage.basis` states: no
/// second field says it.
#[test]
fn site_rows_state_their_basis_once_in_coverage() {
    let dir = app();
    built(&dir);
    for operation in ["witnesses", "unresolved"] {
        let data = query(&dir, json!({"operation":operation,"path":"app"}));
        assert!(data["coverage"]["basis"].is_string(), "{data}");
        assert!(data.get("evidence").is_none(), "{data}");
    }
}

/// A ranking is stated when the request chose it; the default ranking of
/// `hubs` and the one ranking of `map` are the description's.
#[test]
fn a_default_ranking_is_not_restated() {
    let dir = app();
    built(&dir);
    for row in [
        json!({"operation":"hubs","path":"app"}),
        json!({"operation":"map","path":"app"}),
    ] {
        let data = query(&dir, row.clone());
        assert!(data.get("rankBy").is_none(), "{row}: {data}");
    }
    let chosen = query(
        &dir,
        json!({"operation":"hubs","path":"app","rankBy":"pageRank"}),
    );
    assert!(
        chosen["rankBy"]
            .as_str()
            .is_some_and(|rank| rank.starts_with("pageRank")),
        "{chosen}"
    );
}

/// A value every row of a page shares (its kind, edge, depth) is stated
/// once on the answer, a row without it has the answer's, and a row that
/// differs keeps its own.
#[test]
fn values_every_row_shares_are_stated_once() {
    let dir = Fixture::new();
    dir.write(
        "app/a.ts",
        "export function target() { return 1; }\nexport function one() { return target(); }\nexport function two() { return target(); }\n",
    );
    built(&dir);
    let data = query(
        &dir,
        json!({"operation":"callers","path":"app","target":"app/a.ts#target"}),
    );
    let rows = data["rows"].as_array().expect("caller rows");
    assert_eq!(rows.len(), 2, "{data}");
    for (field, shared) in [
        ("kind", json!("function")),
        ("edge", json!("calls")),
        ("depth", json!(1)),
    ] {
        assert_eq!(data[field], shared, "{field}: {data}");
        assert!(
            rows.iter().all(|row| row.get(field).is_none()),
            "{field}: {data}"
        );
    }
}
