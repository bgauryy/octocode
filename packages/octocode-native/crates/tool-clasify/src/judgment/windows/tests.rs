use super::*;

#[test]
fn a_window_is_known_only_past_its_smallest_refusal_and_largest_take() {
    let (endpoint, model) = ("http://windows.test/a", "m");
    assert!(!refuses(endpoint, model, false, 1_000_000));
    took(endpoint, model, false, 100, 1, None);
    refused(endpoint, model, false, 900);
    refused(endpoint, model, false, 500);
    // Between the bounds the provider is asked.
    assert!(!refuses(endpoint, model, false, 499));
    assert!(refuses(endpoint, model, false, 500));
    assert!(refuses(endpoint, model, false, 2_000));
    // Another window, model or endpoint knows nothing of it.
    assert!(!refuses(endpoint, model, true, 2_000));
    assert!(!refuses(endpoint, "other", false, 2_000));
    assert!(!refuses("http://windows.test/b", model, false, 2_000));
}

/// A sparser text the provider takes past the refused size lifts the
/// bound: sizes up to it are asked again.
#[test]
fn a_larger_take_lifts_a_refusal() {
    let (endpoint, model) = ("http://windows.test/c", "m");
    refused(endpoint, model, false, 500);
    took(endpoint, model, false, 800, 1, None);
    assert!(!refuses(endpoint, model, false, 700));
    assert!(!refuses(endpoint, model, false, 800));
    assert!(refuses(endpoint, model, false, 801));
}

/// Unseen, a window holds its stated tokens at the stated prior (a body
/// byte at [`PRIOR_TOKENS_PER_BYTE`] past a prompt of [`PRIOR_PROMPT_TOKENS`]).
/// A taken request's
/// tokens past its body's bytes are a floor of the provider's own prompt,
/// and the tokens a request reported past that floor size the window at the
/// densest body taken, below the smallest refusal and never under the
/// largest take. A learning request (its prompt is most of it) teaches no
/// body cost: counted as body, its 3.5 tokens a byte sized every window
/// at 9,142 bytes of 32,000 tokens (D3, 2026-12-16).
#[test]
fn a_request_size_follows_the_stated_window_at_the_learned_body_density() {
    let (endpoint, model) = ("http://windows.test/d", "m");
    let fit = |stated, questions| request_bytes(endpoint, model, false, stated, questions);
    let prior = |stated: u64, floor: u64| RequestFit {
        bytes: ((stated - floor) as f64 / PRIOR_TOKENS_PER_BYTE).floor() as usize,
        learned: false,
    };
    let prior_floor = PRIOR_PROMPT_TOKENS;
    assert_eq!(fit(1_000, 1), prior(1_000, prior_floor));
    // 200 body bytes reported 700 tokens: the prompt is at least 500, less
    // than the prior's; no body cost is learned yet.
    took(endpoint, model, false, 200, 1, Some(700));
    assert_eq!(fit(32_000, 1), prior(32_000, prior_floor.max(500)));
    // 4,000 bytes reported 1,500: at most 1,000 past the prompt, 0.25 a byte.
    took(endpoint, model, false, 4_000, 1, Some(1_500));
    assert_eq!(
        fit(32_000, 1),
        RequestFit {
            bytes: 126_000,
            learned: true
        }
    );
    // A denser body taken later is what the size answers to: 0.5 a byte.
    took(endpoint, model, false, 2_000, 1, Some(1_500));
    assert_eq!(fit(32_000, 1).bytes, 63_000);
    // A floor learned for more questions holds for them, not for fewer.
    took(endpoint, model, false, 100, 3, Some(1_100));
    assert_eq!(fit(32_000, 1).bytes, 63_000);
    assert!(fit(32_000, 3).bytes < 63_000);
    refused(endpoint, model, false, 50_000);
    assert_eq!(fit(32_000, 1).bytes, 49_999);
    took(endpoint, model, false, 40_000, 1, None);
    assert_eq!(fit(10, 1).bytes, 40_000);
    // The long window is its own.
    assert!(!request_bytes(endpoint, model, true, 1_000, 1).learned);
}

