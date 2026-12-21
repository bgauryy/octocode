use super::rows::NAMED_WORK;
use super::*;
use octocode_test_support::json_fixture;

/// An unresolved anchor's read lead runs only when it finds the name: a
/// name the file holds only in another case is named as the file spells it
/// at its nearest line and read case-insensitively; a name the file lacks gets no read.
#[test]
fn anchor_read_lead_only_when_it_finds_the_name() {
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{
            "operation": "definition",
            "path": "/w/lib.rs",
            "symbolName": "Runtime",
            "line": 1
        }"#,
    ))
    .expect("query");
    let message = "Could not find symbol 'Runtime' at or near line 1";
    let reads = |row: &Value| {
        row["related"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|call| call["tool"] == "localFetch")
            .map(|call| call["input"]["queries"][0].clone())
            .collect::<Vec<_>>()
    };
    let workspace_search = |row: &Value| {
        row["related"].as_array().is_some_and(|calls| {
            calls.iter().any(|call| {
                call["tool"] == "lspSearch"
                    && call["input"]["queries"][0]["operation"] == "workspaceSymbol"
            })
        })
    };
    let run = |source: &str| {
        let mut row = failure(&query, "", ErrorCode::NotFound, message, true);
        anchor_recovery(&mut row, &query, Some(source));
        row
    };

    let row = run("// x\nstruct Runtime;\n");
    assert_eq!(reads(&row).len(), 1, "{row}");
    assert_eq!(reads(&row)[0]["caseMode"], "sensitive", "{row}");
    assert_eq!(row["error"], message);
    assert!(workspace_search(&row), "{row}");

    let row = run("mod a;\nfn runtime() {}\nfn b() {}\nlet RUNTIME = 1;\n");
    // The error names the file's own spelling on the nearest line, which
    // the next request can ask for; the requested spelling is in no file.
    let (source_line, spelling) = (2, "runtime");
    let error = row["error"].as_str().expect("error");
    assert!(error.starts_with(message), "{row}");
    let added = &error[message.len()..];
    assert!(
        added.contains(&format!("'{spelling}'")) && added.contains(&format!("line {source_line}")),
        "{row}"
    );
    assert!(!added.contains("Runtime"), "{row}");
    assert_eq!(reads(&row).len(), 1, "{row}");
    assert_eq!(reads(&row)[0]["caseMode"], "insensitive", "{row}");
    assert!(workspace_search(&row), "{row}");

    // File searches must be able to recover the same spelling as the read.
    let related = row["related"].as_array().expect("recovery");
    let input = |tool: &str| {
        let call = related
            .iter()
            .find(|call| call["tool"] == tool)
            .expect("lead");
        octocode_runtime_base::contracts::validate(tool, call["input"].clone())
            .expect("valid lead");
        &call["input"]["queries"][0]
    };
    assert_eq!(input("localSearch")["caseMode"], "insensitive", "{row}");
    let filter = &input("structureSearch")["symbolFilter"];
    assert_eq!(filter["caseMode"], "insensitive", "{row}");
    assert_eq!(filter["terms"], json!(["Runtime"]));
    assert_eq!(input("lspSearch")["symbolName"], "Runtime");

    let row = run("fn other() {}\n");
    assert!(reads(&row).is_empty(), "{row}");
    assert_eq!(row["error"], message);
    assert!(workspace_search(&row), "{row}");
}

/// An importer scan that did not complete leaves the coverage partial,
/// whatever order the row's partial reason was stamped in: `complete` never
/// stands beside `importerScan: capped`.
#[test]
fn an_unfinished_importer_scan_is_never_complete_coverage() {
    for scan in ["capped", "failed"] {
        let mut row = json_fixture(&format!(
            r#"{{"operation": "references", "coverage": {{"importerScan": "{scan}"}}}}"#
        ));
        stamp_coverage(&mut row);
        assert_eq!(row["coverage"]["state"], "partial", "{row}");
    }
}

