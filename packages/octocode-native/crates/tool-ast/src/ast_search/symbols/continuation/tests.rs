use super::*;
use crate::ast_search::symbols::{outline::outline_file, select::select};
use octocode_runtime_base::execution::cancel::NeverCancel;
use octocode_runtime_base::test_support::{Fixture, simple_policy};

/// The weight tracks the heap the rows hold, at least what they serialize to and
/// within what a row table costs, as the store's byte budget expects, with and
/// without the provenance fields.
#[test]
fn a_stored_set_weighs_about_its_rows() {
    let root = Fixture::new();
    let source = (0..200).fold(String::new(), |source, index| {
        source + &format!("export function declared{index}(value: number) {{ return value; }}\n")
    });
    let file = root
        .write("a.ts", source)
        .canonicalize()
        .expect("canonical");
    let (paths, _) = simple_policy(&root.0);
    let row_paths = crate::ast_search::RowPaths::new(&paths, &file, true);
    for provenance in [false, true] {
        let q: StructureSearchQuerySymbols = serde_json::from_value(
            json!({"operation":"symbols","path":file,"includeProvenance":provenance}),
        )
        .expect("query");
        let outline = outline_file(&q, (&file, "a.ts"), None, &NeverCancel)
            .expect("outline")
            .unwrap_or_else(|row| panic!("terminal row {row}"));
        let set = select(&q, &file, outline, row_paths, &NeverCancel).expect("set");
        let rows = serde_json::to_vec(&set.declarations).expect("rows").len();
        let weight = weight(&set);
        assert!(
            rows <= weight && weight <= rows * 16,
            "{weight} bytes for {rows} of rows (provenance: {provenance})"
        );
    }
}

#[test]
fn first_page_uses_reusable_store_distinct_from_continuation_sets() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let root = Fixture::new();
    let file = root
        .write("bypass.ts", "export function alpha() {}\n")
        .canonicalize()
        .expect("canonical");
    let (paths, _) = simple_policy(&root.0);
    let row_paths = crate::ast_search::RowPaths::new(&paths, &file, true);
    let q: StructureSearchQuerySymbols =
        serde_json::from_value(json!({"operation":"symbols","path":file})).expect("query");
    let settled = SystemTime::now() + std::time::Duration::from_secs(60);

    octocode_engine::stamp::with_settled_through(Some(settled), || {
        let cont = Continuation::of_file(&q, &paths, &file, settled);
        let calls = AtomicUsize::new(0);
        let build = || -> Result<Arc<SymbolSet>, ()> {
            calls.fetch_add(1, Ordering::Relaxed);
            let outline = outline_file(&q, (&file, "bypass.ts"), None, &NeverCancel)
                .expect("outline")
                .expect("ok");
            Ok(Arc::new(
                select(&q, &file, outline, row_paths, &NeverCancel).expect("set"),
            ))
        };

        // First page populates reusable `FIRST_SETS`, NOT continuation `SETS`.
        let first = cont
            .first_or_outline(&q, &|| false, build)
            .expect("first normal");
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(FIRST_SETS.holds(&cont.first_key()));
        assert!(
            !SETS.holds(&cont.first_key()),
            "first:* must live in reusable FIRST_SETS, not non-reusable SETS"
        );
        let _cached = cont
            .first_or_outline(&q, &|| false, build)
            .expect("second normal hits FIRST_SETS");
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        // Continuations (`remember` / `stored`) live in non-reusable `SETS`.
        cont.remember(&q, &first);
        assert!(SETS.holds(&first.snapshot));
        let cont_q: StructureSearchQuerySymbols = serde_json::from_value(json!({
            "operation": "symbols",
            "path": file,
            "rowOffset": 1,
            "snapshot": first.snapshot,
        }))
        .expect("continuation query");
        assert!(cont.stored(&cont_q).is_some());
    });
}
