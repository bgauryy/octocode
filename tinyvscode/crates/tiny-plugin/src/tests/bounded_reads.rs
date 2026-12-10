use std::io::{Read, repeat};

use crate::runtime::read_stream_bounded;

#[test]
fn actual_stream_length_controls_the_limit() {
    let limit = 32;
    let exact = vec![b'x'; usize::try_from(limit).unwrap()];
    assert_eq!(
        read_stream_bounded(exact.as_slice(), limit, "test").unwrap(),
        exact
    );
    assert!(read_stream_bounded(&b""[..], 0, "test").unwrap().is_empty());
    assert!(read_stream_bounded(&b"x"[..], 0, "test").is_err());
    // An unending source models a growing file without timing-dependent filesystem races.
    let mut source = repeat(b'x');
    let mut bounded = source.by_ref().take(limit + 2);
    assert!(read_stream_bounded(&mut bounded, limit, "test").is_err());
    assert_eq!(
        bounded.limit(),
        1,
        "read only the limit plus one sentinel byte"
    );
}
