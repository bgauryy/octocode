use super::*;
use crate::cache::{CacheClass, CacheConfig, CacheKey, Store};
use serde_json::{Value, json};

const LIMIT: u64 = u32::MAX as u64;

type Codec = CompressedCodec<JsonCodec>;

/// A language-server `documentSymbol` answer of `count` symbols, each with
/// a child, the shape `cache/lsp-symbols-v3` keeps.
fn symbols(count: u32) -> Value {
    let range = |line: u32, end: u32| {
        json!({
            "start": {"line": line, "character": 4},
            "end": {"line": end, "character": 5},
        })
    };
    Value::Array(
        (0..count)
            .map(|index| {
                let line = index * 12;
                json!({
                    "name": format!("handler_{index}"),
                    "detail": "fn(&self, request: &Request) -> Result<Response, Error>",
                    "kind": 12,
                    "range": range(line, line + 10),
                    "selectionRange": range(line, line),
                    "children": [{
                        "name": format!("inner_{index}"),
                        "kind": 13,
                        "range": range(line + 2, line + 3),
                        "selectionRange": range(line + 2, line + 2),
                        "children": [],
                    }],
                })
            })
            .collect(),
    )
}

fn decode(framed: &[u8], limit: u64) -> Option<Value> {
    Codec::decode(framed, limit)
}

fn frame_flags(framed: &[u8]) -> u8 {
    framed[MAGIC.len()]
}

#[test]
fn a_symbol_outline_is_at_least_three_times_smaller_than_its_json() {
    let value = json!({"answer": symbols(100)});
    let raw = <JsonCodec as DiskCodec<Value>>::encode(&value, LIMIT).unwrap();
    let framed = Codec::encode(&value, LIMIT).unwrap();
    let ratio = raw.len() as f64 / framed.len() as f64;
    assert_eq!(frame_flags(&framed), DEFLATE);
    assert!(ratio >= 3.0, "only {ratio:.2}x smaller");
    assert_eq!(decode(&framed, LIMIT), Some(value));
    // The memory tier charges what the value inflates to.
    assert_eq!(
        <Codec as DiskCodec<Value>>::decoded_bytes(&framed),
        raw.len()
    );
}

#[test]
fn small_or_incompressible_values_are_kept_raw_and_round_trip() {
    let small = json!(7);
    let framed = Codec::encode(&small, LIMIT).unwrap();
    assert_eq!(frame_flags(&framed), RAW);
    assert_eq!(framed.len(), HEADER_BYTES + b"7".len());
    assert_eq!(decode(&framed, LIMIT), Some(small));

    // Digest text: no repeats DEFLATE can find.
    let noise = Value::String(
        (0..64u32)
            .map(|seed| octocode_engine::digest::sha256(&seed.to_le_bytes()))
            .collect(),
    );
    let raw = <JsonCodec as DiskCodec<Value>>::encode(&noise, LIMIT).unwrap();
    let framed = Codec::encode(&noise, LIMIT).unwrap();
    assert!(framed.len() <= HEADER_BYTES + raw.len());
    assert_eq!(decode(&framed, LIMIT), Some(noise));
}

/// Every damaged frame reads as a miss, never as another value.
#[test]
fn a_damaged_frame_decodes_as_a_miss() {
    let value = json!({"answer": symbols(20)});
    let framed = Codec::encode(&value, LIMIT).unwrap();
    assert_eq!(frame_flags(&framed), DEFLATE);

    for index in 0..framed.len() {
        let mut flipped = framed.clone();
        flipped[index] ^= 0x01;
        let decoded = decode(&flipped, LIMIT);
        if index < HEADER_BYTES {
            assert_eq!(
                decoded, None,
                "a flipped header bit at byte {index} decoded"
            );
        } else {
            // A bit DEFLATE never reads (the last byte's padding) changes
            // nothing; every other one is caught.
            assert!(
                decoded.is_none() || decoded.as_ref() == Some(&value),
                "a flipped bit at byte {index} decoded another value"
            );
        }
    }
    let middle = HEADER_BYTES + (framed.len() - HEADER_BYTES) / 2;
    let mut flipped = framed.clone();
    flipped[middle] ^= 0x01;
    assert_eq!(decode(&flipped, LIMIT), None);
    for len in 0..framed.len() {
        assert_eq!(decode(&framed[..len], LIMIT), None, "{len} bytes decoded");
    }
    let mut trailing = framed.clone();
    trailing.push(0);
    assert_eq!(decode(&trailing, LIMIT), None);

    let raw = Codec::encode(&json!("short"), LIMIT).unwrap();
    assert_eq!(frame_flags(&raw), RAW);
    let mut flipped = raw.clone();
    *flipped.last_mut().unwrap() ^= 0x01;
    assert_eq!(decode(&flipped, LIMIT), None);

    // The inner codec's own bytes, unframed.
    let json = <JsonCodec as DiskCodec<Value>>::encode(&value, LIMIT).unwrap();
    assert_eq!(decode(&json, LIMIT), None);
}

