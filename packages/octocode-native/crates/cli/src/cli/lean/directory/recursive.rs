use serde_json::{Value, json};

fn listing() -> Value {
    json!({
        "files":["Cargo.toml (19)", "src/", {"src/":["one (5)", "two (β) (3)", "more/ (6)"]}, "src/more/item (8)"],
        "summary":{"fileCount":4,"dirCount":2,"bytes":35},
        "commitSha":"abc"
    })
}

fn project(mut data: Value, complete: bool) -> Value {
    super::project(
        data.as_object_mut().unwrap(),
        &json!({"queries":[{}]}),
        complete,
    );
    data
}

#[test]
fn grouped_tree_keeps_repository_paths_and_omits_exact_totals() {
    let mut expected = listing();
    expected.as_object_mut().unwrap().shift_remove("summary");
    assert_eq!(project(listing(), true), expected);
    assert_eq!(project(listing(), false), listing());
}

#[test]
fn uncertain_or_invalid_tree_keeps_the_summary_and_every_entry() {
    for changed in [
        json!({"other/":["unsized","another (1)"]}),
        json!({"other/":["link (link -> dst)", "two (3)"]}),
        json!({"other":["one (5)", "two (3)", "more/"]}),
        json!({"src/":["one (5)", "two (3)", "more/"], "also":"x"}),
        json!({"src/":["one (5)", "two (3)", "sub/more/"]}),
        json!({"src/":["one (5)", "two (4)", "more/"]}),
        json!({"src/":["one (5)", "two (18446744073709551615)", "more/"]}),
    ] {
        let mut data = listing();
        data["files"][2] = changed;
        assert_eq!(project(data.clone(), true), data);
    }
}

#[test]
fn flat_recursive_siblings_keep_their_paths_and_omit_only_proven_totals() {
    let data = json!({"files":["src/a/x (1)", "src/b/y (2)"],"summary":{"fileCount":2,"dirCount":0,"bytes":3}});
    assert_eq!(project(data.clone(), true), json!({"files":data["files"]}));
    for uncertain in [
        json!("src/b/y"),
        json!({"path":"src/b/y","symlinkTarget":"a (2)"}),
        json!("src/b/y (3)"),
    ] {
        let mut changed = data.clone();
        changed["files"][1] = uncertain;
        assert_eq!(project(changed.clone(), true), changed);
    }
}