/// A cold window (E1, round 7) sizes a request at the stated prior, not at
/// one token a byte, which planned a 5,098-line file as 14 requests cold and
/// 3 warm; its basis says so. Once a request was taken, the basis names the
/// requests that taught it, and a price scales the nearest of them to the
/// request's bytes at [`PRICE_MARGIN`] and its questions (E2: a price at one
/// token a byte quoted 2.5x what was billed).
#[test]
fn a_cold_window_is_sized_at_its_prior_and_a_learned_one_priced_at_its_margin() {
    let (endpoint, model) = ("http://windows.test/prior", "m");
    let stated = 32_000_u64;
    let cold = request_bytes(endpoint, model, false, stated, 1);
    assert!(!cold.learned);
    assert!(
        cold.bytes > stated as usize,
        "a byte is planned at less than a token: {cold:?}"
    );
    let planned = cold.bytes as f64 * PRIOR_TOKENS_PER_BYTE + PRIOR_PROMPT_TOKENS as f64;
    assert!(planned <= stated as f64, "{planned}");
    assert_eq!(
        basis_at(None, endpoint, model, false),
        Basis {
            takes: 0,
            tokens_per_byte: PRIOR_TOKENS_PER_BYTE,
            prompt_bounded: false,
        }
    );
    let price = |bytes: usize, questions: usize| {
        request_tokens_at_most_at(None, endpoint, model, false, bytes, questions)
    };
    assert_eq!(price(10_000, 1), None, "nothing taken prices nothing");
    // 4,000 bytes asking 2 questions reported 1,000 tokens: 0.25 a byte,
    // prompt included.
    took(endpoint, model, false, 4_000, 2, Some(1_000));
    let learned = basis_at(None, endpoint, model, false);
    assert_eq!(learned.takes, 1);
    assert!(learned.prompt_bounded);
    assert!((learned.tokens_per_byte - 0.25).abs() < f64::EPSILON);
    // Ten times the bytes: the take scaled by them at the margin, below a
    // token a byte.
    let scaled = price(40_000, 2).expect("priced");
    assert_eq!(scaled, (1_000.0 * PRICE_MARGIN * 10.0).ceil() as u64);
    assert!(scaled < 40_000);
    // More questions than taken scale the prompt; fewer bytes never price
    // below the take itself.
    assert_eq!(price(100, 8), Some(4_000));
    assert_eq!(price(100, 1), Some(1_000));
    // The same store prices and plans the same row the same way.
    assert_eq!(price(40_000, 2), price(40_000, 2));
    assert_eq!(
        request_bytes(endpoint, model, false, stated, 1),
        request_bytes(endpoint, model, false, stated, 1)
    );
    // The nearest take in size prices a request: a larger one taken later
    // tightens a large request's price.
    took(endpoint, model, false, 40_000, 2, Some(9_000));
    assert_eq!(
        price(40_000, 2),
        Some((9_000.0 * PRICE_MARGIN).ceil() as u64)
    );
    assert_eq!(basis_at(None, endpoint, model, false).takes, 2);
}

/// The bodies kept are the densest: many sparser requests taken later do
/// not drop the one that sizes the window.
#[test]
fn the_densest_body_outlasts_sparser_ones() {
    let (endpoint, model) = ("http://windows.test/dense", "m");
    took(endpoint, model, false, 2_000, 1, Some(1_000));
    for at in 0..(MAX_BODIES * 2) {
        took(endpoint, model, false, 10_000 + at, 1, Some(2_500));
    }
    assert_eq!(
        request_bytes(endpoint, model, false, 32_000, 1).bytes,
        64_000
    );
}

/// Nothing bounds the provider's own prompt before a request was taken; a
/// taken request's reported tokens bound it for as many questions or fewer,
/// scaled by the ratio for more, and the least bound holds.
#[test]
fn the_providers_prompt_is_bounded_only_by_requests_taken() {
    let (endpoint, model) = ("http://windows.test/prompt", "m");
    assert_eq!(prompt_tokens_at_most(endpoint, model, false, 1), None);
    took(endpoint, model, false, 600, 2, Some(900));
    assert_eq!(prompt_tokens_at_most(endpoint, model, false, 1), Some(900));
    assert_eq!(prompt_tokens_at_most(endpoint, model, false, 2), Some(900));
    assert_eq!(
        prompt_tokens_at_most(endpoint, model, false, 5),
        Some(2_250)
    );
    took(endpoint, model, false, 9_000, 10, Some(4_000));
    assert_eq!(
        prompt_tokens_at_most(endpoint, model, false, 5),
        Some(2_250)
    );
    assert_eq!(
        prompt_tokens_at_most(endpoint, model, false, 20),
        Some(8_000)
    );
    took(endpoint, model, false, 200, 2, Some(700));
    assert_eq!(prompt_tokens_at_most(endpoint, model, false, 2), Some(700));
    // Another window knows nothing of it.
    assert_eq!(prompt_tokens_at_most(endpoint, model, true, 1), None);
}

