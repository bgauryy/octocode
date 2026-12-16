use super::ContentsEntry;
use octocode_test_support::json_fixture;

fn entry(value: serde_json::Value) -> ContentsEntry {
    serde_json::from_value(value).expect("entry")
}

/// A gitlink with no `.gitmodules` entry is listed as an empty `file`
/// with no object URL at all; a real blob, even an empty one, always
/// has its `/git/blobs/` URL.
#[test]
fn a_file_entry_without_an_object_url_is_a_submodule() {
    let gitlink = entry(json_fixture(
        r#"{
            "name": "vendored",
            "path": "vendored",
            "type": "file",
            "size": 0,
            "git_url": null
        }"#,
    ));
    assert!(gitlink.is_submodule());
    let empty_blob = entry(json_fixture(
        r#"{
            "name": ".keep",
            "path": ".keep",
            "type": "file",
            "size": 0,
            "git_url": "https://api.github.com/repos/o/r/git/blobs/e69de29"
        }"#,
    ));
    assert!(!empty_blob.is_submodule());
    let linked = entry(json_fixture(
        r#"{
            "name": "m",
            "path": "m",
            "type": "file",
            "size": 0,
            "git_url": "https://api.github.com/repos/x/y/git/trees/abc"
        }"#,
    ));
    assert!(linked.is_submodule());
}

#[test]
fn contents_reads_typed_entries_and_checks_the_entire_response() {
    use super::parse_contents_listing;
    let one = parse_contents_listing(
        br#"  {"name":"a","path":"a","type":"file","content":"ignored","_links":{"git":"unused"}}"#,
    )
    .expect("file");
    assert_eq!(one.raw_entry_count, 1);
    assert_eq!(one.entries[0].name, "a");
    let group = parse_contents_listing(
        br#"
        [{"name":"a","path":"a","type":"dir","sha":"tree"},
         {"name":"b","path":"b","type":"file","size":0,"git_url":null}]"#,
    )
    .expect("folder");
    assert_eq!(group.raw_entry_count, 2);
    assert_eq!(group.entries[0].sha.as_deref(), Some("tree"));
    assert!(group.entries[1].is_submodule());
    assert_eq!(
        parse_contents_listing(b"[]")
            .expect("empty")
            .raw_entry_count,
        0
    );
    // Duplicate paths must not silently shadow an earlier entry field.
    for bad in [
        r#"[{"name":"file","path":"old","path":"new","type":"file"}]"#,
        r#"[{"name":"a","path":"a","type":"dir"},{}]"#,
        r#"{"name":"a","path":"a","type":"file"} []"#,
        "null",
        " ",
    ] {
        assert_eq!(
            parse_contents_listing(bad.as_bytes())
                .expect_err("invalid listing")
                .kind,
            super::ProviderErrorKind::Decode
        );
    }
}
