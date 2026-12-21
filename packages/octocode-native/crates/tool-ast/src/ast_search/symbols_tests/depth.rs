//! `maxDepth` bounds an outline's declaration depth: the rows to that depth
//! come first, each one holding members below it counts them, and the pages
//! after them list those members, so a walk is the whole outline once.

use super::super::paging_tests::stated;
use super::*;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::test_support::opened_input;
use serde_json::Value;

/// A module with declarations three levels deep.
const MODULE: &str = "export class Alpha {\n  one(): number {\n    function inner(): number { return 1; }\n    return inner();\n  }\n  two(): void {}\n}\n\nexport function beta(): void {\n  function nested(): void {}\n  nested();\n}\n\nexport const gamma = 1;\n\nclass Delta {\n  y(): void {}\n}\n\nexport interface Shape {\n  area(): number;\n}\n";

/// `classes` classes of two methods each, the first holding a function,
/// and as many free functions.
fn module(classes: usize) -> String {
    (0..classes)
        .map(|c| {
            format!(
                "export class Class{c} {{\n  first{c}(): number {{\n    function inner{c}(): number {{ return {c}; }}\n    return inner{c}();\n  }}\n  second{c}(): void {{}}\n}}\nexport function free{c}(): void {{}}\n"
            )
        })
        .collect()
}

/// One delivered declaration: its file (empty on a file outline), name,
/// kind and line.
type Identity = (String, String, String, u64);

/// A declaration as a page delivers it: its identity, its depth among the
/// page's rows, and the members it says it does not list.
#[derive(Debug)]
struct Listed {
    identity: Identity,
    depth: usize,
    unlisted: Option<u64>,
}

/// Every declaration a page lists, members after their parent, in order.
fn listed(page: &Value) -> Vec<Listed> {
    fn walk(path: &str, rows: &Value, depth: usize, out: &mut Vec<Listed>) {
        for row in rows.as_array().into_iter().flatten() {
            out.push(Listed {
                identity: (
                    path.to_owned(),
                    row["symbolName"].as_str().expect("name").to_owned(),
                    row["kind"].as_str().unwrap_or_default().to_owned(),
                    row["line"].as_u64().expect("line"),
                ),
                depth,
                unlisted: row["membersUnlisted"].as_u64(),
            });
            walk(path, &row["members"], depth + 1, out);
        }
    }
    let mut out = Vec::new();
    match page["files"].as_array() {
        Some(files) => {
            for file in files {
                walk(
                    file["path"].as_str().expect("path"),
                    &file["symbols"],
                    0,
                    &mut out,
                );
            }
        }
        None => walk("", &page["symbols"], 0, &mut out),
    }
    out
}

fn identities(page: &Value) -> Vec<Identity> {
    listed(page).into_iter().map(|row| row.identity).collect()
}

/// The rows of a page, one string each, for the walk's once-only check.
fn walked(page: &Value) -> Vec<String> {
    identities(page)
        .into_iter()
        .map(|(path, name, kind, line)| format!("{path}\t{name}\t{kind}\t{line}"))
        .collect()
}

/// Runs `row` under a response window of `window` characters and walks
/// every page lead (`checks::walk`: each call once, each row once, every
/// output and lead within the contract). A page is checked as the response
/// stage validates it, its outline stated as strings
/// ([`octocode_runtime_base::response::hoist`]). Returns the raw pages in
/// the order reached.
fn walk_within(root: &std::path::Path, row: Value, window: usize) -> Vec<Value> {
    let (paths, _) = simple_policy(root);
    let mut pages = Vec::new();
    checks::walker::walk("structureSearch", json!({"queries":[row]}), |call| {
        let input = opened_input(ToolId::StructureSearch, call);
        let row = &input["queries"][0];
        let query: octocode_tools_shared::structure_rows::CodeShape =
            serde_json::from_value(row.clone()).expect("typed row");
        let out = super::super::execute_ast(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            &query,
            &paths,
            &NeverCancel,
            Some(window),
        )
        .unwrap_or_else(|error| panic!("{row} failed: {error:?}"));
        let page = checks::Page {
            output: octocode_runtime_base::test_support::published(
                ToolId::StructureSearch,
                &stated(&out),
            ),
            rows: walked(&out),
        };
        pages.push(out);
        page
    });
    pages
}

fn outline(root: &std::path::Path, path: &std::path::Path, extra: Value) -> Value {
    let mut row = json!({"operation":"symbols","path":path.to_string_lossy()});
    row.as_object_mut()
        .expect("object")
        .extend(extra.as_object().expect("object").clone());
    run_lead(root, row)
}

/// How many declarations each row of the full outline holds below it, by
/// identity.
fn descendants(full: &[Listed]) -> std::collections::BTreeMap<Identity, u64> {
    let mut held = std::collections::BTreeMap::new();
    for (at, row) in full.iter().enumerate() {
        let below = full[at + 1..]
            .iter()
            .take_while(|later| later.depth > row.depth)
            .count();
        held.insert(row.identity.clone(), below as u64);
    }
    held
}

