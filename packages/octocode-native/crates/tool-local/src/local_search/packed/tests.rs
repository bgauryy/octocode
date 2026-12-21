use super::*;
use octocode_engine::types::{SearchedSource, TextSearchFile, TextSearchMatch};
use std::time::{Duration, SystemTime};

fn hit(line: u32, value: &str) -> TextSearchMatch {
    TextSearchMatch {
        deferred: None,
        line,
        // Values that start before their match (context joined), and at it.
        first_line: line - (line % 3).min(line.saturating_sub(1)),
        last_line: line.is_multiple_of(5).then_some(line + 2),
        column: line * 3,
        byte_offset: line * 5,
        match_len: line * 2 + 1,
        value: value.to_owned(),
        value_digest: TextSearchMatch::digest_of(value),
        rank: Some(line % 4),
        // Windows of long lines among whole-line rows, one starting at byte 0.
        window_start: line.is_multiple_of(7).then(|| line.saturating_sub(7)),
    }
}

fn assert_same(left: &TextSearchResult, right: &TextSearchResult) {
    assert_eq!(left.files.len(), right.files.len());
    for (a, b) in left.files.iter().zip(&right.files) {
        assert_eq!(
            (&a.path, a.match_count, &a.term_counts, a.source),
            (&b.path, b.match_count, &b.term_counts, b.source)
        );
        assert_eq!(a.matches.len(), b.matches.len());
        for (x, y) in a.matches.iter().zip(&b.matches) {
            assert_eq!(
                (
                    x.line,
                    x.first_line,
                    x.last_line,
                    x.column,
                    x.byte_offset,
                    x.match_len,
                    &x.value,
                    x.value_digest,
                    x.window_start,
                ),
                (
                    y.line,
                    y.first_line,
                    y.last_line,
                    y.column,
                    y.byte_offset,
                    y.match_len,
                    &y.value,
                    y.value_digest,
                    y.window_start,
                )
            );
        }
    }
    assert_eq!(left.stats.match_count, right.stats.match_count);
    assert_eq!(left.stats.cap_reasons, right.stats.cap_reasons);
}

/// `rank` is not packed: decoded rows carry `None`, and a scan whose rows
/// differ only by rank packs to identical bytes, one raw byte per row less
/// than when each row stored its rank (a one-byte LEB128 optional).
#[test]
fn rank_is_not_stored_in_a_packed_scan() {
    let scan = |rank: fn(u32) -> Option<u32>| TextSearchResult {
        files: vec![TextSearchFile {
            sort_time: None,
            term_counts: vec![],
            path: "/repo/a.rs".into(),
            match_count: 1000,
            counted: Default::default(),
            matches: (1..=1000u32)
                .map(|n| {
                    let mut row = hit(n, &format!("needle {n}"));
                    row.rank = rank(n);
                    row
                })
                .collect(),
            source: None,
        }],
        stats: TextSearchStats::default(),
    };
    let ranked = scan(|n| Some(n % 4));
    let unranked = scan(|_| None);
    let packed = Packed::pack(&ranked, usize::MAX, usize::MAX).expect("packed");
    let bare = Packed::pack(&unranked, usize::MAX, usize::MAX).expect("packed");
    assert_eq!(packed.raw_len, bare.raw_len);
    let decoded = packed.unpack().expect("unpacked");
    assert!(
        decoded.files[0]
            .matches
            .iter()
            .all(|row| row.rank.is_none())
    );
    assert_same(&decoded, &ranked);
    // Each row stored its rank as one optional byte before this format.
    let rows = ranked.files[0].matches.len();
    assert_eq!(rows, 1000);
    let mut stored = Writer::new(Vec::new(), usize::MAX);
    for row in &ranked.files[0].matches {
        stored
            .number(row.rank.map_or(0, |n| u64::from(n) + 1))
            .expect("rank");
    }
    assert_eq!(stored.written(), rows);
}

/// Every field of every file comes back exactly, multibyte text,
/// empty values, times either side of the epoch and absent ones
/// included, and the packed bytes are smaller than the values.
#[test]
fn a_packed_scan_unpacks_to_the_same_scan() {
    let line = "fn needle(x: u32) -> u32 { x + 1 } // 中文 ✓".repeat(3);
    let files = (0..200u32)
        .map(|n| TextSearchFile {
            sort_time: None,
            term_counts: (0..n % 4).map(|term| n + term).collect(),
            path: format!("/repo/src/module_{n}/file.rs"),
            match_count: n,
            counted: Default::default(),
            matches: (0..n % 7)
                .map(|l| hit(l, if l == 1 { "" } else { &line }))
                .collect(),
            source: match n % 3 {
                0 => None,
                1 => Some(SearchedSource {
                    size: u64::from(n) << 40,
                    modified: Some(SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, n)),
                    digest: [n as u8; 32],
                    lines: Some(n),
                }),
                _ => Some(SearchedSource {
                    size: 0,
                    modified: SystemTime::UNIX_EPOCH.checked_sub(Duration::new(5, 7)),
                    digest: [7; 32],
                    lines: None,
                }),
            },
        })
        .collect::<Vec<_>>();
    let scan = TextSearchResult {
        files,
        stats: TextSearchStats {
            match_count: Some(600),
            cap_reasons: vec![octocode_engine::types::CapReason::MaxFileSize],
            ..Default::default()
        },
    };
    let packed = Packed::pack(&scan, usize::MAX, usize::MAX).expect("packed");
    assert_same(&packed.unpack().expect("unpacked"), &scan);
    let values = scan
        .files
        .iter()
        .flat_map(|file| &file.matches)
        .map(|hit| hit.value.len())
        .sum::<usize>();
    assert!(
        packed.weight() * 5 < values,
        "{} vs {values}",
        packed.weight()
    );
    // Past the unpacked bound nothing is packed.
    assert!(Packed::pack(&scan, packed.raw_len - 1, usize::MAX).is_none());
    assert!(Packed::pack(&scan, packed.raw_len, usize::MAX).is_some());
    // Past the packed bound nothing is packed either.
    assert!(Packed::pack(&scan, usize::MAX, packed.bytes.len() - 1).is_none());
    assert!(Packed::pack(&scan, usize::MAX, packed.bytes.len()).is_some());
}

