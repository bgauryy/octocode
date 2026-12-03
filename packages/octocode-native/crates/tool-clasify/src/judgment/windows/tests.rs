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

/// Unseen, a window holds one byte per stated token; a reported token
/// count sizes it by the densest text taken, below the smallest refusal
/// and never under the largest take.
#[test]
fn a_request_size_follows_the_stated_window_at_the_learned_density() {
    let (endpoint, model) = ("http://windows.test/d", "m");
    let fit = |stated| request_bytes(endpoint, model, false, stated);
    assert_eq!(
        fit(1_000),
        RequestFit {
            bytes: 1_000,
            learned: false
        }
    );
    took(endpoint, model, false, 400, 1, Some(100));
    assert_eq!(
        fit(1_000),
        RequestFit {
            bytes: 4_000,
            learned: true
        }
    );
    // A denser text taken later is what the size answers to.
    took(endpoint, model, false, 300, 1, Some(150));
    assert_eq!(fit(1_000).bytes, 2_000);
    refused(endpoint, model, false, 1_500);
    assert_eq!(fit(1_000).bytes, 1_499);
    took(endpoint, model, false, 1_200, 1, None);
    assert_eq!(fit(10).bytes, 1_200);
    // The long window is its own.
    assert!(!request_bytes(endpoint, model, true, 1_000).learned);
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
        request_bytes_at(Some(&store), endpoint, model, false, 1_000),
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
    assert!(!request_bytes_at(Some(&store), endpoint, model, false, 1_000).learned);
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
