use super::*;
use octocode_runtime_base::execution::cancel::NeverCancel;

/// Each block reaches the file as it is built, so a section is never held
/// whole; the directory fills its reserved place last.
#[test]
fn a_blocked_section_writes_each_body_as_it_is_built() {
    let mut output = std::io::Cursor::new(Vec::new());
    let body = |first, count, bytes| blocks::Body {
        first,
        last: first + count - 1,
        count,
        bytes,
    };
    let mut section =
        BlockedSection::begin(&mut output, 8, 257, 1 << 20, &NeverCancel).expect("two blocks fit");
    let start = 8 + blocks::PREFIX + 2 * blocks::ENTRY;
    section.body(&body(0, 256, b"first")).expect("first block");
    assert_eq!(&section.output.get_ref()[start..], b"first");
    section
        .body(&body(256, 1, b"second"))
        .expect("second block");
    let mut table = Vec::new();
    let next = section.finish(b"NODE", &mut table).expect("finish");
    let bytes = output.into_inner();
    assert_eq!(&bytes[start..start + 11], b"firstsecond");
    assert_eq!(next as usize % 8, 0, "padded");
    assert_eq!(bytes.len() as u64, next);
    let section = &bytes[8..start + 11];
    let (rows, parsed) = blocks::parse(section, section.len() as u64).expect("directory");
    assert_eq!(rows, 257);
    assert_eq!(parsed.len(), 2);
    assert_eq!(
        parsed[1].offset,
        (blocks::PREFIX + 2 * blocks::ENTRY + 5) as u64
    );
    assert_eq!(
        table[20..],
        blocks::digest(b"NODE", section).expect("digest"),
        "the outer table commits to the directory"
    );
}

#[test]
fn a_block_past_the_snapshot_limit_never_reaches_the_file() {
    let limit = (blocks::PREFIX + blocks::ENTRY + 8) as u64;
    let mut output = std::io::Cursor::new(Vec::new());
    let mut section =
        BlockedSection::begin(&mut output, 0, 1, limit, &NeverCancel).expect("directory fits");
    let error = section
        .body(&blocks::Body {
            first: 0,
            last: 0,
            count: 1,
            bytes: &[1; 9],
        })
        .expect_err("over limit");
    assert_eq!(
        error.code,
        octocode_contract_types::ErrorCode::ScopeTooBroad
    );
    assert!(output.into_inner().is_empty());
}

#[test]
fn compressed_blocks_cannot_hide_oversized_encoded_bodies() {
    let limit = (blocks::PREFIX + blocks::ENTRY) as u64 * 16;
    let text = "x".repeat(limit as usize);
    let mut output = std::io::Cursor::new(Vec::new());
    let mut section =
        BlockedSection::begin(&mut output, 0, 1, limit, &NeverCancel).expect("directory fits");
    // The string itself fits; its front-coding varints push the raw
    // encoded body beyond the bound that the reader can inflate.
    let error = blocks::string_blocks(&[text], &mut |body| section.sealed(b"STRE", body))
        .expect_err("compression cannot make an unreadable raw body publishable");
    assert_eq!(
        error.code,
        octocode_contract_types::ErrorCode::ScopeTooBroad
    );
    assert!(output.into_inner().is_empty());
}

#[test]
fn snapshot_write_limit_includes_padding_before_writing() {
    let limit = LIMITS.snapshot_bytes as u64;
    let mut output = Vec::new();
    assert_eq!(
        write_section(&mut output, limit - 8, &[1], limit, &NeverCancel).expect("last block"),
        limit
    );
    assert_eq!(output, [1, 0, 0, 0, 0, 0, 0, 0]);
    for (offset, bytes) in [(limit, &[1][..]), (limit - 8, &[1; 9][..])] {
        let error = write_section(&mut output, offset, bytes, limit, &NeverCancel)
            .expect_err("over-limit block");
        assert_eq!(
            error.code,
            octocode_contract_types::ErrorCode::ScopeTooBroad
        );
        assert_eq!(output.len(), 8, "rejected bytes never reach the writer");
    }
    assert!(
        checked_end(limit - 1, 1, limit).is_err(),
        "padding is bounded"
    );
    assert!(
        checked_end(u64::MAX, 1, limit).is_err(),
        "offset cannot wrap"
    );
    assert!(
        checked_end(0, usize::MAX, limit).is_err(),
        "length cannot wrap"
    );
    assert_eq!(
        checked_end(limit, 0, limit).expect("empty section"),
        (limit, 0)
    );
}

