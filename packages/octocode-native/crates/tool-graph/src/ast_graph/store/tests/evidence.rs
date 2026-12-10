use super::*;

/// These cases read full provenance: origin objects, derivation and their
/// descriptors (`--include-provenance`).
fn ask(
    dir: &Path,
    op: &str,
    target: Option<&str>,
    tweak: impl FnOnce(&mut QueryOptions),
) -> GraphOutput {
    super::ask(dir, op, target, |options| {
        options.include_provenance = true;
        tweak(options);
    })
}

#[test]
fn repeated_call_sites_survive_topology_and_paging() {
    let source =
        "function target() {}\nexport function run() { target(); target();\n target(); }\n";
    let dir = git_app(&[("calls.ts", source)]);
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    let topology = ask(&dir.0, "callees", Some("calls.ts#run"), |_| {});
    assert_eq!(topology.value["pagination"]["total"], 1);
    let mut identities = std::collections::BTreeSet::new();
    let mut starts = std::collections::BTreeSet::new();
    for offset in 0..3 {
        let page = ask(&dir.0, "witnesses", Some("calls.ts#run"), |o| {
            o.edges = vec!["calls".into()];
            o.limit = Some(1);
            o.offset = Some(offset);
            o.to = Some("calls.ts#target".into());
        });
        assert_eq!(page.value["operation"], "witnesses");
        assert_eq!(page.value["pagination"]["total"], 3, "{}", page.value);
        assert_eq!(page.value["rows"].as_array().unwrap().len(), 1);
        let row = &page.value["rows"][0];
        assert_eq!(row["path"], "app/calls.ts");
        assert_eq!(row["sourceDigest"].as_str().unwrap().len(), 64);
        assert_eq!(
            row["sourceDigest"],
            octocode_engine::digest::sha256(source.as_bytes())
        );
        assert_eq!(row["derivation"]["rule"], "calls:local");
        assert_eq!(
            row["derivation"]["version"],
            format!(
                "graph-analysis:{}/facts:{}",
                crate::ast_graph::ANALYSIS_VERSION,
                octocode_syntax::signatures::GRAPH_FACTS_SCHEMA_VERSION
            ),
            "the derivation names the versions that built the row"
        );
        let start = row["sourceRange"]["startByte"].as_u64().unwrap() as usize;
        let end = row["sourceRange"]["endByte"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], "target()");
        assert!(starts.insert(start), "same-line call ranges collapsed");
        assert!(identities.insert(row["id"].as_str().unwrap().to_owned()));
        assert_eq!(
            crate::ast_graph::test_support::next_offset(&page).is_some(),
            offset < 2
        );
    }
    let all = ask(&dir.0, "witnesses", Some("calls.ts"), |o| {
        o.edges = vec!["calls".into()];
    });
    assert_eq!(all.value["pagination"]["total"], 3);
}

#[test]
fn unresolved_sites_are_attributable_and_empty_population_is_unavailable() {
    let source = "def run():\n    missing()\n    other()\n";
    let dir = git_app(&[("unknown.py", source)]);
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.value["linkage"]["eligible"], 0);
    assert_eq!(built.value["linkage"]["excluded"], 2);
    assert!(built.value["linkage"]["ratio"].is_null());
    let first = ask(&dir.0, "unresolved", Some("unknown.py#run"), |o| {
        o.limit = Some(1);
    });
    assert_eq!(first.value["pagination"]["total"], 2);
    let second = ask(&dir.0, "unresolved", Some("unknown.py#run"), |o| {
        o.limit = Some(1);
        o.offset = Some(1);
    });
    assert_ne!(first.value["rows"][0], second.value["rows"][0]);
    assert_eq!(first.value["rows"][0]["reason"], "not-declared-in-repo");
    assert_eq!(first.value["coverage"]["basis"], "syntax");
    for out in [&first, &second] {
        let row = &out.value["rows"][0];
        let start = row["sourceRange"]["startByte"].as_u64().unwrap() as usize;
        let end = row["sourceRange"]["endByte"].as_u64().unwrap() as usize;
        assert_eq!(
            &source[start..end],
            format!("{}()", row["targetName"].as_str().unwrap())
        );
        assert_eq!(
            row["sourceDigest"],
            octocode_engine::digest::sha256(source.as_bytes())
        );
        assert_eq!(
            row["derivation"]["rule"],
            "calls:unresolved:not-declared-in-repo"
        );
    }
}