/// The store's budget bounds the inflated value on both sides: no frame
/// claims or writes more than the store would accept.
#[test]
fn values_over_the_budget_are_neither_written_nor_read() {
    let value = json!({"answer": symbols(20)});
    let raw = <JsonCodec as DiskCodec<Value>>::encode(&value, LIMIT).unwrap();
    let below = raw.len() as u64 - 1;
    assert_eq!(Codec::encode(&value, below), None);
    let framed = Codec::encode(&value, raw.len() as u64).unwrap();
    assert!((framed.len() as u64) < below, "the frame itself fits");
    assert_eq!(decode(&framed, below), None);
    assert_eq!(decode(&framed, raw.len() as u64), Some(value));
}

fn key() -> CacheKey {
    CacheKey {
        namespace: "compressed".into(),
        scope: String::new(),
        resource: "outline".into(),
    }
}

/// A corrupt `.entry` file is a miss the store recovers from: the next
/// write replaces it and reads back.
#[test]
fn a_corrupt_entry_file_is_a_store_miss() {
    let dir = tempfile::tempdir().unwrap();
    let store: Store<Value, Codec> =
        Store::new(CacheConfig::derived(), Some(dir.path().to_owned()));
    let value = json!({"answer": symbols(20)});
    let retained = CacheClass::Idle {
        ttl: std::time::Duration::from_secs(60),
    };
    assert!(store.put_confirmed(key(), value.clone(), 1, retained).1);
    let [file] = crate::cache::tests::entry_files(dir.path())
        .try_into()
        .unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let last = bytes.len() - 1;
    let mut corrupt = bytes.clone();
    corrupt[last] ^= 0x01;
    std::fs::write(&file, corrupt).unwrap();
    store.clear_memory();
    assert!(store.get(&key()).is_none());

    assert!(store.put_confirmed(key(), value.clone(), 1, retained).1);
    store.clear_memory();
    assert_eq!(
        store.get(&key()).map(|hit| (*hit.value).clone()),
        Some(value)
    );
}

/// A scan of the home for text a test wrote reads compressed entries
/// inflated ([`crate::test_support::stored_bytes`]): the copy DEFLATE hides
/// is found, and a file with no frame reads as it is.
#[test]
fn a_home_scan_finds_text_in_compressed_entries() {
    let dir = tempfile::tempdir().unwrap();
    let store: Store<Value, Codec> =
        Store::new(CacheConfig::derived(), Some(dir.path().to_owned()));
    let marker = "plainmarkerinsideadeflatedentry";
    let value = json!({"answer": symbols(20), "marker": marker});
    let retained = CacheClass::Idle {
        ttl: std::time::Duration::from_secs(60),
    };
    assert!(store.put_confirmed(key(), value, 1, retained).1);
    let [file] = crate::cache::tests::entry_files(dir.path())
        .try_into()
        .unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let holds = |bytes: &[u8]| bytes.windows(marker.len()).any(|w| w == marker.as_bytes());
    assert!(!holds(&bytes), "the entry is deflated");
    assert!(holds(&crate::test_support::stored_bytes(bytes)));
    let plain = b"no frame here\nplainmarkerinsideadeflatedentry".to_vec();
    assert_eq!(crate::test_support::stored_bytes(plain.clone()), plain);
}
