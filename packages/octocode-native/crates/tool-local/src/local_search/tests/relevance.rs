//! `view: "relevance"`: whole files ranked for a question by BM25 over the
//! words identifiers split into, paged, the same order on every call.
use super::*;
use serde_json::{Value, json};

/// A small project about a cache: the file that evicts expired entries
/// holds every word of the question, the others some of them.
const PROJECT: [(&str, &str); 5] = [
    (
        "src/cache/evict.ts",
        "// Evict expired cache entries on a timer.\nexport function evictExpiredEntries(cache: Cache) {\n  for (const entry of cache.entries()) {\n    if (entry.expired()) cache.evict(entry.key);\n  }\n}\n",
    ),
    (
        "src/cache/store.ts",
        "export class Cache {\n  private store = new Map<string, Entry>();\n  entries() { return this.store.values(); }\n}\n",
    ),
    (
        "src/net/client.ts",
        "export function fetchJson(url: string) {\n  return fetch(url).then((response) => response.json());\n}\n",
    ),
    (
        "src/net/retry.ts",
        "// Retry a request; entries of the backoff table are milliseconds.\nexport const BACKOFF_ENTRIES = [100, 200, 400];\n",
    ),
    (
        "docs/notes.md",
        "The cached responses live under tmp/ and are never expiredish.\n",
    ),
];

/// The fixture written under a fresh root, with its policy.
fn project() -> (
    octocode_runtime_base::test_support::Fixture,
    String,
    PathPolicy,
    ContentSecurity,
) {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    for (path, text) in PROJECT {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
        fs::write(file, text).expect("fixture");
    }
    let (policy, security) = policy_for(&root);
    (dir, root.to_string_lossy().into_owned(), policy, security)
}

/// A relevance request over `path` with `fields` added.
fn ranking(path: &str, fields: Value) -> LocalSearchQuery {
    let base = ls_query(
        json!({
            "path": path,
            "matchString": ["where are expired cache entries evicted"],
            "view": "relevance",
        }),
        None,
    );
    ls_query(fields, Some(&base))
}

/// The query of a row's next page, when it offers one.
fn next_query(row: &Value) -> Option<Value> {
    row["next"]
        .as_object()?
        .values()
        .find_map(|call| call["input"]["queries"][0].as_object().cloned())
        .map(Value::Object)
}

fn row(query: &LocalSearchQuery, policy: &PathPolicy, security: &ContentSecurity) -> Value {
    search_in(query, policy, security, None)
        .expect("relevance row")
        .to_row()
        .expect("row")
}

