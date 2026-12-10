use super::*;

#[test]
fn units_scale_by_powers_of_1024() {
    assert_eq!(parse_byte_size("0"), Some(0));
    assert_eq!(parse_byte_size("7"), Some(7));
    assert_eq!(parse_byte_size(" 3 b "), Some(3));
    assert_eq!(parse_byte_size("2KiB"), Some(2 << 10));
    assert_eq!(parse_byte_size("512mib"), Some(512 << 20));
    assert_eq!(parse_byte_size("5GiB"), Some(DEFAULT_CLONE_CAP_BYTES));
    assert_eq!(parse_byte_size("5G"), parse_byte_size("5gb"));
    assert_eq!(parse_byte_size("1TB"), Some(1 << 40));
}

#[test]
fn invalid_sizes_are_refused() {
    for bad in [
        "",
        "GiB",
        "-1",
        "1.5GiB",
        "5 parsecs",
        "99999999999999999999",
    ] {
        assert_eq!(parse_byte_size(bad), None, "{bad}");
    }
    assert_eq!(parse_byte_size("18446744073709551615TiB"), None);
}
