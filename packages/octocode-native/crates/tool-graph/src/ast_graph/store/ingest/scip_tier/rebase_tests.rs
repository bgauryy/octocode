use super::*;

fn field(number: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, number << 3 | 2);
    put_varint(&mut out, payload.len() as u64);
    out.extend_from_slice(payload);
    out
}

pub(crate) fn index_of(paths: &[&str]) -> Vec<u8> {
    let mut out = field(1, &[]);
    for path in paths {
        out.extend(field(2, &field(1, path.as_bytes())));
    }
    out
}

#[test]
fn a_member_crate_scope_reads_the_workspace_index_by_scope_relative_paths() {
    let root = std::path::Path::new("/ws");
    let scope = std::path::Path::new("/ws/crates/a");
    assert_eq!(scope_prefix(root, scope).as_deref(), Ok("crates/a"));
    assert_eq!(scope_prefix(root, root).as_deref(), Ok(""));

    let bytes = index_of(&["crates/a/src/lib.rs", "crates/b/src/lib.rs", "Cargo.toml"]);
    let rebased = rebase(&bytes, "crates/a").expect("rebase");
    let index = ScipIndex::parse(&rebased).expect("parse");
    assert!(
        index.has_document("src/lib.rs"),
        "the scope's file keeps its graph key"
    );
    assert!(!index.has_document("crates/a/src/lib.rs"));
    assert!(
        !index.has_document("crates/b/src/lib.rs"),
        "outside the scope: skipped"
    );
    // A scope that is the SCIP root changes nothing.
    assert_eq!(rebase(&bytes, "").expect("rebase"), bytes);
    assert!(
        rebase(&[0x12, 0x7f], "crates/a").is_err(),
        "a truncated index is an error"
    );
}

#[test]
fn rebase_rejects_64bit_varint_and_length_overflow_without_panicking() {
    // 10-byte varint with shift == 63 and value == 2 (overflows u64).
    let varint_overflow_val = [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
    assert!(
        varint(&varint_overflow_val, &mut 0).is_err(),
        "byte 10 with value > 1 must be rejected"
    );
    // 10-byte varint with shift == 63 and continuation bit set (0x81).
    let varint_overflow_cont = [
        0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x81, 0x00,
    ];
    assert!(
        varint(&varint_overflow_cont, &mut 0).is_err(),
        "byte 10 with continuation bit set must be rejected"
    );
    // Valid u64::MAX varint (byte 10 == 0x01) still decodes.
    let varint_max = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
    assert_eq!(varint(&varint_max, &mut 0), Ok(u64::MAX));

    // Length-delimited field with len = u64::MAX (`at + len` would wrap/overflow).
    let mut huge_len = vec![2 << 3 | 2];
    huge_len.extend_from_slice(&varint_max);
    assert!(
        rebase(&huge_len, "crates/a").is_err(),
        "length overflow must return Err, never panic/wrap"
    );
    // Fixed-64 / fixed-32 wire types truncated at end.
    assert!(rebase(&[1 << 3 | 1, 0x00, 0x01], "crates/a").is_err());
    assert!(rebase(&[1 << 3 | 5, 0x00, 0x01], "crates/a").is_err());
}