/// The floor applies to every name binding, not calls alone: an ambiguous
/// use (one name two star re-exports supply) is left out at `high`, counted
/// in `filteredByConfidence`, and listed with its confidence at `medium`.
#[test]
fn witness_confidence_filters_every_binding_and_counts_what_it_leaves_out() {
    let dir = git_app(&[
        ("a.ts", "export function target() {}\n"),
        ("b.ts", "export function target() {}\n"),
        ("barrel.ts", "export * from './a'; export * from './b';\n"),
        ("main.ts", "import {target} from './barrel';\n"),
    ]);
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    let strict = ask(&dir.0, "witnesses", Some("main.ts"), |o| {
        o.edges = vec!["uses".into()];
        o.confidence = Some("high".into());
    });
    assert_eq!(strict.value["pagination"]["total"], 0, "{}", strict.value);
    assert_eq!(strict.value["filteredByConfidence"], 2, "{}", strict.value);
    let out = ask(&dir.0, "witnesses", Some("main.ts"), |o| {
        o.edges = vec!["uses".into()];
        o.confidence = Some("medium".into());
    });
    assert_eq!(out.value["pagination"]["total"], 2, "{}", out.value);
    for row in out.value["rows"].as_array().unwrap() {
        assert_eq!(row["confidence"], "medium");
        assert!(
            row["sourceRange"].is_null(),
            "projection must not invent a byte range"
        );
        assert_eq!(row["derivation"]["rule"], "uses:reexport");
    }
}

#[test]
fn utf16_call_evidence_hashes_and_slices_the_decoded_parser_input() {
    let source =
        "const label = 'λ'; function known() {} export function run(){ known(); missing(); }\n";
    let dir = git_app(&[("encoded.ts", "")]);
    let bytes = [0xff, 0xfe]
        .into_iter()
        .chain(source.encode_utf16().flat_map(u16::to_le_bytes))
        .collect::<Vec<_>>();
    std::fs::write(dir.0.join("app/encoded.ts"), &bytes).unwrap();
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    for (operation, expression) in [("witnesses", "known()"), ("unresolved", "missing()")] {
        let out = ask(&dir.0, operation, Some("encoded.ts#run"), |o| {
            if operation == "witnesses" {
                o.edges = vec!["calls".into()];
            }
        });
        assert_eq!(out.value["pagination"]["total"], 1, "{}", out.value);
        let row = &out.value["rows"][0];
        let start = row["sourceRange"]["startByte"].as_u64().unwrap() as usize;
        let end = row["sourceRange"]["endByte"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], expression);
        assert_eq!(
            row["sourceDigest"],
            octocode_engine::digest::sha256(source.as_bytes())
        );
        assert_ne!(row["sourceDigest"], octocode_engine::digest::sha256(&bytes));
    }
}

