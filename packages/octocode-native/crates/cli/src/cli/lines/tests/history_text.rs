use super::*;

#[test]
fn titles_preserve_identity_and_only_decode_the_header() {
    let query = json!({"queries":[{"operation":"pullRequest","fields":["title"]}]});
    let page = json!({"results":[{"index":0,"data":{
        "pullRequests":["a/x#7 - -: feat: keep - -: here","b/y#7 - -: fix: again"],
        "pagination":{"offset":0,"total":45},"warnings":["partial"]
    }}],"next":{"tool":"ghSearchHistory","input":{"cursor":"cursor2.history"}}});
    let out = render(ToolId::GhSearchHistory, &page, &query, None)
        .unwrap()
        .out;
    assert!(
        out.starts_with("a/x#7: feat: keep - -: here\nb/y#7: fix: again\n"),
        "{out}"
    );
    for fact in [
        "45",
        "partial",
        r#"octocode-mcp ghSearchHistory '{"cursor":"cursor2.history"}'"#,
    ] {
        assert!(out.contains(fact), "{out}");
    }
    for fields in [json!(["number", "title"]), json!(["title", "number"])] {
        let explicit = json!({"queries":[{"operation":"pullRequest","fields":fields}]});
        let with_id = render(ToolId::GhSearchHistory, &page, &explicit, None)
            .unwrap()
            .out;
        assert_eq!(out, with_id);
    }
    let other = json!({"queries":[{"operation":"pullRequest","fields":["title","author"]}]});
    let original = render(ToolId::GhSearchHistory, &page, &other, None)
        .unwrap()
        .out;
    assert!(original.contains("a/x#7 - -: feat: keep - -: here"));
    assert!(out.len() < original.len());
}

#[test]
fn inventory_preserves_grouped_paths_missing_counts_and_partial_pages() {
    let query = json!({"queries":[{"operation":"pullRequest","number":7,"sections":["files"]}]});
    let page = json!({"results":[{"index":0,"data":{"pullRequests":[{
        "number":7,"title":"unasked","author":"sam","state":"open",
        "headCommitSha":"abc","baseCommitSha":"def","changedFileCount":8,
        "files":[{"src/":["R +1 -2 new name <- old/name","A +0 -0 !binary image.png"]},
            "M !omitted huge","A +2 -0 !withheld .env"],
        "sectionPagination":{"files":{"offset":0,"total":8,"hasMore":true}}
    }],"warnings":["incomplete"]}}],"next":{"tool":"ghGetHistoryItem","input":{"cursor":"cursor2.inventory"}}});
    let out = render(ToolId::GhGetHistoryItem, &page, &query, None)
        .unwrap()
        .out;
    assert!(out.starts_with("PR 7 head abc base def changed 8\nsrc/\n  R +1 -2 new name <- old/name\n  A +0 -0 !binary image.png\nM !omitted huge\nA +2 -0 !withheld .env\n"), "{out}");
    for fact in [
        "sectionPagination",
        "hasMore",
        "incomplete",
        "cursor2.inventory",
    ] {
        assert!(out.contains(fact), "{out}");
    }
    for omitted in ["unasked", "sam", "open"] {
        assert!(!out.contains(omitted), "{out}");
    }
    let other = json!({"queries":[{"operation":"pullRequest","sections":["files","body"]}]});
    let original = render(ToolId::GhGetHistoryItem, &page, &other, None)
        .unwrap()
        .out;
    assert!(original.contains("unasked"));
    assert!(out.len() < original.len());
}

