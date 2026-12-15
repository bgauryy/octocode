use super::{read_file_limited, read_limited, read_limited_async, read_string_limited};

#[test]
fn input_at_the_limit_is_read_and_one_byte_more_is_reported() {
    assert_eq!(
        read_limited(&b"abcd"[..], 4).unwrap(),
        Some(b"abcd".to_vec())
    );
    assert_eq!(read_limited(&b"abcde"[..], 4).unwrap(), None);
    assert_eq!(read_limited(&b""[..], 0).unwrap(), Some(Vec::new()));
    assert_eq!(read_limited(&b"a"[..], 0).unwrap(), None);
}

#[test]
fn an_endless_reader_stops_past_the_limit() {
    assert_eq!(read_limited(std::io::repeat(7), 1024).unwrap(), None);
}

#[tokio::test]
async fn the_async_read_has_the_same_bound() {
    assert_eq!(
        read_limited_async(&b"abcd"[..], 4).await.unwrap(),
        Some(b"abcd".to_vec())
    );
    assert_eq!(read_limited_async(&b"abcde"[..], 4).await.unwrap(), None);
    assert_eq!(
        read_limited_async(tokio::io::repeat(7), 1024)
            .await
            .unwrap(),
        None
    );
}

#[test]
fn a_failing_reader_is_an_io_error() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("broken"))
        }
    }
    assert!(read_limited(Broken, 8).is_err());
}

#[test]
fn bounded_file_and_string_readers_enforce_limit_and_regular_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.txt");
    octocode_io_test_write(&path, b"hello");
    assert_eq!(
        read_file_limited(&path, 5).unwrap(),
        Some(b"hello".to_vec())
    );
    assert_eq!(read_file_limited(&path, 4).unwrap(), None);
    assert_eq!(
        read_string_limited(&path, 5).unwrap(),
        Some("hello".to_owned())
    );
    assert_eq!(read_string_limited(&path, 4).unwrap(), None);
    assert_eq!(read_file_limited(dir.path(), 64).unwrap(), None);
}

#[cfg(unix)]
#[test]
fn writerless_fifo_returns_none_without_blocking_in_open() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;

    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("unopened.fifo");
    let c_fifo = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: `c_fifo` is a valid NUL-terminated path inside `dir`.
    let rc = unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed: {}", std::io::Error::last_os_error());

    assert_eq!(read_file_limited(&fifo, 64).unwrap(), None);
    assert_eq!(read_string_limited(&fifo, 64).unwrap(), None);
}

fn octocode_io_test_write(path: &std::path::Path, bytes: &[u8]) {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .unwrap();
    f.write_all(bytes).unwrap();
}