#[test]
fn declaration_assessments_survive_snapshot_round_trip() {
    let dir = git_app(&[("clean.py", "def run():\n    return 1\n")]);
    ingest_root(&dir.0, &dir.0.join("app"), None, false);
    let out = ask(&dir.0, "node", Some("clean.py#run"), |_| {});
    assert_eq!(
        out.value["node"]["parseAssessment"]["status"], "parsed",
        "{}",
        out.value
    );
    assert!(
        out.value["node"]["sourceRange"]["endByte"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn mixed_languages_keep_call_capability_and_empty_populations_separate() {
    let dir = git_app(&[
        (
            "linked.ts",
            "function target() {} export function run() { target(); }\n",
        ),
        (
            "labels.asm",
            "target:\n mov body_marker, %rax\n call helper\n ret\n",
        ),
        ("quiet.py", "def quiet():\n    return 42\n"),
    ]);
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    assert_eq!(built.value["linkage"]["ratio"], 1.0);
    let supported = ask(&dir.0, "callees", Some("linked.ts"), |_| {});
    assert_eq!(supported.value["coverage"]["callExtraction"], "supported");
    // Graph-wide linkage is stats'; coverage carries none.
    assert!(supported.value["coverage"].get("linkage").is_none());
    let stats = ask(&dir.0, "stats", None, |_| {});
    assert_eq!(stats.value["linkage"]["ratio"], 1.0);
    for operation in ["callers", "callees"] {
        let unsupported = ask(&dir.0, operation, Some("labels.asm"), |_| {});
        let coverage = &unsupported.value["coverage"];
        assert_eq!(
            coverage["callExtraction"], "unsupported",
            "{}",
            unsupported.value
        );
        assert!(coverage.get("linkage").is_none(), "{coverage}");
        assert!(
            coverage["warning"]
                .as_str()
                .unwrap()
                .contains("do not establish absence")
        );
    }
    let quiet = ask(&dir.0, "callees", Some("quiet.py"), |_| {});
    assert_eq!(quiet.value["coverage"]["callExtraction"], "supported");
    assert!(quiet.value["coverage"].get("linkage").is_none());
    // Each language's own population stays its own in stats: python's
    // empty one is no ratio, never TypeScript's.
    let details = ask(&dir.0, "stats", None, |o| o.view = Some("details".into()));
    let by_language = &details.value["linkageByLanguage"];
    assert_eq!(by_language["python"]["eligible"], 0, "{}", details.value);
    assert!(
        by_language["python"]["ratio"].is_null(),
        "{}",
        details.value
    );
    assert_eq!(by_language["typescript"]["ratio"], 1.0, "{}", details.value);

    let graph_dir = PathBuf::from(built.value["dir"].as_str().unwrap());
    let mut manifest = read_manifest(&graph_dir).unwrap();
    manifest
        .as_object_mut()
        .unwrap()
        .remove("callExtractionByLanguage");
    manifest["linkageByLanguage"]
        .as_object_mut()
        .unwrap()
        .remove("python");
    std::fs::write(
        graph_dir.join(MANIFEST_FILE),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    let unavailable = ask(&dir.0, "callees", Some("quiet.py"), |_| {});
    assert_eq!(
        unavailable.value["coverage"]["callExtraction"],
        "notAssessed"
    );
    assert!(unavailable.value["coverage"].get("linkage").is_none());
}

/// A site whose `from` is its own file (an import's) names that file once:
/// its row has no `path` beside `from`. A call's site, from a symbol, keeps
/// the `path` of the file that holds it.
#[test]
fn an_import_witness_names_its_file_once() {
    let dir = git_app(&[
        ("b.ts", "export function b() { return 1; }\n"),
        (
            "a.ts",
            "import { b } from './b';\nexport function run() { return b(); }\n",
        ),
    ]);
    let built = ingest_root(&dir.0, &dir.0.join("app"), None, false);
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    let out = ask(&dir.0, "witnesses", Some("a.ts"), |o| {
        o.edges = vec!["imports".into(), "calls".into()];
    });
    let rows = out.value["rows"].as_array().expect("rows");
    let import = rows
        .iter()
        .find(|row| row["edge"] == "imports")
        .unwrap_or_else(|| panic!("an import witness: {}", out.value));
    assert!(import.get("path").is_none(), "{import}");
    assert!(
        import["from"]
            .as_str()
            .is_some_and(|from| from.ends_with("a.ts")),
        "{import}"
    );
    let call = rows
        .iter()
        .find(|row| row["edge"] == "calls")
        .unwrap_or_else(|| panic!("a call witness: {}", out.value));
    assert_eq!(call["path"], "app/a.ts", "{call}");
}

#[test]
fn an_unresolved_call_on_a_typed_receiver_reports_the_type_as_written() {
    let source = "pub fn sync(client: &other_crate::lsp::Client) {\n    client.open_document(1);\n    missing();\n}\n";
    let dir = git_app(&[("lib.rs", source)]);
    ingest_root(&dir.0, &dir.0.join("app"), None, false);
    let rows = ask(&dir.0, "unresolved", Some("lib.rs#sync"), |_| {});
    let rows = rows.value["rows"].as_array().expect("rows").clone();
    let typed = rows
        .iter()
        .find(|row| row["targetName"] == "client.open_document")
        .unwrap_or_else(|| panic!("{rows:?}"));
    // The type path as written, without its reference or generic arguments.
    assert_eq!(typed["receiverType"], "other_crate::lsp::Client", "{typed}");
    let bare = rows
        .iter()
        .find(|row| row["targetName"] == "missing")
        .unwrap_or_else(|| panic!("{rows:?}"));
    assert!(bare.get("receiverType").is_none(), "{bare}");
}