/// Each file's path, in rank order, on one row.
fn ranked_paths(row: &Value) -> Vec<String> {
    row["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| file["path"].as_str().expect("path").to_owned())
        .collect()
}

/// The file holding every word of the question, most of them in its
/// identifiers, ranks first; every ranked file states its score as the sum
/// of its words' shares, scores never rise down the list, and each best line
/// is a line of the file holding a question word.
#[test]
fn relevance_ranks_the_file_about_the_question_first() {
    let (_dir, root, policy, security) = project();
    let row = row(&ranking(&root, json!({})), &policy, &security);
    let paths = ranked_paths(&row);
    assert!(
        paths
            .first()
            .is_some_and(|first| first.ends_with("src/cache/evict.ts")),
        "{row}"
    );
    let mut previous = f64::INFINITY;
    for file in row["files"].as_array().expect("files") {
        let score = file["score"].as_f64().expect("score");
        assert!(score > 0.0 && score <= previous, "{row}");
        previous = score;
        let shares = file["terms"].as_object().expect("terms");
        let sum = shares
            .values()
            .map(|share| share.as_f64().expect("share"))
            .sum::<f64>();
        assert!(
            (sum - score).abs() < 0.01,
            "shares sum to the score: {file}"
        );
        for word in shares.keys() {
            assert!(
                ["expired", "cache", "entries", "evicted"].contains(&word.as_str()),
                "{word} is a question word"
            );
        }
        let (name, text) = PROJECT
            .iter()
            .find(|(path, _)| {
                file["path"]
                    .as_str()
                    .is_some_and(|shown| shown.ends_with(path))
            })
            .expect("a fixture file");
        let lines = text.lines().collect::<Vec<_>>();
        let matches = file["matches"].as_array().expect("best lines");
        assert!(!matches.is_empty() && matches.len() <= 3, "{file}");
        // The row counts every line holding a question word, beside the
        // best it shows.
        let holding = lines
            .iter()
            .filter(|line| {
                // A question word holds its plural and singular forms.
                ["expired", "cache", "entr", "evicted"]
                    .iter()
                    .any(|word| line.to_lowercase().contains(word))
            })
            .count();
        assert_eq!(file["matchedLineCount"], json!(holding), "{file}");
        for hit in matches {
            let line = usize::try_from(hit["line"].as_u64().expect("line")).expect("line");
            assert_eq!(hit["value"], json!(lines[line - 1]), "{name}: {hit}");
        }
    }
    // A longer word that only spells a question word (`cached`,
    // `expiredish`) is not that word: the file is not ranked.
    assert!(
        !paths.iter().any(|path| path.ends_with("notes.md")),
        "{row}"
    );
    // Unrelated code holds no question word.
    assert!(
        !paths.iter().any(|path| path.ends_with("client.ts")),
        "{row}"
    );
    // The walk's counts of spellings are no count of words: the row states
    // how many files it ranked, and each file its words.
    assert_eq!(row["matchedFiles"], json!(paths.len()), "{row}");
    assert!(row.get("matchCount").is_none(), "{row}");
    assert!(row.get("matchedLineCount").is_none(), "{row}");
}

/// The same request over the same files gives the same row.
#[test]
fn relevance_gives_one_order_on_every_call() {
    let (_dir, root, policy, security) = project();
    let first = row(&ranking(&root, json!({})), &policy, &security);
    let second = row(&ranking(&root, json!({})), &policy, &security);
    assert_eq!(first, second);
}

/// Pages of one file each, walked through each page's next call, rebuild
/// the one-page ranking in order, each file once; later pages carry the
/// ranking's snapshot.
#[test]
fn relevance_pages_rebuild_the_ranking_once() {
    let (_dir, root, policy, security) = project();
    let whole = ranked_paths(&row(&ranking(&root, json!({})), &policy, &security));
    assert!(whole.len() > 2, "{whole:?}");
    let mut query = ranking(&root, json!({"limit": 1}));
    let mut walked = Vec::new();
    for _ in 0..=whole.len() {
        let page = row(&query, &policy, &security);
        walked.extend(ranked_paths(&page));
        let Some(next) = next_query(&page) else {
            break;
        };
        assert!(next.get("snapshot").is_some(), "{page}");
        query = serde_json::from_value(next).expect("next query");
    }
    assert_eq!(walked, whole);
}

/// A file a later page ranks differently since page 1 restarts the walk.
#[test]
fn a_ranking_that_changed_restarts_its_later_page() {
    let (dir, root, policy, security) = project();
    let page = row(&ranking(&root, json!({"limit": 1})), &policy, &security);
    let next = next_query(&page).expect("a next page");
    fs::write(
        dir.0.join("src/net/retry.ts"),
        "// evicted expired cache entries, evicted again\n",
    )
    .expect("edit");
    let stale = search_in(
        &serde_json::from_value(next).expect("next query"),
        &policy,
        &security,
        None,
    )
    .expect_err("a changed ranking restarts");
    assert_eq!(
        stale.code,
        octocode_contract_types::ErrorCode::StaleSnapshot,
        "{stale:?}"
    );
}

/// A question word inside a secret a read masks is no word of the file.
#[test]
fn a_word_inside_a_masked_secret_ranks_nothing() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    let token = format!("ghp_Zebra{}", "a1B2c3D4".repeat(5));
    fs::write(root.join("secret.txt"), format!("token {token}\n")).expect("fixture");
    fs::write(root.join("zoo.txt"), "a zebra here\n").expect("fixture");
    let (policy, security) = policy_for(&root);
    let query = ls_query(
        json!({"path": root.to_string_lossy(), "matchString": ["zebra"], "view": "relevance"}),
        None,
    );
    let paths = ranked_paths(&row(&query, &policy, &security));
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(paths[0].ends_with("zoo.txt"), "{paths:?}");
}

