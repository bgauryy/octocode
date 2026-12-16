//! A read body holds no allocation past its end, and is copied only when
//! its buffer has some.
use super::*;
use bytes::BytesMut;

/// `text` read into a buffer of `capacity` bytes.
fn read(text: &[u8], capacity: usize) -> Bytes {
    let mut read = BytesMut::with_capacity(capacity);
    read.extend_from_slice(text);
    read.freeze()
}

#[test]
fn a_body_read_into_a_buffer_of_its_size_is_kept_as_read() {
    let body = read(b"exactly sized", 13);
    let at = body.as_ptr();
    let kept = without_headroom(body);
    assert_eq!(kept.as_ptr(), at);
    assert_eq!(&kept[..], b"exactly sized");
}

#[test]
fn a_body_whose_buffer_grew_past_it_is_copied_out() {
    let text = b"grown in steps";
    let body = read(text, 4 * text.len());
    let at = body.as_ptr();
    let kept = without_headroom(body);
    assert_ne!(kept.as_ptr(), at);
    assert_eq!(&kept[..], text);
}

#[test]
fn a_shared_body_is_not_copied() {
    let body = read(b"shared", 64);
    let other = body.clone();
    let kept = without_headroom(body);
    assert_eq!(kept.as_ptr(), other.as_ptr());
}
