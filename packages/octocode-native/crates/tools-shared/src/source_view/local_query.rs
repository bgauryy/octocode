use octocode_contract_types::{GhGetFileContentQuery, LocalFetchQuery};

pub fn local_query(query: &GhGetFileContentQuery) -> Result<LocalFetchQuery, String> {
    let mut row = serde_json::to_value(query).map_err(|error| error.to_string())?;
    if let Some(row) = row.as_object_mut() {
        for key in ["owner", "repo", "ref"] {
            row.remove(key);
        }
    }
    serde_json::from_value(row).map_err(|error| error.to_string())
}
