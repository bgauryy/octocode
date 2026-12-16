use super::{FileId, FileMap, FileSet, FileTable};
use std::sync::Arc;

#[test]
fn file_table_sorts_deduplicates_and_preserves_lexicographic_order() {
    let table = Arc::new(FileTable::new(vec![
        "z/last.ts".to_owned(),
        "a/first.ts".to_owned(),
        "m/mid.ts".to_owned(),
        "a/first.ts".to_owned(),
    ]));
    assert_eq!(table.len(), 3);
    let a = table.id("a/first.ts").expect("a");
    let m = table.id("m/mid.ts").expect("m");
    let z = table.id("z/last.ts").expect("z");
    assert_eq!((a, m, z), (FileId(0), FileId(1), FileId(2)));
    assert!(a < m && m < z);
    assert_eq!(table.path(a), "a/first.ts");
    assert_eq!(table.path(m), "m/mid.ts");
    assert_eq!(table.path(z), "z/last.ts");
    assert!(!table.contains("missing.ts"));
}

#[test]
fn file_map_supports_dense_slot_ops_json_serialization_and_uninterned_fallback() {
    let table = Arc::new(FileTable::new(vec![
        "b.rs".to_owned(),
        "a.rs".to_owned(),
        "c.rs".to_owned(),
    ]));
    let mut map = FileMap::with_table(Arc::clone(&table));
    assert!(map.is_empty());
    assert_eq!(map.insert("c.rs".to_owned(), 30), None);
    assert_eq!(map.insert("a.rs".to_owned(), 10), None);
    assert_eq!(map.len(), 2);
    assert_eq!(map["a.rs"], 10);
    assert!(!map.contains_key("b.rs"));

    let keys: Vec<&str> = map.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["a.rs", "c.rs"]);

    let json = serde_json::to_string(&map).expect("serialize");
    assert_eq!(json, r#"{"a.rs":10,"c.rs":30}"#);

    assert_eq!(map.remove("a.rs"), Some(10));
    assert_eq!(map.len(), 1);

    // Fallback when a synthetic caller inserts into a default map without a pre-built table.
    let mut dynamic = FileMap::default();
    dynamic.insert("x.rs".to_owned(), 1);
    dynamic.insert("b.rs".to_owned(), 2);
    let dyn_keys: Vec<&str> = dynamic.keys().map(String::as_str).collect();
    assert_eq!(dyn_keys, vec!["b.rs", "x.rs"]);
}

#[test]
fn file_set_tracks_bitset_membership_in_sorted_order() {
    let mut paths: Vec<String> = (0..130).map(|idx| format!("f_{idx:03}.ts")).collect();
    paths.reverse();
    let table = Arc::new(FileTable::new(paths));
    let mut set = FileSet::with_table(table);
    assert!(set.insert("f_129.ts"));
    assert!(set.insert("f_000.ts"));
    assert!(set.insert("f_064.ts"));
    assert!(!set.insert("f_064.ts"));
    assert_eq!(set.len(), 3);
    assert!(set.contains("f_000.ts"));
    assert!(set.contains("f_064.ts"));
    assert!(set.contains("f_129.ts"));
    assert!(!set.contains("f_063.ts"));

    let ordered: Vec<&str> = set.iter().map(String::as_str).collect();
    assert_eq!(ordered, vec!["f_000.ts", "f_064.ts", "f_129.ts"]);
}
