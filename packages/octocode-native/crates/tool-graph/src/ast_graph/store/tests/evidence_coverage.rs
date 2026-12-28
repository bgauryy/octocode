use super::*;

fn mixed_sources() -> (Fixture, GraphOutput) {
    let dir = git_app(&[
        (
            "linked.ts",
            "function target() {} export function run() { target(); target(); }\n",
        ),
        ("empty.ts", "export function empty() {}\n"),
        ("labels.cfg", "target = 1\n"),
        ("quiet.py", "def quiet():\n    return 42\n"),
    ]);
    let built = ingest_with_callless_provider(&dir.0, &dir.0.join("app"));
    assert_eq!(built.class, ExitClass::Success, "{}", built.value);
    (dir, built)
}

fn evidence(dir: &Path, operation: &str, target: Option<&str>, to: Option<&str>) -> GraphOutput {
    ask(dir, operation, target, |options| {
        if operation == "witnesses" {
            options.edges = vec!["calls".into()];
            options.to = to.map(str::to_owned);
        }
    })
}

fn change_manifest(built: &GraphOutput, update: impl FnOnce(&mut serde_json::Value)) {
    let graph_dir = PathBuf::from(built.value["dir"].as_str().unwrap());
    let mut manifest = read_manifest(&graph_dir).unwrap();
    update(&mut manifest);
    std::fs::write(
        graph_dir.join(MANIFEST_FILE),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
}

#[test]
fn evidence_source_scope_distinguishes_supported_empty_unsupported_and_unknown() {
    let (dir, built) = mixed_sources();
    for operation in ["witnesses", "unresolved"] {
        for (target, language, status) in [
            ("labels.cfg", "TOML conformance", "unsupported"),
            ("quiet.py", "python", "supported"),
        ] {
            let out = evidence(&dir.0, operation, Some(target), None);
            assert_eq!(out.class, ExitClass::Empty, "{}", out.value);
            assert_eq!(out.value["pagination"]["total"], 0);
            let coverage = &out.value["coverage"];
            assert_eq!(coverage["language"], language);
            assert_eq!(coverage["callExtraction"], status);
            assert!(coverage.get("linkage").is_none(), "{coverage}");
            if status == "unsupported" {
                assert!(
                    coverage["warning"]
                        .as_str()
                        .unwrap()
                        .contains("do not establish absence")
                );
            }
        }
        let empty = evidence(&dir.0, operation, Some("empty.ts"), None);
        assert_eq!(empty.value["pagination"]["total"], 0);
        assert!(empty.value["coverage"].get("linkage").is_none());
        assert!(
            empty.value["coverage"].get("warning").is_none(),
            "supported extraction needs no warning: {}",
            empty.value
        );
    }

    change_manifest(&built, |manifest| {
        manifest["callExtractionByLanguage"]
            .as_object_mut()
            .unwrap()
            .remove("python");
        manifest["linkageByLanguage"]
            .as_object_mut()
            .unwrap()
            .remove("python");
    });
    for operation in ["witnesses", "unresolved"] {
        let unknown = evidence(&dir.0, operation, Some("quiet.py"), None);
        assert_eq!(unknown.value["pagination"]["total"], 0);
        assert_eq!(unknown.value["coverage"]["callExtraction"], "notAssessed");
        assert!(unknown.value["coverage"].get("linkage").is_none());
        assert!(
            unknown.value["coverage"]["warning"]
                .as_str()
                .unwrap()
                .contains("do not establish absence")
        );
    }
}

#[test]
fn mixed_evidence_coverage_includes_sources_without_rows_and_ignores_destination_scope() {
    let (dir, built) = mixed_sources();
    for operation in ["witnesses", "unresolved"] {
        let out = evidence(&dir.0, operation, None, None);
        let coverage = &out.value["coverage"];
        assert!(coverage.get("language").is_none(), "{coverage}");
        assert_eq!(coverage["callExtraction"], "notAssessed");
        assert!(coverage.get("linkage").is_none(), "{coverage}");
        let warning = coverage["warning"].as_str().unwrap();
        assert!(warning.contains("unsupported=[TOML conformance]"));
        assert!(warning.contains("supported=[python, typescript]"));
        assert!(warning.contains("all source languages"));
        assert!(warning.contains("destination and evidence filters do not narrow"));
        if operation == "witnesses" {
            for destination in ["linked.ts#target", "labels.cfg", "quiet.py"] {
                let filtered = evidence(&dir.0, operation, None, Some(destination));
                assert_eq!(filtered.value["coverage"], *coverage, "{}", filtered.value);
            }
        }
    }
    let source = evidence(&dir.0, "witnesses", Some("labels.cfg"), None);
    let both = evidence(
        &dir.0,
        "witnesses",
        Some("labels.cfg"),
        Some("linked.ts#target"),
    );
    assert_eq!(both.value["coverage"], source.value["coverage"]);
    assert_eq!(both.value["coverage"]["language"], "TOML conformance");

    change_manifest(&built, |manifest| {
        manifest["callExtractionByLanguage"]
            .as_object_mut()
            .unwrap()
            .remove("python");
    });
    for operation in ["witnesses", "unresolved"] {
        let out = evidence(&dir.0, operation, None, None);
        let warning = out.value["coverage"]["warning"].as_str().unwrap();
        assert!(warning.contains("unsupported=[TOML conformance]"));
        assert!(warning.contains("notAssessed=[python]"));
        assert!(out.value["coverage"].get("linkage").is_none());
    }
}

#[test]
fn single_language_empty_evidence_preserves_recorded_capability() {
    for (path, source, language, status) in [
        (
            "quiet.py",
            "def quiet():\n    return 42\n",
            "python",
            "supported",
        ),
        (
            "labels.cfg",
            "target = 1\n",
            "TOML conformance",
            "unsupported",
        ),
    ] {
        let dir = git_app(&[(path, source)]);
        let built = ingest_with_callless_provider(&dir.0, &dir.0.join("app"));
        for operation in ["witnesses", "unresolved"] {
            let out = evidence(&dir.0, operation, None, None);
            assert_eq!(out.value["pagination"]["total"], 0);
            assert_eq!(out.value["coverage"]["language"], language);
            assert_eq!(out.value["coverage"]["callExtraction"], status);
        }
        change_manifest(&built, |manifest| {
            manifest
                .as_object_mut()
                .unwrap()
                .remove("callExtractionByLanguage");
        });
        for operation in ["witnesses", "unresolved"] {
            let out = evidence(&dir.0, operation, None, None);
            assert_eq!(out.value["coverage"]["callExtraction"], "notAssessed");
            assert_eq!(out.value["coverage"]["language"], language);
        }
    }
}

#[test]
fn aggregate_evidence_capability_uses_snapshot_values_and_survives_paging() {
    let (dir, built) = mixed_sources();
    for (recorded, expected) in [(true, "supported"), (false, "unsupported")] {
        change_manifest(&built, |manifest| {
            for capability in manifest["callExtractionByLanguage"]
                .as_object_mut()
                .unwrap()
                .values_mut()
            {
                *capability = serde_json::json!(recorded);
            }
        });
        for operation in ["witnesses", "unresolved"] {
            let out = evidence(&dir.0, operation, None, None);
            assert_eq!(out.value["coverage"]["callExtraction"], expected);
            assert!(out.value["coverage"].get("linkage").is_none());
            if operation == "witnesses" {
                for offset in 0..2 {
                    let page = ask(&dir.0, operation, None, |options| {
                        options.edges = vec!["calls".into()];
                        options.limit = Some(1);
                        options.offset = Some(offset);
                    });
                    if offset == 0 {
                        assert_eq!(page.value["coverage"], out.value["coverage"]);
                    } else {
                        assert!(page.value.get("coverage").is_none());
                    }
                    assert_eq!(page.value["pagination"]["total"], 2);
                    assert_eq!(page.value["rows"].as_array().unwrap().len(), 1);
                    assert_eq!(
                        crate::ast_graph::test_support::next_offset(&page).is_some(),
                        offset == 0
                    );
                }
            }
        }
    }
}

/// The supported-case sentence repeats the tool description; only a language
/// whose call extraction is unsupported or not assessed changes what an empty
/// answer means, so only it carries a warning.
#[test]
fn a_warning_accompanies_only_coverage_that_changes_the_conclusion() {
    let (dir, _) = mixed_sources();
    for operation in ["witnesses", "unresolved", "callers", "callees"] {
        let supported = evidence(&dir.0, operation, Some("linked.ts"), None);
        assert_eq!(
            supported.value["coverage"]["callExtraction"], "supported",
            "{operation}: {}",
            supported.value
        );
        assert!(
            supported.value["coverage"].get("warning").is_none(),
            "{operation}: {}",
            supported.value
        );
        let unsupported = evidence(&dir.0, operation, Some("labels.cfg"), None);
        assert!(
            unsupported.value["coverage"]["warning"].is_string(),
            "{operation}: {}",
            unsupported.value
        );
    }
}

/// `evidence` asking `passes` by name: the answer `argumentCoverage`
/// qualifies.
fn passes_evidence(dir: &Path, operation: &str, target: Option<&str>) -> GraphOutput {
    ask(dir, operation, target, |options| {
        options.edges = vec!["passes".into()];
    })
}

/// `argumentCoverage` qualifies argument-slot rows: an answer that admits
/// none (calls only) does not state it.
#[test]
fn argument_coverage_accompanies_only_answers_admitting_passes() {
    let (dir, _) = mixed_sources();
    for operation in ["witnesses", "unresolved"] {
        let calls = ask(&dir.0, operation, None, |options| {
            options.edges = vec!["calls".into()];
        });
        assert!(
            calls.value.get("argumentCoverage").is_none(),
            "{operation}: {}",
            calls.value
        );
        let passes = passes_evidence(&dir.0, operation, None);
        assert!(
            passes.value["argumentCoverage"].is_object(),
            "{operation}: {}",
            passes.value
        );
    }
}

/// `argumentCoverage` describes the languages of the selected sources; the
/// snapshot's other languages concern none of the rows.
#[test]
fn argument_coverage_lists_only_the_selected_sources_languages() {
    let (dir, _) = mixed_sources();
    let stats = ask(&dir.0, "stats", None, |options| {
        options.view = Some("details".into());
    });
    let all = stats.value["argumentCoverage"]["byLanguage"]
        .as_object()
        .unwrap();
    for operation in ["witnesses", "unresolved"] {
        let whole = passes_evidence(&dir.0, operation, None);
        assert_eq!(
            whole.value["argumentCoverage"]["byLanguage"]
                .as_object()
                .unwrap(),
            all,
            "{operation}"
        );
        let one = passes_evidence(&dir.0, operation, Some("linked.ts"));
        let languages = one.value["argumentCoverage"]["byLanguage"]
            .as_object()
            .unwrap();
        assert!(
            languages.keys().all(|language| language == "typescript"),
            "{operation}: {}",
            one.value["argumentCoverage"]
        );
        assert_eq!(
            languages.get("typescript"),
            all.get("typescript"),
            "{operation}"
        );
    }
}