#[test]
fn persisted_store_hashes_endpoints_survives_cold_restart_and_expires_after_ttl() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = store_path(dir.path());
    let (endpoint, model) = ("https://private-gateway.internal.example/v1", "jev-pro");

    took_at(Some(&store), endpoint, model, false, 400, 2, Some(200));
    refused_at(Some(&store), endpoint, model, false, 1_600);

    let entries: Vec<_> = std::fs::read_dir(&store)
        .expect("store dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "entry"))
        .collect();
    assert_eq!(entries.len(), 1);
    for entry_path in &entries {
        let name = entry_path.file_name().expect("name").to_string_lossy();
        let on_disk = String::from_utf8_lossy(&octocode_runtime_base::test_support::stored_bytes(
            std::fs::read(entry_path).expect("persisted entry"),
        ))
        .into_owned();
        assert!(
            !name.contains("private-gateway")
                && !name.contains(model)
                && !on_disk.contains("private-gateway.internal.example")
                && !on_disk.contains(model),
            "persisted files must hash endpoint and model: {name} -> {on_disk}"
        );
    }

    // Simulate a cold CLI/MCP process by wiping in-process disk cache for this store.
    evict_disk_cache_for_test(&store);

    assert!(!refuses_at(Some(&store), endpoint, model, false, 1_599));
    assert!(refuses_at(Some(&store), endpoint, model, false, 1_600));
    assert_eq!(
        request_bytes_at(Some(&store), endpoint, model, false, 1_000, 2),
        RequestFit {
            bytes: 1_599,
            learned: true
        }
    );
    assert_eq!(
        prompt_tokens_at_most_at(Some(&store), endpoint, model, false, 2),
        Some(200)
    );

    // A larger take in a later process lifts the persisted refusal.
    took_at(Some(&store), endpoint, model, false, 2_000, 1, None);
    evict_disk_cache_for_test(&store);
    assert!(!refuses_at(Some(&store), endpoint, model, false, 1_800));

    // Rewind stored timestamp past the 7-day TTL: expired entries are ignored.
    for entry_path in &entries {
        let raw = std::fs::read(entry_path).expect("entry");
        let newline = raw
            .iter()
            .position(|byte| *byte == b'\n')
            .expect("header + body");
        let (header, body) = raw.split_at(newline);
        let mut header_json: serde_json::Value = serde_json::from_slice(header).expect("json");
        let stored_at = header_json["storedAtUnix"].as_u64().expect("storedAtUnix");
        header_json["storedAtUnix"] =
            serde_json::Value::from(stored_at.saturating_sub(WINDOW_TTL_SECS + 5));
        let mut rewritten = serde_json::to_vec(&header_json).expect("ser");
        // The value bytes (an `OCZ1` frame) stay as written, newline first.
        rewritten.extend_from_slice(body);
        std::fs::write(entry_path, rewritten).expect("write");
    }
    evict_disk_cache_for_test(&store);
    assert!(!refuses_at(Some(&store), endpoint, model, false, 5_000));
    assert!(!request_bytes_at(Some(&store), endpoint, model, false, 1_000, 2).learned);
}

/// `storage.cache = false` (#7 of the bypass audit): a refusal a call learns
/// inside its cache-bypass scope is still known to the same call, so the
/// batcher never sends an already-refused, billed request again.
#[test]
fn a_refusal_learned_under_cache_bypass_is_known_to_the_same_call() {
    let (endpoint, model) = ("http://windows.test/bypass", "m");
    octocode_io::memo::with_cache_bypass(true, || {
        refused(endpoint, model, false, 700);
        assert!(refuses(endpoint, model, false, 700));
    });
}
