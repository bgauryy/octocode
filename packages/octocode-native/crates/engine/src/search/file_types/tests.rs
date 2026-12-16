use super::*;

/// A name that is no file type is refused as the walk refuses it.
#[test]
fn only_a_type_name_is_selected() {
    assert!(select_file_type("rust").is_ok());
    let refused = select_file_type("rs").expect_err("an extension names no type");
    assert!(refused.to_string().contains("rs"), "{refused}");
}