/// A row another reason made partial states no complete importer scan and
/// no zero count of verified importers, as a complete row does not: what
/// stays is what a reader acts on, such as the root that bounded the scan
/// or an importer scan that did not complete.
#[test]
fn a_partial_row_states_no_complete_importer_scan() {
    let mut partial = json_fixture(
        r#"{
            "operation": "references",
            "isPartial": true,
            "partialReasons": ["documentAnalysisErrors"],
            "coverage": {"importerScan": "complete", "verifiedImporterFiles": 0}
        }"#,
    );
    stamp_coverage(&mut partial);
    assert!(partial.get("coverage").is_none(), "{partial}");
    let mut bounded = json_fixture(
        r#"{
            "operation": "references",
            "isPartial": true,
            "partialReasons": ["documentAnalysisErrors"],
            "coverage": {"importerScan": "complete", "verifiedImporterFiles": 0, "importerScanRoot": "workspaceRoot"}
        }"#,
    );
    stamp_coverage(&mut bounded);
    assert_eq!(
        bounded["coverage"],
        json_fixture(r#"{"importerScanRoot": "workspaceRoot", "state": "partial"}"#),
        "{bounded}"
    );
    let mut capped = json_fixture(
        r#"{
            "operation": "references",
            "isPartial": true,
            "partialReasons": ["importerScanCapped"],
            "coverage": {"importerScan": "capped", "verifiedImporterFiles": 0, "importerScanRoot": "workspaceRoot"}
        }"#,
    );
    stamp_coverage(&mut capped);
    assert_eq!(
        capped["coverage"],
        json_fixture(
            r#"{"importerScan": "capped", "importerScanRoot": "workspaceRoot", "state": "partial"}"#
        ),
        "{capped}"
    );
}

/// A complete row bounded by the request's workspaceRoot states the root
/// alone: no complete importer scan and no zero count.
#[test]
fn a_complete_bounded_row_states_only_its_root() {
    let mut bounded = json_fixture(
        r#"{
            "operation": "references",
            "coverage": {"importerScan": "complete", "verifiedImporterFiles": 0, "textOnlyFiles": 0, "importerScanRoot": "workspaceRoot"}
        }"#,
    );
    stamp_coverage(&mut bounded);
    assert_eq!(
        bounded["coverage"],
        json_fixture(r#"{"importerScanRoot": "workspaceRoot", "state": "complete"}"#),
        "{bounded}"
    );
}

/// A kind named in a sentence takes the article its sound needs.
#[test]
fn a_kind_takes_the_article_its_sound_needs() {
    use crate::lsp_search::render::with_article;
    for (kind, phrase) in [
        ("enum", "an enum"),
        ("interface", "an interface"),
        ("struct", "a struct"),
        ("type", "a type"),
        ("object", "an object"),
    ] {
        assert_eq!(with_article(kind), phrase);
    }
}

/// An empty answer for a named symbol (a definition of generated code the
/// server does not index) leads with a text search of the workspace root for
/// the symbol, not a read of the anchor file, which only uses the name.
#[test]
fn an_empty_named_symbol_leads_with_a_workspace_text_search() {
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path().to_string_lossy().into_owned();
    let file = dir.path().join("use.rs");
    std::fs::write(&file, "fn run() { generated_symbol(); }\n").expect("source");
    let query: LspSearchQuery = serde_json::from_value(json!({
        "operation": "definition",
        "path": file.to_string_lossy(),
        "symbolName": "generated_symbol",
        "line": 1
    }))
    .expect("query");
    let row = with_next(
        &query,
        json!({"status": "empty", "category": "noLocations", "workspaceRoot": root}),
    );
    let related = row["related"].as_array().expect("a related lead");
    let search = related
        .iter()
        .find(|call| call["tool"] == "localSearch")
        .unwrap_or_else(|| panic!("a workspace text search: {row}"));
    let search_query = &search["input"]["queries"][0];
    assert_eq!(search_query["path"], root, "{row}");
    assert!(
        search_query["matchString"][0]
            .as_str()
            .is_some_and(|pattern| pattern.contains("generated_symbol")),
        "{row}"
    );
    assert!(
        related.iter().all(|call| call["tool"] != "localFetch"),
        "{row}"
    );
}