#[test]
fn compact_classes_store_an_oversized_scan_and_preserve_all_duplicate_relations() {
    let mut scan = TextSearchResult {
        files: vec![TextSearchFile {
            sort_time: None,
            term_counts: Vec::new(),
            path: "/dense.txt".into(),
            match_count: 150_000,
            counted: Default::default(),
            matches: (0..150_000)
                .map(|n| {
                    let mut hit = hit(n, &format!("needle {n} {}", "x".repeat(200)));
                    hit.value_digest = <sha2::Sha256 as sha2::Digest>::digest(
                        (n - u32::from(n % 10 == 9)).to_le_bytes(),
                    )
                    .into();
                    hit
                })
                .collect(),
            source: None,
        }],
        stats: Default::default(),
    };
    // Between the compact payload and the old one, whatever a stored scan may
    // keep: this is about what compaction fits, not about that budget.
    let cap = 4 * 1024 * 1024;
    assert!(
        Packed::pack(&scan, 64 * 1024 * 1024, cap).is_none(),
        "old payload exceeds cap"
    );
    for hit in &mut scan.files[0].matches {
        hit.deferred = Some(300);
        hit.value.clear();
    }
    let packed =
        Packed::pack(&scan, 64 * 1024 * 1024, cap).expect("compact payload within unchanged cap");
    let unpacked = packed.unpack().expect("unpack");
    assert_eq!(unpacked.files[0].matches.len(), 150_000);
    for (index, hit) in unpacked.files[0].matches.iter().enumerate() {
        assert_eq!(hit.line as usize, index);
        assert_eq!(hit.deferred, Some(300));
        assert!(hit.value.is_empty());
        assert_eq!(
            hit.value_digest[..8],
            ((index / 10 * 9 + (index % 10).min(8)) as u64).to_le_bytes()
        );
    }
    assert!(Encoded::encode_checked(&scan, usize::MAX, &|| true).is_none());
    let encoded = Encoded::encode_checked(&scan, usize::MAX, &|| false).expect("encoded");
    assert!(encoded.sourced_files(&|| true).is_none());
    assert!(encoded.deflate_checked(usize::MAX, &|| true).is_none());
    assert!(packed.unpack_checked(&|| true).is_none());
}

#[test]
fn an_empty_scan_packs() {
    let scan = TextSearchResult {
        files: Vec::new(),
        stats: TextSearchStats::default(),
    };
    let packed = Packed::pack(&scan, 0, usize::MAX).expect("packed");
    assert!(packed.unpack().expect("unpacked").files.is_empty());
}

/// A seekable scan of many small entries (one-row pages) shares its
/// deflate streams: the compressors it starts grow with its raw bytes, not
/// with its entries, and every entry still reads back alone.
#[test]
fn small_entries_share_deflate_streams() {
    let rows = 4_000u32;
    let file = TextSearchFile {
        sort_time: None,
        term_counts: Vec::new(),
        path: "/repo/src/dense.rs".into(),
        match_count: rows,
        counted: Default::default(),
        matches: (1..=rows)
            .map(|line| hit(line, "let needle = 1;"))
            .collect(),
        source: None,
    };
    let mut writer = FrameWriter::new(1, usize::MAX);
    for row in 0..rows {
        let at = row as usize;
        let facts = super::super::page_view::EntryFacts {
            total: rows,
            start: row,
            end: row + 1,
            neighbours: Vec::new(),
        };
        writer
            .entry(
                (0, &file),
                &file.matches[at..=at],
                &facts,
                (&[], false),
                &|| false,
            )
            .expect("entry");
    }
    let index = PageIndex {
        starts: (0..rows).collect::<Vec<_>>().into_boxed_slice(),
        total_files: 1,
        total_rows: rows,
    };
    let encoded = writer.finish(index, TextSearchStats::default());
    let raw = encoded.raw.len();
    let before = streams_on_this_thread();
    let packed = encoded
        .deflate_checked(usize::MAX, &|| false)
        .expect("packed");
    let started = streams_on_this_thread() - before;
    assert!(
        started <= raw / STREAM_RAW_BYTES + 1,
        "{started} deflate streams for {rows} entries of {raw} raw bytes"
    );
    for row in [0, rows / 2, rows - 1] {
        let entry = packed.entry(row, &|| false).expect("entry");
        assert_eq!(entry.file.path, file.path);
        assert_eq!(entry.file.matches.len(), 1);
        assert_eq!(entry.file.matches[0].line, file.matches[row as usize].line);
        assert_eq!((entry.facts.start, entry.facts.end), (row, row + 1));
    }
}
