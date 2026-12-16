use std::path::PathBuf;

use super::*;

fn sample_stamp(seed: u64) -> SourceStamp {
    SourceStamp {
        size: seed * 100,
        modified_ns: seed * 1_000_000,
        changed_ns: seed * 1_000_001,
        inode: seed + 10,
    }
}

#[test]
fn subtree_pack_roundtrips_all_filter_kinds_and_validates_crc_and_bounds() {
    let groups = vec![
        SubtreeDirEntries {
            dir: PathBuf::from("/workspace/crates/alpha/src"),
            entries: vec![
                PersistedFileIndex {
                    file_name: "lib.rs".into(),
                    stamp: sample_stamp(1),
                    ascii_only: true,
                    judged_masked: Some(0),
                    line_count: Some(42),
                    sha256: Some([0x22; 32]),
                    filter: PersistedFilter::Sorted(vec![11, 29, 901].into_boxed_slice()),
                },
                PersistedFileIndex {
                    file_name: "medium.rs".into(),
                    stamp: sample_stamp(2),
                    ascii_only: false,
                    judged_masked: None,
                    line_count: Some(400),
                    sha256: None,
                    filter: PersistedFilter::Bloom1K(Box::new([0x1234_5678_9ABC_DEF0; 128])),
                },
            ],
        },
        SubtreeDirEntries {
            dir: PathBuf::from("/workspace/crates/alpha/tests"),
            entries: vec![
                PersistedFileIndex {
                    file_name: "integration.rs".into(),
                    stamp: sample_stamp(3),
                    ascii_only: true,
                    judged_masked: Some(2),
                    line_count: None,
                    sha256: Some([0xFE; 32]),
                    filter: PersistedFilter::Bloom4K(Box::new([0xCAFE_BABE_0000_0001; 512])),
                },
                PersistedFileIndex {
                    file_name: "generated.rs".into(),
                    stamp: sample_stamp(4),
                    ascii_only: true,
                    judged_masked: Some(0),
                    line_count: Some(18_000),
                    sha256: Some([0x77; 32]),
                    filter: PersistedFilter::Bloom16K(Box::new([0xDEAD_BEEF_F00D_CAFE; 2048])),
                },
            ],
        },
    ];

    let bytes = encode_subtree_pack(&groups).expect("encode subtree pack");

    // Verify unaligned slices still parse zero-copy cleanly.
    let mut unaligned = Vec::with_capacity(bytes.len() + 3);
    unaligned.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
    unaligned.extend_from_slice(&bytes);
    let view = PackView::parse(&unaligned[3..]).expect("zero-copy view on unaligned slice");
    assert_eq!(view.dirs().len(), 2);
    assert_eq!(view.entries().len(), 4);

    let decoded = decode_subtree_pack(&unaligned[3..]).expect("decode subtree pack");
    assert_eq!(decoded, groups);

    // Payload bit-flip is caught by crc32fast.
    let mut corrupted = bytes.clone();
    let last = corrupted.len() - 1;
    corrupted[last] ^= 0x01;
    assert!(PackView::parse(&corrupted).is_none());
    assert!(decode_subtree_pack(&corrupted).is_none());

    // Truncation is rejected cleanly.
    assert!(PackView::parse(&bytes[..bytes.len() - 1]).is_none());
    assert!(PackView::parse(&bytes[..20]).is_none());

    // Bad magic / version is rejected cleanly.
    let mut bad_magic = bytes;
    bad_magic[4] = 0x01;
    assert!(PackView::parse(&bad_magic).is_none());
}
