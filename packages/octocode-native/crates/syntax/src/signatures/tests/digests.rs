//! An outline of an admitted source names it by the digest admission took.

use octocode_engine::text::analysis::{AdmittedSource, MapBudget, MapLimits};

/// The outline of `bytes` admitted as a file at `path`, its digest, and the
/// bytes hashed while it was extracted. It runs on a deep-stack worker, as a
/// scan does, so oxc parses on the same thread and its hashing is counted.
fn outline_after_admission(
    bytes: &[u8],
    path: &str,
    extension: Option<&str>,
) -> (octocode_engine::graph::GraphFactsDocument, String, usize) {
    octocode_engine::deep_stack::run_borrowing_on_deep_stack(|| {
        admitted_outline(bytes, path, extension)
    })
    .expect("deep-stack worker")
}

fn admitted_outline(
    bytes: &[u8],
    path: &str,
    extension: Option<&str>,
) -> (octocode_engine::graph::GraphFactsDocument, String, usize) {
    let cancelled = || false;
    let mut budget = MapBudget::new(
        MapLimits::default(),
        super::super::extractor::whole_file_deadline(),
        &cancelled,
    );
    let source = AdmittedSource::from_bytes(bytes, path, &mut budget).expect("admitted");
    let digest = source.text_digest().to_owned();
    let before = octocode_engine::digest::hashed_bytes();
    let document =
        super::super::extract_declarations_of(&source, path, extension).expect("outline");
    let hashed = octocode_engine::digest::hashed_bytes() - before;
    (document, digest, hashed)
}

#[test]
fn an_outline_of_an_admitted_source_hashes_no_byte_again() {
    let sources: [(&[u8], &str, Option<&str>); 4] = [
        (
            b"pub fn run() -> u8 { 1 }\nstruct Row { cell: u8 }\n",
            "lib.rs",
            None,
        ),
        (b"def run():\n    return 1\n", "run.py", None),
        (
            b"export function run(): number { return 1; }\n",
            "run.ts",
            None,
        ),
        (
            b"export function run(): number { return 1; }\n",
            "run.txt",
            Some("ts"),
        ),
    ];
    for (bytes, path, extension) in sources {
        let (document, digest, hashed) = outline_after_admission(bytes, path, extension);
        assert!(!document.declarations.is_empty(), "{path}");
        assert_eq!(document.source_digest, digest, "{path}");
        assert_eq!(hashed, 0, "{path}");
    }
}

#[test]
fn a_decoded_source_is_named_by_the_digest_of_its_text() {
    // Latin-1: the text is not the bytes, so its digest is its own.
    let (document, digest, _) =
        outline_after_admission(b"fn caf\xe9() {}\nfn run() {}\n", "lib.rs", None);
    let text = "fn caf\u{e9}() {}\nfn run() {}\n";
    assert_eq!(digest, octocode_engine::digest::sha256(text.as_bytes()));
    assert_eq!(document.source_digest, digest);
}