/// A question of no letters or digits has no word to rank by.
#[test]
fn a_question_without_words_is_refused() {
    let (_dir, root, policy, security) = project();
    let query = ls_query(
        json!({"path": root, "matchString": ["?!"], "view": "relevance"}),
        None,
    );
    let error = search_in(&query, &policy, &security, None).expect_err("no word");
    assert_eq!(error.code, octocode_contract_types::ErrorCode::InvalidInput);
}

/// The contract refuses what a ranking does not do: a regex, a case rule,
/// another order.
#[test]
fn the_contract_refuses_a_matcher_beside_relevance() {
    let tool = octocode_runtime_base::id::ToolId::LocalSearch;
    let base = json!({"path": ".", "matchString": ["cache"], "view": "relevance"});
    assert!(octocode_runtime_base::contracts::validate_query(tool.as_str(), base.clone()).is_ok());
    for (field, value) in [
        ("regexEngine", json!("rust")),
        ("caseMode", json!("sensitive")),
        ("wholeWord", json!(true)),
        ("invertMatch", json!(true)),
        ("multiline", json!("on")),
        ("keyPath", json!("a.b")),
        ("sort", json!({"by": "matchCount"})),
    ] {
        let mut query = base.clone();
        query[field] = value;
        assert!(
            octocode_runtime_base::contracts::validate_query(tool.as_str(), query).is_err(),
            "{field} is refused beside view relevance"
        );
    }
}

/// A repeated ranking reuses each file's word counts, kept by the digest of
/// its text and the question's words in sorted order: it counts no file
/// again, a question in another word order shares them, and its row is the
/// row a fresh count gives (cache bypassed). A file whose text changed is
/// counted again and ranks by its new words.
#[test]
fn a_repeated_ranking_reuses_each_files_counts_until_its_text_changes() {
    let (_dir, root, policy, security) = project();
    let query = ranking(&root, json!({}));
    let fresh = || {
        let _bypass = octocode_io::memo::enter_cache_bypass(true);
        row(&query, &policy, &security)
    };
    let first = row(&query, &policy, &security);
    let counted = super::super::executor::fresh_counts_on_this_thread();
    let again = row(&query, &policy, &security);
    assert_eq!(
        super::super::executor::fresh_counts_on_this_thread(),
        counted,
        "a repeat counts no file again"
    );
    assert_eq!(again, first);
    let reordered = ranking(
        &root,
        json!({"matchString": ["evicted entries are expired cache where"]}),
    );
    let shuffled = row(&reordered, &policy, &security);
    assert_eq!(
        super::super::executor::fresh_counts_on_this_thread(),
        counted,
        "the same words in another order share the counts"
    );
    assert_eq!(ranked_paths(&shuffled), ranked_paths(&first));
    assert_eq!(fresh(), first, "kept counts rank as fresh ones");
    assert!(
        super::super::executor::fresh_counts_on_this_thread() > counted,
        "a bypassed call counts afresh"
    );
    // One file now holds the question's words more than any other.
    fs::write(
        std::path::Path::new(&root).join("src/net/client.ts"),
        "// expired cache entries evicted: expired cache entries evicted again\nexport const expiredCacheEntriesEvicted = true;\n",
    )
    .expect("edit");
    let before = super::super::executor::fresh_counts_on_this_thread();
    let edited = row(&query, &policy, &security);
    assert_eq!(
        super::super::executor::fresh_counts_on_this_thread(),
        before + 1,
        "only the edited file is counted again"
    );
    assert!(
        ranked_paths(&edited)
            .first()
            .is_some_and(|path| path.ends_with("src/net/client.ts")),
        "{edited}"
    );
    assert_eq!(edited, {
        let _bypass = octocode_io::memo::enter_cache_bypass(true);
        row(&query, &policy, &security)
    });
}