/// The still-working warning names the server and its open work, oldest
/// first, each with how far it is, at most [`NAMED_WORK`] of them and a count
/// of the rest; its seconds are the longer of the call's wait and the oldest
/// work's age. A server that reports nothing is said to have reported nothing
/// yet. Both end with the retry advice.
#[test]
fn the_still_working_warning_names_the_open_work() {
    use octocode_lsp::client::OpenWork;
    use std::time::Duration;
    let work = |title: &str, message: Option<&str>, percentage: Option<u32>, secs: u64| OpenWork {
        title: title.to_owned(),
        message: message.map(str::to_owned),
        percentage,
        elapsed: Duration::from_secs(secs),
    };
    let open = [
        work("Indexing", Some("340/812"), Some(42), 38),
        work("Roots Scanned", None, None, 2),
        work("Building", None, Some(10), 1),
        work("Fetching", Some("crates"), None, 1),
        work("Loading", None, None, 0),
    ];
    assert_eq!(
        still_working("rust-analyzer", &open[..2], Duration::from_secs(10)),
        "rust-analyzer is still working: Indexing (42%: 340/812), Roots Scanned; 38 s so far. The work continues in the background; retry this call."
    );
    let all = still_working("rust-analyzer", &open, Duration::from_secs(40));
    let named = all
        .strip_prefix("rust-analyzer is still working: ")
        .and_then(|rest| rest.split_once("; 40 s so far."))
        .map(|(named, _)| named.split(", ").collect::<Vec<_>>())
        .expect("named work");
    assert_eq!(named.len(), NAMED_WORK + 1, "{all}");
    assert_eq!(
        named.last().copied(),
        Some(format!("and {} more", open.len() - NAMED_WORK).as_str())
    );
    assert_eq!(
        still_working("sourcekit-lsp", &open[3..4], Duration::ZERO),
        "sourcekit-lsp is still working: Fetching (crates); 1 s so far. The work continues in the background; retry this call."
    );
    assert_eq!(
        still_working("jdtls", &[], Duration::from_millis(47_600)),
        "jdtls has not reported its work yet; 47 s so far. The work continues in the background; retry this call."
    );
}

/// A request timeout of a server with work open names that work after the
/// timeout's own message; another failure, or a server with none open,
/// keeps its message.
#[test]
fn a_timeout_names_the_work_its_server_has_open() {
    use octocode_lsp::client::OpenWork;
    let open = [OpenWork {
        title: "Importing Maven project".to_owned(),
        message: None,
        percentage: Some(40),
        elapsed: std::time::Duration::from_secs(47),
    }];
    let timeout = LspFailure::overdue("The request timed out after 30 s.".to_owned());
    let named = timeout.clone().with_open_work("jdtls", &open);
    assert_eq!(
        named.message,
        format!(
            "The request timed out after 30 s. {}",
            still_working("jdtls", &open, std::time::Duration::ZERO)
        )
    );
    assert_eq!(timeout.clone().with_open_work("jdtls", &[]), timeout);
    let other = LspFailure::invalid_query("bad");
    assert_eq!(other.clone().with_open_work("jdtls", &open), other);
}

/// A path that never reached a language server states no server status.
#[test]
fn a_path_failure_row_claims_no_server_state() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().canonicalize().expect("canonical");
    std::fs::create_dir(root.join("sub")).expect("sub");
    let paths = octocode_runtime_base::test_support::workspace_policy(&root);
    let row_for = |path: &str, code: ErrorCode| {
        let query: LspSearchQuery = serde_json::from_value(json_fixture(&format!(
            r#"{{"operation": "definition", "path": {path:?}, "symbolName": "x", "line": 1}}"#
        )))
        .expect("query");
        let failure = LspFailure {
            code,
            message: "bad path".into(),
            retryable: false,
            lexical_fallback: false,
        };
        path_failure(&query, &paths, failure).expect("row")
    };
    let missing = row_for(&root.join("gone.ts").to_string_lossy(), ErrorCode::NotFound);
    assert_eq!(missing["errorCode"], "notFound", "{missing}");
    assert!(missing.get("lsp").is_none(), "{missing}");
    let directory = row_for(&root.join("sub").to_string_lossy(), ErrorCode::NotAFile);
    assert_eq!(directory["errorCode"], "notAFile", "{directory}");
    assert!(directory.get("lsp").is_none(), "{directory}");
}
