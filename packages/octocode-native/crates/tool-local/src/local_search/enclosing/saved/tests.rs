use super::super::{FRESH_OUTLINES, OUTLINES, outline_of};
use super::*;
use octocode_runtime_base::cache::{DiskCodec, JsonCodec};
use octocode_runtime_base::security::ContentSecurity;
use octocode_runtime_base::test_support::{BUILD_IDENTITY, Fixture};
use std::path::Path;

/// Identifiers no declaration kind or JSON key spells.
const NAMES: [&str; 4] = [
    "quokka_dispatcher",
    "MarmosetLedger",
    "lemur_balance",
    "PANGOLIN_LIMIT",
];

fn rust_source() -> String {
    format!(
        "pub fn {}() {{}}\n\npub struct {} {{\n    total: u64,\n}}\n\nimpl {} {{\n    fn {}(&self) -> u64 {{\n        self.total\n    }}\n}}\n\nconst {}: u64 = 9;\n",
        NAMES[0], NAMES[1], NAMES[1], NAMES[2], NAMES[3]
    )
}

fn fresh_outlines() -> usize {
    FRESH_OUTLINES.with(std::cell::Cell::get)
}

/// A declaration's kind, name, lines and positions.
type Row = (String, String, u32, u32, At, At, At, At);

fn rows(outline: &Outline) -> Vec<Row> {
    outline
        .declarations
        .iter()
        .map(|d| {
            (
                d.kind.as_str().to_owned(),
                d.name.as_str().to_owned(),
                d.line,
                d.end,
                d.from,
                d.to,
                d.name_from,
                d.name_end,
            )
        })
        .collect()
}

/// The values every entry under `dir` holds, decoded.
fn entry_values(dir: &Path) -> Vec<(Vec<u8>, serde_json::Value)> {
    std::fs::read_dir(dir)
        .expect("store")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "entry"))
        .map(|path| {
            let bytes = std::fs::read(path).expect("entry");
            let newline = bytes
                .iter()
                .position(|byte| *byte == b'\n')
                .expect("header");
            let value = CompressedCodec::<JsonCodec>::decode(&bytes[newline + 1..], u64::MAX)
                .expect("an OCZ1 value");
            (bytes, value)
        })
        .collect()
}

/// A process that has not outlined a text reads the outline an earlier one
/// saved: the same declarations, no parse. The entry spells no identifier
/// of the source, compressed or decoded.
#[test]
fn a_cold_outline_reads_the_saved_one_without_parsing_and_keeps_no_source_text() {
    let home = Fixture::new();
    let dir = home.0.join("structural-outlines");
    let security = ContentSecurity::new();
    for (file, text) in [
        ("lib.rs", rust_source()),
        (
            "notes.md",
            format!("# {}\n\ntext\n\n## {}\n\nmore\n", NAMES[1], NAMES[0]),
        ),
    ] {
        let source = home.0.join("src").join(file);
        let parsed = {
            let saved = SavedOutlines::new(dir.clone(), BUILD_IDENTITY);
            let before = fresh_outlines();
            let parsed = outline_of(text.as_bytes(), None, &source, &security, Some(&saved))
                .expect("an outline");
            assert_eq!(fresh_outlines(), before + 1, "{file} is parsed once");
            parsed
        };
        assert!(!parsed.declarations.is_empty(), "{file} declares");

        // A restarted process: nothing in memory.
        OUTLINES.evict(&octocode_engine::digest::sha256(text.as_bytes()));
        let restarted = SavedOutlines::new(dir.clone(), BUILD_IDENTITY);
        let before = fresh_outlines();
        let read = outline_of(text.as_bytes(), None, &source, &security, Some(&restarted))
            .expect("the saved outline");
        assert_eq!(fresh_outlines(), before, "{file} is read back, not parsed");
        assert_eq!(rows(&read), rows(&parsed));
        assert_eq!(read.sections, parsed.sections);
    }

    let entries = entry_values(&dir);
    assert_eq!(entries.len(), 2);
    for (bytes, value) in entries {
        let decoded = value.to_string();
        for name in NAMES {
            for held in [bytes.as_slice(), decoded.as_bytes()] {
                assert!(
                    memchr::memmem::find(held, name.as_bytes()).is_none(),
                    "{name} reached the disk"
                );
            }
        }
    }
}

