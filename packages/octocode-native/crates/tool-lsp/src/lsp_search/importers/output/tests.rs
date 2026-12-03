use super::identity_start;

#[test]
fn an_identity_names_its_file_and_start() {
    assert_eq!(
        identity_start("/repo/a:b/dist/x.d.ts:31:24:31:39"),
        Some(("/repo/a:b/dist/x.d.ts", 31, 24))
    );
    assert_eq!(identity_start("no-identity"), None);
}