#[test]
fn streaming_fdig_fcmp_and_entr_sections_match_collected_varints_byte_for_byte() {
    let mut tables = GraphTables {
        strings: [
            "src/a.rs",
            "src/b.rs",
            "rust",
            "digest_a",
            "digest_b",
            "crates/core",
            "core",
            "cargo;library",
            "main_fn",
            "bin_target",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Strings>(),
        nodes: vec![
            NodeRec {
                kind: NodeKind::File,
                flags: 0,
                key: 0,
                name: 0,
                detail: 2,
                file: 0,
                parent: NONE,
                line: NONE,
                end_line: NONE,
            },
            NodeRec {
                kind: NodeKind::File,
                flags: 0,
                key: 1,
                name: 1,
                detail: 2,
                file: 1,
                parent: NONE,
                line: NONE,
                end_line: NONE,
            },
        ],
        out_offsets: vec![0, 0, 0],
        in_offsets: vec![0, 0, 0],
        key_index: vec![0, 1],
        name_index: vec![0, 1],
        digests: vec![(0, 3), (1, 4)],
        components: vec![(0, 5, 6, 7), (1, 5, 6, 7)],
        entries: vec![(0, 8), (1, 9)],
        ..Default::default()
    };
    tables.sources = super::super::evidence_tests::origins_fixture(&[(0, 4)]);

    let encoder = Encoder::new(&tables);
    let mut scratch = Vec::new();

    encode_varints_into(
        &mut scratch,
        tables.digests.len() * 2,
        tables
            .digests
            .iter()
            .flat_map(|(node, digest)| [*node, encoder.sid(*digest)]),
    );
    let expected_fdig = varints(
        &tables
            .digests
            .iter()
            .flat_map(|(node, digest)| [*node, encoder.sid(*digest)])
            .collect::<Vec<_>>(),
    );
    assert_eq!(scratch, expected_fdig);

    encode_varints_into(
        &mut scratch,
        tables.components.len() * 4,
        tables
            .components
            .iter()
            .flat_map(|(node, dir, name, meta)| {
                [
                    *node,
                    encoder.sid(*dir),
                    encoder.sid(*name),
                    encoder.sid(*meta),
                ]
            }),
    );
    let expected_fcmp = varints(
        &tables
            .components
            .iter()
            .flat_map(|(node, dir, name, meta)| {
                [
                    *node,
                    encoder.sid(*dir),
                    encoder.sid(*name),
                    encoder.sid(*meta),
                ]
            })
            .collect::<Vec<_>>(),
    );
    assert_eq!(scratch, expected_fcmp);

    encode_varints_into(
        &mut scratch,
        tables.entries.len() * 2,
        tables
            .entries
            .iter()
            .flat_map(|(node, rule)| [*node, encoder.sid(*rule)]),
    );
    let expected_entr = varints(
        &tables
            .entries
            .iter()
            .flat_map(|(node, rule)| [*node, encoder.sid(*rule)])
            .collect::<Vec<_>>(),
    );
    assert_eq!(scratch, expected_entr);

    let (snapshot_bytes, snapshot_digest) =
        encode_with(&encoder, &NeverCancel).expect("encode snapshot");
    let (decoded, decoded_digest) =
        super::super::reader::decode(&snapshot_bytes).expect("decode snapshot");
    assert_eq!(snapshot_digest, decoded_digest);
    assert_eq!(decoded.digests.len(), 2);
    assert_eq!(decoded.components.len(), 2);
    assert_eq!(decoded.entries.len(), 2);
    let str_at = |id: u32| decoded.strings.get(usize::try_from(id).unwrap());
    assert_eq!(str_at(decoded.digests[0].1), Some("digest_a"));
    assert_eq!(str_at(decoded.digests[1].1), Some("digest_b"));
    assert_eq!(str_at(decoded.components[0].1), Some("crates/core"));
    assert_eq!(str_at(decoded.components[0].2), Some("core"));
    assert_eq!(str_at(decoded.components[0].3), Some("cargo;library"));
    assert_eq!(str_at(decoded.entries[0].1), Some("main_fn"));
    assert_eq!(str_at(decoded.entries[1].1), Some("bin_target"));
}

#[test]
fn blocked_section_parallel_wave_matches_immediate_body_sealing_byte_for_byte() {
    let rows = blocks::ROWS * 20 + 17;
    let texts: Vec<String> = (0..rows)
        .map(|idx| format!("src/pkg_{idx:04}/module_{idx:04}.ts::call_site({idx})"))
        .collect();
    let limit = LIMITS.snapshot_bytes as u64;

    // Parallel BlockedSection::sealed path (21 blocks -> parallel DEFLATE sealing).
    let mut par_cursor = std::io::Cursor::new(Vec::new());
    let mut par_table = Vec::new();
    let mut par_section =
        BlockedSection::begin(&mut par_cursor, 0, texts.len(), limit, &NeverCancel)
            .expect("begin par");
    blocks::string_blocks(&texts, &mut |body| par_section.sealed(b"STRE", body))
        .expect("par string_blocks");
    let par_end = par_section
        .finish(b"STRE", &mut par_table)
        .expect("par finish");

    // Sequential reference path writing each sealed block immediately via `section.body`.
    let mut seq_cursor = std::io::Cursor::new(Vec::new());
    let mut seq_table = Vec::new();
    let mut seq_section =
        BlockedSection::begin(&mut seq_cursor, 0, texts.len(), limit, &NeverCancel)
            .expect("begin seq");
    blocks::string_blocks(&texts, &mut |body| {
        let stored = blocks::seal(b"STRE", body.bytes, limit)?;
        seq_section.body(&blocks::Body {
            bytes: &stored,
            ..body
        })
    })
    .expect("seq string_blocks");
    let seq_end = seq_section
        .finish(b"STRE", &mut seq_table)
        .expect("seq finish");

    assert_eq!(par_end, seq_end);
    assert_eq!(par_table, seq_table);
    assert_eq!(par_cursor.into_inner(), seq_cursor.into_inner());
}

#[test]
fn encoder_topology_tables_matches_decoded_topology_and_deduplicates_strings() {
    let mut tables = GraphTables {
        strings: [
            "src/a.rs",
            "src/b.rs",
            "rust",
            "digest_a",
            "digest_b",
            "crates/core",
            "core",
            "cargo;library",
            "main_fn",
            "bin_target",
            "import",
            "src/a.rs", // duplicate record string (e.g. after redaction)
            "ev_only_occ",
            "digest_a", // duplicate colliding across STRS and STRE
            "graph-analysis:1/facts:1",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Strings>(),
        nodes: vec![
            NodeRec {
                kind: NodeKind::File,
                flags: 0,
                key: 0,
                name: 11,
                detail: 2,
                file: 0,
                parent: NONE,
                line: NONE,
                end_line: NONE,
            },
            NodeRec {
                kind: NodeKind::File,
                flags: 0,
                key: 1,
                name: 1,
                detail: 2,
                file: 1,
                parent: NONE,
                line: NONE,
                end_line: NONE,
            },
        ],
        edges: vec![EdgeRec {
            src: 0,
            dst: 1,
            kind: EdgeKind::Imports,
            confidence: Confidence::High,
            detail: 10,
            line: 1,
            test: false,
        }],
        witnesses: vec![WitnessRec {
            edge: EdgeRec {
                src: 0,
                dst: 1,
                kind: EdgeKind::Imports,
                confidence: Confidence::High,
                detail: 10,
                line: 1,
                test: false,
            },
            provenance: ProvenanceRec {
                source_digest: 13,
                source_start: NONE,
                source_end: NONE,
                source_origin: NONE,
                derivation_version: 14,
            },
            argument: NONE,
            occurrence: 12,
            import_kind: NONE,
        }],
        digests: vec![(0, 3), (1, 4)],
        components: vec![(0, 5, 6, 7), (1, 5, 6, 7)],
        entries: vec![(0, 8), (1, 9)],
        ..Default::default()
    };
    tables.sources = super::super::evidence_tests::origins_fixture(&[(0, 3), (1, 4)]);
    tables.index();

    let encoder = Encoder::new(&tables);
    let in_mem = encoder.topology_tables();
    let dir = tempfile::tempdir().expect("tempdir");
    let graph_path = dir.path().join("graph.bin");
    let (_, digest, built_topo) =
        write_for_publish(&tables, &graph_path, &LIMITS, &NeverCancel, true).expect("publish");
    let built_topo = built_topo.expect("topology built");
    let mut reader = SnapshotReader::open(&graph_path, &digest, &NeverCancel).expect("open reader");
    let decoded = reader
        .topology_tables(&NeverCancel)
        .expect("decode topology");

    for actual in [&in_mem, &built_topo] {
        assert_eq!(actual.strings, decoded.strings);
        assert_eq!(actual.nodes, decoded.nodes);
        assert_eq!(actual.edges, decoded.edges);
        assert_eq!(actual.out_offsets, decoded.out_offsets);
        assert_eq!(actual.in_offsets, decoded.in_offsets);
        assert_eq!(actual.in_edges, decoded.in_edges);
        assert_eq!(actual.key_index, decoded.key_index);
        assert_eq!(actual.name_index, decoded.name_index);
        assert_eq!(actual.diagnostics, decoded.diagnostics);
        assert_eq!(actual.digests, decoded.digests);
        assert_eq!(actual.stamps, decoded.stamps);
        assert_eq!(actual.components, decoded.components);
        assert_eq!(actual.entries, decoded.entries);
    }
}