/// Counts reach the saved store only for texts a read shows unredacted: a
/// text whose secret a read masks keeps its counts in memory alone. A
/// restarted process reads the saved counts back instead of counting again.
#[test]
fn only_unredacted_counts_are_saved_and_a_restart_reads_them() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    let work = root.join("work");
    fs::create_dir_all(&work).expect("work");
    let token = format!("ghp_Zebra{}", "a1B2c3D4".repeat(5));
    fs::write(work.join("secret.txt"), format!("a zebra and {token}\n")).expect("fixture");
    fs::write(work.join("zoo.txt"), "a zebra here\n").expect("fixture");
    let store = root.join("store");
    let (policy, security) = policy_for(&work);
    let query = ls_query(
        json!({"path": work.to_string_lossy(), "matchString": ["zebra"], "view": "relevance"}),
        None,
    );
    let rank = || {
        let saved = std::sync::Arc::new(crate::local_search::SavedOutlines::new(
            store.clone(),
            octocode_runtime_base::test_support::BUILD_IDENTITY,
        ));
        let row = execute_local_search_with_index(
            octocode_runtime_base::test_support::BUILD_IDENTITY,
            &query,
            &policy,
            &security,
            &NeverCancel,
            None,
            None,
            Some(saved),
        )
        .expect("ranking")
        .to_row()
        .expect("row");
        // The saved store is written beside the answer, never before it.
        super::super::executor::saved_counts_written();
        row
    };
    let entries = || {
        fs::read_dir(&store)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "entry"))
                    .count()
            })
            .unwrap_or(0)
    };
    let first = rank();
    assert_eq!(ranked_paths(&first).len(), 2, "{first}");
    assert_eq!(entries(), 1, "only the unredacted text's counts are saved");
    // A restarted process: no count in memory, the saved one on disk.
    let before = super::super::executor::fresh_counts_on_this_thread();
    super::super::executor::forget_counts_under(&work);
    let restarted = rank();
    assert_eq!(restarted, first);
    assert_eq!(
        super::super::executor::fresh_counts_on_this_thread(),
        before + 1,
        "the redacted text is counted again, the other read back"
    );
}

/// A question word and its plural are one word: `cursor` ranks a file that
/// says `cursors`, and `entries` one that says `entry`.
#[test]
fn a_word_ranks_the_files_holding_its_plural() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    fs::write(
        root.join("pages.ts"),
        "// cursors walk the pages; cursors resume\n",
    )
    .expect("fixture");
    fs::write(root.join("store.ts"), "const entry = 1;\n").expect("fixture");
    fs::write(root.join("other.ts"), "nothing here\n").expect("fixture");
    let (policy, security) = policy_for(&root);
    for (word, expected) in [("cursor", "pages.ts"), ("entries", "store.ts")] {
        let query = ls_query(
            json!({"path": root.to_string_lossy(), "matchString": [word], "view": "relevance"}),
            None,
        );
        let row = row(&query, &policy, &security);
        let paths = ranked_paths(&row);
        assert_eq!(paths.len(), 1, "{word}: {row}");
        assert!(paths[0].ends_with(expected), "{word}: {row}");
        assert!(
            row["files"][0]["score"]
                .as_f64()
                .is_some_and(|score| score > 0.0),
            "{row}"
        );
    }
}

/// A cold ranking reads each candidate once, to count and digest it: the
/// candidate search does not hash the files it matches (a second read and
/// digest each), and the saved store's writes wait for no answer.
#[test]
fn a_cold_ranking_reads_and_digests_each_candidate_once() {
    let (_dir, root, policy, security) = project();
    crate::local_search::executor::forget_counts_under(std::path::Path::new(&root));
    let hashed = crate::local_search::executor::hashed_candidates_on_this_thread();
    let fresh = crate::local_search::executor::fresh_counts_on_this_thread();
    let row = row(&ranking(&root, json!({})), &policy, &security);
    assert_eq!(
        crate::local_search::executor::hashed_candidates_on_this_thread() - hashed,
        0,
        "the candidate search hashed files: {row}"
    );
    let counted = crate::local_search::executor::fresh_counts_on_this_thread() - fresh;
    assert!(counted >= ranked_paths(&row).len(), "{counted}: {row}");
}