/// Depth 1 lists exactly the rows the full outline shows unindented, in
/// order, with no members.
#[test]
fn depth_one_lists_the_rows_the_full_outline_shows_unindented() {
    let root = Fixture::new();
    let file = root.0.join("module.ts");
    std::fs::write(&file, MODULE).expect("source");
    let full = listed(&outline(&root.0, &file, json!({})));
    let top = full
        .iter()
        .filter(|row| row.depth == 0)
        .map(|row| row.identity.clone())
        .collect::<Vec<_>>();
    assert!(full.iter().any(|row| row.depth > 1), "{full:?}");
    let page = outline(&root.0, &file, json!({"maxDepth": 1}));
    let shown = listed(&page);
    assert!(shown.iter().all(|row| row.depth == 0), "{page}");
    assert_eq!(identities(&page), top, "{page}");
}

/// A kind filter does not lift a nested declaration to the top level: a
/// function inside a method stays below depth 1 when `symbolKinds` drops
/// the method, and the pages after the first list it.
#[test]
fn a_kind_filter_leaves_a_nested_function_below_depth_one() {
    let root = Fixture::new();
    let file = root.0.join("module.ts");
    std::fs::write(&file, MODULE).expect("source");
    let kinds = json!({"symbolKinds": ["function"]});
    let all = listed(&outline(&root.0, &file, kinds.clone()));
    let names = |rows: &[Listed]| {
        rows.iter()
            .map(|row| row.identity.1.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        names(&all).iter().any(|name| name == "inner"),
        "the nested function is in the filtered outline: {all:?}"
    );
    let mut bounded = kinds;
    bounded["maxDepth"] = json!(1);
    let page = outline(&root.0, &file, bounded);
    assert_eq!(names(&listed(&page)), ["beta"], "{page}");
}

/// Depth N lists N levels; each listed row at the bound counts every
/// declaration below it, no other row counts any, and the counts sum to
/// the rows the page leaves out.
#[test]
fn each_row_at_the_bound_counts_what_it_holds_below_and_the_counts_sum_to_the_rest() {
    let root = Fixture::new();
    let file = root.0.join("module.ts");
    std::fs::write(&file, MODULE).expect("source");
    let full = listed(&outline(&root.0, &file, json!({})));
    let held = descendants(&full);
    let deepest = full.iter().map(|row| row.depth).max().expect("rows");
    for depth in 1..=deepest {
        let page = outline(&root.0, &file, json!({"maxDepth": depth}));
        let shown = listed(&page);
        let within = full.iter().filter(|row| row.depth < depth).count();
        assert_eq!(shown.len(), within, "depth {depth}: {page}");
        assert!(shown.iter().all(|row| row.depth < depth), "{page}");
        for row in &shown {
            let below = held[&row.identity];
            let expected = (row.depth + 1 == depth && below > 0).then_some(below);
            assert_eq!(row.unlisted, expected, "depth {depth} {row:?}: {page}");
        }
        let counted = shown.iter().filter_map(|row| row.unlisted).sum::<u64>();
        assert_eq!(counted as usize, full.len() - shown.len(), "{page}");
        assert!(
            page["next"]["nextPage"].is_object(),
            "the rest is reachable: {page}"
        );
        assert!(
            page["warnings"].to_string().contains(&format!(
                "next lists the {} below",
                full.len() - shown.len()
            )),
            "{page}"
        );
    }
}

/// Following every continuation of a depth-bounded outline, a file's or a
/// directory's, over pages of several sizes, delivers the full outline's rows
/// exactly once, with the total every page states; the pages within the
/// depth come first, and no page mixes their rows with rows below it.
#[test]
fn walking_a_depth_bounded_outline_delivers_the_full_outline_once() {
    let root = Fixture::new();
    std::fs::write(root.0.join("a.ts"), module(60)).expect("source");
    std::fs::write(root.0.join("b.ts"), module(40)).expect("source");
    for path in [root.0.join("a.ts"), root.0.clone()] {
        let row = json!({"operation":"symbols","path":path.to_string_lossy()});
        // Each declaration's depth in the full outline: a page never cuts a
        // member from its parent, so a page nests it as the outline does.
        let depth_of = walk_within(&root.0, row.clone(), 3_000)
            .iter()
            .flat_map(listed)
            .map(|row| (row.identity, row.depth))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert!(depth_of.values().any(|depth| *depth == 2), "{depth_of:?}");
        for (depth, window) in [(1, 3_000), (2, 3_000), (1, 6_000)] {
            let mut bounded = row.clone();
            bounded["maxDepth"] = json!(depth);
            let pages = walk_within(&root.0, bounded, window);
            assert!(pages.len() > 2, "several pages: {}", pages.len());
            let delivered = pages.iter().flat_map(identities).collect::<Vec<_>>();
            assert_eq!(
                delivered.len(),
                depth_of.len(),
                "depth {depth} over {path:?}"
            );
            assert_eq!(
                delivered
                    .iter()
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>(),
                depth_of.keys().cloned().collect(),
                "depth {depth} over {path:?}"
            );
            let within = |page: &Value| {
                identities(page)
                    .iter()
                    .map(|identity| depth_of[identity] < depth)
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let layers = pages.iter().map(within).collect::<Vec<_>>();
            assert!(layers.iter().all(|layer| layer.len() == 1), "{layers:?}");
            let firsts = layers
                .iter()
                .take_while(|layer| layer.contains(&true))
                .count();
            assert!(firsts > 0 && firsts < pages.len(), "{layers:?}");
            assert!(layers[firsts..].iter().all(|layer| layer.contains(&false)));
            for page in &pages {
                assert_eq!(
                    page["pagination"]["total"].as_u64(),
                    Some(depth_of.len() as u64),
                    "{page}"
                );
            }
        }
    }
}

/// A directory scan cut into windows resumes from the page that ends a
/// window's rows within the depth, before the rows below it: a reader
/// after the top level alone reaches every window's. The window's last page
/// offers the same call, so a reader who follows each page's one
/// continuation reaches the next window too, and the walk still serves every
/// declaration once.
#[test]
fn a_cut_scan_resumes_where_the_rows_within_the_depth_end() {
    let root = Fixture::new();
    for name in ["a", "b", "c"] {
        std::fs::write(root.0.join(format!("{name}.ts")), module(6)).expect("source");
    }
    let row = json!({"operation":"symbols","path":root.0.to_string_lossy()});
    let depth_of = walk_within(&root.0, row.clone(), 3_000)
        .iter()
        .flat_map(listed)
        .map(|row| (row.identity, row.depth))
        .collect::<std::collections::BTreeMap<_, _>>();
    let _window = crate::ast_search::scan_window::test_window(1);
    let mut bounded = row;
    bounded["maxDepth"] = json!(1);
    let pages = walk_within(&root.0, bounded, 3_000);
    let delivered = pages.iter().flat_map(identities).collect::<Vec<_>>();
    assert_eq!(delivered.len(), depth_of.len(), "{pages:?}");
    assert_eq!(
        delivered
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        depth_of.keys().cloned().collect()
    );
    let resumes = pages
        .iter()
        .filter(|page| page["next"]["expandScan"].is_object())
        .collect::<Vec<_>>();
    let calls = resumes
        .iter()
        .map(|page| page["next"]["expandScan"].to_string())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(calls.len(), 2, "one resume per cut window: {pages:?}");
    let (listed_last, window_last): (Vec<_>, Vec<_>) = resumes
        .into_iter()
        .partition(|page| page["next"]["nextPage"].is_object());
    assert_eq!(listed_last.len(), 2, "{pages:?}");
    for page in listed_last {
        assert!(
            identities(page)
                .iter()
                .all(|identity| depth_of[identity] == 0),
            "{page}"
        );
    }
    assert_eq!(window_last.len(), 2, "{pages:?}");
    // Every page reads on, until the last of the last window.
    let ends = pages
        .iter()
        .filter(|page| {
            page["next"]
                .as_object()
                .is_none_or(serde_json::Map::is_empty)
        })
        .count();
    assert_eq!(ends, 1, "{pages:?}");
}

/// A bound past the deepest declaration lists the whole outline as one
/// asked without it, and an outline without a bound counts nothing.
#[test]
fn a_bound_past_the_deepest_declaration_changes_nothing() {
    let root = Fixture::new();
    let file = root.0.join("module.ts");
    std::fs::write(&file, MODULE).expect("source");
    let full = outline(&root.0, &file, json!({}));
    assert!(
        listed(&full).iter().all(|row| row.unlisted.is_none()),
        "{full}"
    );
    let bounded = outline(&root.0, &file, json!({"maxDepth": 50}));
    assert_eq!(bounded["symbols"], full["symbols"], "{bounded}");
    assert!(bounded["next"].is_null(), "{bounded}");
}

/// `maxDepth` on `symbols` reaches the tool: normalization keeps it and
/// says nothing of it.
#[test]
fn max_depth_on_symbols_is_kept_and_not_called_dropped() {
    let (input, notes) = octocode_runtime_base::contracts::normalized_input(
        "structureSearch",
        json!({"queries":[{"operation":"symbols","path":"src","maxDepth":1}]}),
    );
    assert_eq!(input["queries"][0]["maxDepth"], 1, "{input}");
    assert!(
        notes.iter().all(|note| !note.contains("maxDepth")),
        "{notes:?}"
    );
}
