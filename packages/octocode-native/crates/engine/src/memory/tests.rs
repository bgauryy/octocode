use super::Region;

/// A reader that gives at most `step` bytes a call, as a pipe or a slow
/// file does.
struct Trickle<'a> {
    bytes: &'a [u8],
    step: usize,
}

impl std::io::Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let take = buf.len().min(self.step).min(self.bytes.len());
        buf[..take].copy_from_slice(&self.bytes[..take]);
        self.bytes = &self.bytes[take..];
        Ok(take)
    }
}

#[test]
fn a_region_read_holds_what_the_reader_gave_up_to_its_length() {
    let source: Vec<u8> = (0..10_000u32).map(|n| (n % 251) as u8).collect();
    let go = || Ok(());
    let (whole, filled) = Region::read_from(
        Trickle {
            bytes: &source,
            step: 333,
        },
        source.len(),
        &go,
    )
    .expect("read");
    assert_eq!(&whole.as_slice()[..filled], &source[..]);

    // A reader that ends early: the count says how much it gave.
    let (short, filled) = Region::read_from(&source[..100], source.len(), &go).expect("read");
    assert_eq!(filled, 100);
    assert_eq!(&short.as_slice()[..filled], &source[..100]);

    // A longer reader: only `len` bytes are taken.
    let (start, filled) = Region::read_from(&source[..], 64, &go).expect("read");
    assert_eq!((filled, start.as_slice()), (64, &source[..64]));

    let (empty, filled) = Region::read_from(&source[..], 0, &go).expect("read");
    assert_eq!((filled, empty.as_slice().len()), (0, 0));
}

#[test]
fn a_stopped_region_read_ends_with_the_callers_error() {
    let source = vec![7u8; 1024];
    let stop = || Err(std::io::Error::other("stopped"));
    let Err(error) = Region::read_from(&source[..], source.len(), &stop) else {
        panic!("a stopped read ends");
    };
    assert_eq!(error.to_string(), "stopped");
}
