use super::*;
use octocode_test_support::json_fixture;

#[test]
fn a_complete_tail_spends_no_room_on_a_response_continuation() {
    let files = (0..7)
        .map(|index| format!("entry-{index}-{}.rs", "界😀".repeat(7)))
        .collect::<Vec<_>>();
    let input = json!({"warnings":["source coverage remains limited"],"results":[{"index":0,"data":{
        "path":"unit","files":[{"unit/":files}],"snapshot":"s".repeat(64),
        "pagination":{"unit":"items","offset":0,"length":7,"total":7,"hasMore":false},
        "summary":{"fileCount":7,"dirCount":0,"bytes":1000},
        "related":[{"kind":"related","tool":"localFetch","input":{"queries":[{"path":"deep/".repeat(40)}]}}]
    }}]});
    let pages = walk_tool("structureSearch", &input, 750);
    assert_eq!(
        pages.len(),
        2,
        "all remaining records fit the finished envelope"
    );
    assert!(pages[1].to_string().encode_utf16().count() <= 750);
    let collected = pages
        .iter()
        .flat_map(|page| page["results"].as_array().unwrap())
        .flat_map(|row| row["data"]["files"].as_array().unwrap())
        // A listing's group is published as its folder group.
        .flat_map(|group| folder_entries(group).1)
        .collect::<Vec<_>>();
    assert_eq!(collected, json!(files).as_array().unwrap().to_vec());
    // The answer's notices are stated once, by its first page.
    assert_eq!(
        pages[0]["warnings"],
        json_fixture(r#"["source coverage remains limited"]"#)
    );
    assert!(pages[1].get("warnings").is_none(), "{}", pages[1]);
    assert!(pages[1]["results"][0]["data"].get("related").is_none());
}

#[test]
fn terminal_room_preserves_mixed_query_identity_and_nested_order() {
    let rows = (0..2).map(|index| json!({"index":index,"data":{
        "path":format!("root-{index}"),"files":[{format!("root-{index}/"):
        (0..16).map(|item|format!("file-{index}-{item}-{}.rs","界😀".repeat(3))).collect::<Vec<_>>() }],
        "snapshot":format!("snapshot-{index}"),"summary":{"fileCount":16,"dirCount":0,"bytes":500}
    }})).collect::<Vec<_>>();
    let input = json!({"results":rows});
    for budget in [600, 900, 1_300] {
        let pages = walk_tool("structureSearch", &input, budget);
        let mut seen = [Vec::new(), Vec::new()];
        let mut snapshots = [Vec::new(), Vec::new()];
        for page in &pages {
            assert!(page.to_string().encode_utf16().count() <= budget);
            for row in page["results"].as_array().unwrap() {
                let index = row["index"].as_u64().unwrap() as usize;
                assert_eq!(row["data"]["path"], rows[index]["data"]["path"]);
                snapshots[index].extend(row["data"].get("snapshot").cloned());
                for group in row["data"]["files"].as_array().unwrap() {
                    let (folder, entries) = folder_entries(group);
                    if !entries.is_empty() {
                        assert_eq!(folder, format!("root-{index}/"));
                    }
                    seen[index].extend(entries);
                }
            }
        }
        for index in 0..2 {
            // Evidence that describes the row arrives once, not on every part.
            assert_eq!(snapshots[index], [rows[index]["data"]["snapshot"].clone()]);
            assert_eq!(
                seen[index],
                folder_entries(&rows[index]["data"]["files"][0]).1
            );
        }
    }
}

/// A published folder group's key and entries (`{"<folder>/": [entries]}`);
/// a part whose group's entries all ride the next part shows the group
/// emptied (`{}`, joined by `rowPart.continues`): no key, no entries.
fn folder_entries(group: &Value) -> (String, Vec<Value>) {
    let fields = group.as_object().expect("a folder group");
    assert!(fields.len() <= 1, "{group}");
    fields
        .iter()
        .next()
        .map_or((String::new(), Vec::new()), |(folder, entries)| {
            (
                folder.clone(),
                entries.as_array().expect("its entries").clone(),
            )
        })
}