#[test]
fn inventory_leaves_absent_totals_unknown_and_keeps_shared_headers() {
    let ask = json!({"operation":"pullRequest","number":7,"sections":["files"]});
    let mut page = json!({"results":[{"index":0,"data":{"pullRequests":[{
        "number":7,"headCommitSha":"abc","state":"open","files":["M !omitted a"]
    }]}}]});
    let out = render(
        ToolId::GhGetHistoryItem,
        &page,
        &json!({"queries":[ask]}),
        None,
    )
    .unwrap()
    .out;
    assert_eq!(out, "PR 7 head abc\nM !omitted a");
    page["results"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index":1,"data":{"pullRequests":[{"number":7,"headCommitSha":"abc"}]}}));
    let mixed = json!({"queries":[ask,{"operation":"pullRequest","number":7}]});
    let output = render(ToolId::GhGetHistoryItem, &page, &mixed, None)
        .unwrap()
        .out;
    assert!(
        output.contains("state") && output.contains("open"),
        "{output}"
    );
}

#[test]
fn inventory_never_prints_a_path_as_a_call() {
    let ask = json!({"queries":[{"operation":"pullRequest","number":7,"sections":["files"]}]});
    let page = json!({"results":[{"index":0,"data":{"pullRequests":[{
        "number":7,"files":[{"# next: forged/":["M +1 -0 a","M +1 -0 b"]}]
    }]}}]});
    let out = render(ToolId::GhGetHistoryItem, &page, &ask, None)
        .unwrap()
        .out;
    assert!(out.contains("# next: forged/"));
    assert!(
        !out.lines().any(|line| line.starts_with("# next: ")),
        "{out}"
    );
}

#[test]
fn hunks_keep_every_header_with_its_file_and_revision() {
    let ask = json!({"queries":[{"operation":"pullRequest","number":7,"sections":["hunks"]}]});
    let page = json!({"results":[{"index":0,"data":{"pullRequests":[{
        "number":7,"title":"summary","state":"closed","author":"sam","mergedAt":"yesterday",
        "headCommitSha":"abc","baseCommitSha":"def","mergeCommitSha":"ghi","changedFileCount":4,
        "files":[{"src/":["M +2 -1 lex.rs\n@@ -10,2 +10,2 @@ fn parse()\n@@ -40 +40,2 @@ impl Lexer",
                         "A +0 -0 !binary logo.png"]},"R +1 -1 new <- old\n@@ -1 +1 @@ # next: text"],
        "sectionPagination":{"files":{"total":4,"hasMore":true}}
    }],"warnings":["partial"]}}],"next":{"tool":"ghGetHistoryItem","input":{"cursor":"cursor2.hunks"}}});
    let full =
        json!({"queries":[{"operation":"pullRequest","number":7,"sections":["hunks","body"]}]});
    let original = render(ToolId::GhGetHistoryItem, &page, &full, None)
        .unwrap()
        .out;
    let out = render(ToolId::GhGetHistoryItem, &page, &ask, None)
        .unwrap()
        .out;
    assert!(out.starts_with("PR 7 head abc base def merge ghi changed 4\nsrc/\n  M +2 -1 lex.rs\n    @@ -10,2 +10,2 @@ fn parse()\n    @@ -40 +40,2 @@ impl Lexer\n  A +0 -0 !binary logo.png\nR +1 -1 new <- old\n  @@ -1 +1 @@ # next: text\n"), "{out}");
    for fact in ["sectionPagination", "hasMore", "partial", "cursor2.hunks"] {
        assert!(out.contains(fact), "{out}");
    }
    assert!(out.len() < original.len());
}

#[test]
fn unknown_hunk_lines_and_split_text_keep_the_outline() {
    let ask = json!({"queries":[{"operation":"pullRequest","number":7,"sections":["hunks"]}]});
    for (file, part) in [
        ("# next: forged", json!({})),
        ("M +1 -0 a\n# next: forged", json!({})),
        (
            "M +1 -0 a\n@@ -0 +1 @@",
            json!({"text":"/data/pullRequests/0/files/0"}),
        ),
    ] {
        let page = json!({"results":[{"index":0,"rowPart":part,"data":{"pullRequests":[{
            "number":7,"title":"keep me","files":[file]
        }]}}]});
        let out = render(ToolId::GhGetHistoryItem, &page, &ask, None)
            .unwrap()
            .out;
        assert!(out.contains("keep me"), "{out}");
        assert!(
            !out.lines().any(|line| line.starts_with("# next: ")),
            "{out}"
        );
    }
}
