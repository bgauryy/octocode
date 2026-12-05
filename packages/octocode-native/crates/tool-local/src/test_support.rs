//! Fixtures this crate's tests share with the tests that run its tools
//! from outside it.
#![expect(
    clippy::expect_used,
    reason = "fixtures for tests, compiled only for them (`test`, `test-support`): a broken fixture fails its test at once"
)]
use crate::local_search::{LocalSearchResult, execute_local_search};
use octocode_contract_types::LocalSearchQuery;
use octocode_runtime_base::{
    execution::cancel::NeverCancel, policy::path::PathPolicy, security::ContentSecurity,
};

/// Test query from wire JSON over a base query (or a minimal valid one);
/// `null` removes a field so its contract default applies.
pub fn ls_query(fields: serde_json::Value, base: Option<&LocalSearchQuery>) -> LocalSearchQuery {
    let mut value = base.map_or_else(
        || serde_json::json!({"path": "_", "matchString": ["_"]}),
        |base| serde_json::to_value(base).expect("query serializes"),
    );
    let object = value.as_object_mut().expect("query object");
    for (key, field) in fields.as_object().expect("fields object") {
        if field.is_null() {
            object.remove(key);
        } else {
            object.insert(key.clone(), field.clone());
        }
    }
    serde_json::from_value(value).expect("valid localSearch query")
}

/// One never-cancelled localSearch call under the response `window`.
pub fn search_in(
    request: &LocalSearchQuery,
    policy: &PathPolicy,
    security: &ContentSecurity,
    window: Option<usize>,
) -> Result<LocalSearchResult, octocode_runtime_base::response::result::ToolError> {
    execute_local_search(
        octocode_runtime_base::test_support::BUILD_IDENTITY,
        request,
        policy,
        security,
        &NeverCancel,
        window,
    )
}

pub fn policy_for(root: &std::path::Path) -> (PathPolicy, ContentSecurity) {
    let policy = octocode_runtime_base::test_support::workspace_policy(root);
    (policy, ContentSecurity::new())
}

/// The query a localSearch result's `next.nextPage` continues with: the
/// next page at its row offset under the result's snapshot; `None` on the
/// last page.
pub fn next_page(result: &LocalSearchResult) -> Option<LocalSearchQuery> {
    let next = result.next.as_ref()?.get("nextPage")?;
    let query = next["input"]["queries"][0].clone();
    Some(serde_json::from_value(query).expect("next.nextPage is a localSearch query"))
}

/// `value` (a published reply or row) with every localSearch hit string
/// (`matches` items, as the response stage writes them) read back as the
/// row object it states, for a test that reads hit fields.
pub fn hit_objects(value: &serde_json::Value) -> serde_json::Value {
    fn walk(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                if let Some(serde_json::Value::Array(items)) = fields.get_mut("matches")
                    && items.iter().any(serde_json::Value::is_string)
                    && let Some(rows) =
                        octocode_runtime_base::response::symbol_outline::hit_rows(items)
                {
                    *items = rows;
                }
                fields.values_mut().for_each(walk);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut value = value.clone();
    walk(&mut value);
    value
}

/// The file rows of a localSearch reply's `files`, each group
/// (`{dir, files}`) read back as the rows it names (`dir + "/" + name`), and
/// each count or files view entry string (`"<path> (<count>, terms A|B)"`)
/// as the row it states, its count as `matchCount` whichever count the view
/// names.
pub fn flat_files(files: &serde_json::Value) -> Vec<serde_json::Value> {
    use octocode_runtime_base::response::groups::{rows_of, rows_of_summaries};
    let items = files.as_array().cloned().unwrap_or_default();
    items
        .into_iter()
        .flat_map(|item| {
            let entries_are_strings = item["files"]
                .as_array()
                .is_some_and(|entries| entries.iter().all(serde_json::Value::is_string));
            if item.is_string() || (item.get("dir").is_some() && entries_are_strings) {
                rows_of_summaries(std::slice::from_ref(&item))
            } else if item.get("dir").is_some() {
                rows_of(std::slice::from_ref(&item))
            } else {
                vec![item]
            }
        })
        .collect()
}