/// An entry that does not fit its text (a name range past its end) is a
/// miss: the text is parsed, and its outline replaces the entry.
#[test]
fn a_saved_outline_that_does_not_fit_its_text_is_parsed_again() {
    let home = Fixture::new();
    let saved = SavedOutlines::new(home.0.join("structural-outlines"), BUILD_IDENTITY);
    let text = rust_source();
    let source = home.0.join("src/misfit.rs");
    let path = source.to_string_lossy().into_owned();
    let digest = octocode_engine::digest::sha256(text.as_bytes());
    let past_end = u32::try_from(text.len()).expect("small") + 1;
    let misfit = Compact {
        sections: false,
        spans: vec![Span {
            kind: "function".into(),
            line: 1,
            end: 1,
            from: (1, 0),
            to: (1, 1),
            name_from: (1, 0),
            name_end: (1, 1),
            name: (0, past_end),
        }]
        .into_boxed_slice(),
    };
    saved
        .store
        .put_confirmed(saved.key(&digest, &path), misfit, 1, UNUSED_RETENTION);
    assert!(saved.load(&digest, &path, &text).is_none());

    let before = fresh_outlines();
    let parsed = outline_of(
        text.as_bytes(),
        None,
        &source,
        &ContentSecurity::new(),
        Some(&saved),
    )
    .expect("an outline");
    assert_eq!(fresh_outlines(), before + 1);
    let reread = saved
        .load(&digest, &path, &text)
        .expect("the replaced entry");
    assert_eq!(rows(&reread), rows(&parsed));
}

/// Another build's grammars may outline the text otherwise: its entries
/// are not read.
#[test]
fn an_outline_saved_by_another_build_is_not_read() {
    let home = Fixture::new();
    let dir = home.0.join("structural-outlines");
    let text = rust_source();
    let source = home.0.join("src/built.rs");
    let path = source.to_string_lossy().into_owned();
    let digest = octocode_engine::digest::sha256(text.as_bytes());
    let outline = Outline::of(&text, &path).expect("an outline");
    SavedOutlines::new(dir.clone(), "another-build").save(&digest, &path, &text, &outline);
    assert!(
        SavedOutlines::new(dir.clone(), "another-build")
            .load(&digest, &path, &text)
            .is_some()
    );
    assert!(
        SavedOutlines::new(dir, BUILD_IDENTITY)
            .load(&digest, &path, &text)
            .is_none()
    );
}

/// An outline with a name its text does not spell, or one a parse cut
/// short, is not saved.
#[test]
fn only_whole_outlines_spelled_by_their_text_are_saved() {
    let home = Fixture::new();
    let dir = home.0.join("structural-outlines");
    let saved = SavedOutlines::new(dir.clone(), BUILD_IDENTITY);
    let text = rust_source();
    let path = home.0.join("src/kept.rs").to_string_lossy().into_owned();
    let digest = octocode_engine::digest::sha256(text.as_bytes());
    let mut outline = Outline::of(&text, &path).expect("an outline");

    outline.whole = false;
    saved.save(&digest, &path, &text, &outline);
    outline.whole = true;
    outline.declarations[0].name = "spelled_nowhere".into();
    saved.save(&digest, &path, &text, &outline);
    assert!(!dir.exists() || entry_values(&dir).is_empty());
    assert!(saved.load(&digest, &path, &text).is_none());
}

/// Without a store (memory storage, local results kept off disk, caching
/// off) nothing is read or written.
#[test]
fn without_a_store_nothing_is_saved() {
    let home = Fixture::new();
    let text = rust_source();
    let source = home.0.join("src/memory.rs");
    assert!(
        outline_of(
            text.as_bytes(),
            None,
            &source,
            &ContentSecurity::new(),
            None
        )
        .is_some()
    );
    assert!(
        std::fs::read_dir(&home.0)
            .expect("home")
            .flatten()
            .all(|entry| { entry.file_name() == "src" })
    );
}
