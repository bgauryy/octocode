use super::*;
use serde_json::{Value, json};

/// Entries of a listing named like `rows::page_entries` gives them: each
/// row's directory below the listed path (`""` for its own entries) and its
/// entry text, in walk order and in a path rank that returns to a directory.
fn entries() -> Vec<(String, String)> {
    [
        ("", "a.rs (12)"),
        ("", "b/"),
        ("b", "c.rs"),
        ("b", "d é.rs"),
        ("b/e", "\"quoted\".rs"),
        ("f", "g/"),
        ("", "h.rs"),
        ("b", "i.rs"),
        ("f/g", "j.rs"),
        ("f/g", "k.rs"),
        ("f/g", "l.rs"),
    ]
    .into_iter()
    .map(|(dir, entry)| (dir.to_owned(), entry.to_owned()))
    .collect()
}

/// The `files` the response states for `entries` listed under `prefix`,
/// grouped or flat: the tool's rows as row paths.
fn named(entries: &[(String, String)], prefix: &str, flat: bool) -> Value {
    let flat = flat.then_some(prefix);
    let mut row = json!({
        "path": prefix,
        "files": crate::structure_search::rows::listed(entries, prefix, flat),
    });
    crate::structure_search::publish::named_rows(&mut row);
    row["files"].clone()
}

#[test]
fn each_page_length_is_priced_as_the_files_the_response_names() {
    let all = entries();
    for prefix in [".", "src/listed"] {
        for flat in [false, true] {
            let costs = costs(&all, prefix, flat);
            for count in 1..=all.len() {
                let files = named(&all[..count], prefix, flat);
                assert_eq!(
                    costs[count] + 1,
                    octocode_engine::json_size::utf16_units(&files).expect("size"),
                    "{prefix} flat {flat}: {files}"
                );
            }
        }
    }
}

/// Whatever the page around the entries costs, and however it changes with
/// their count (a continuation only while rows remain, a wider count), the fit
/// lists the most rows whose page fits, never more, and at least one.
#[test]
fn a_fitted_page_is_the_longest_that_fits() {
    let all = entries();
    let costs = costs(&all, ".", false);
    for skeleton in [0, 37, 400] {
        let measure = |count: usize| {
            let next = if count < all.len() { 90 } else { 0 };
            Ok(skeleton + next + count.to_string().len() + costs[count])
        };
        for window in 1..=skeleton + 300 {
            let mut measures = 0;
            let count = rows_within(&all, (".", false, true), window, |count| {
                measures += 1;
                measure(count)
            })
            .expect("fit");
            let fits = |count| measure(count).expect("size") <= window;
            assert!(count >= 1, "{window}");
            assert!(count == 1 || fits(count), "{skeleton} {window}: {count}");
            assert!(
                count == all.len() || !fits(count + 1),
                "{skeleton} {window}: {count} leaves room"
            );
            assert!(measures <= 7, "{skeleton} {window}: {measures} measures");
        }
    }
    assert_eq!(
        rows_within(&[], (".", false, true), 10, |_| Ok(0)).expect("fit"),
        0
    );
}
