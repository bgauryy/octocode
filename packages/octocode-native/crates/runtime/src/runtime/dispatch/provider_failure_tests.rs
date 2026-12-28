use super::*;
use octocode_test_support::json_fixture;
use serde_json::json;

/// A tool's typed remaining notes survive dispatch; a bare value has none.
#[test]
fn payload_and_tool_errors_share_failure_classification() {
    for code in [
        ErrorCode::ClassificationRateLimited,
        ErrorCode::ClassificationProviderUnavailable,
        ErrorCode::NotFound,
    ] {
        let payload = DomainResult::payload(json!({"errorCode":code}), Some("error"));
        let typed = DomainResult::from(octocode_runtime_base::response::result::ToolError::new(
            code, "failure",
        ));
        assert_eq!(payload.failure, typed.failure, "{code}");
    }
    assert_eq!(
        DomainResult::payload(json_fixture(r#"{"error": "failed"}"#), Some("error")).failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Unservable)
    );
    assert!(
        DomainResult::payload(
            json_fixture(r#"{"errorCode": "classificationRateLimited"}"#),
            None
        )
        .failure
        .is_none()
    );
}

#[test]
fn tool_error_rows_take_their_failure_kind_from_the_error_code() {
    let unresolved = value_result(json_fixture(
        r#"{"status": "error", "errorCode": "notFound"}"#,
    ));
    assert_eq!(
        unresolved.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::CorrectInput)
    );
    let missing = value_result(json_fixture(
        r#"{"status": "error", "errorCode": "notFound"}"#,
    ));
    assert_eq!(
        missing.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::CorrectInput)
    );
    let other = value_result(json_fixture(
        r#"{"status": "error", "errorCode": "serverUnavailable"}"#,
    ));
    assert_eq!(
        other.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Unservable)
    );
    assert_eq!(
        value_result(json_fixture(r#"{"status": "error"}"#)).failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Unservable)
    );
}

#[test]
fn typed_parse_failure_is_a_row_error_not_a_worker_failure() {
    let row = parse_query::<std::collections::BTreeMap<String, usize>>(json_fixture(
        r#"{"offset": 1.5}"#,
    ))
    .expect_err("fraction");
    assert_eq!(row.status, Some("error"));
    assert_eq!(row.data["errorCode"], "invalidInput");
}

#[test]
fn every_error_row_has_one_shape() {
    let next = json_fixture(r#"{"retry": {"tool": "localSearch", "query": {"path": "/r"}}}"#);
    let row = DomainResult::failure(
        ErrorCode::NotFound,
        "Path does not exist: /r",
        vec!["Verify the path exists.".into()],
        Some(next.clone()),
    );
    assert_eq!(row.status, Some("error"));
    assert_eq!(
        row.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::CorrectInput)
    );
    let keys: Vec<&str> = row
        .data
        .as_object()
        .expect("record")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["error", "errorCode", "hints", "next"]);
    assert_eq!(row.data["next"], next);

    let bare = DomainResult::failure(ErrorCode::ExecutionFailed, "failed", vec![], None);
    assert_eq!(
        bare.data,
        json_fixture(r#"{"error": "failed", "errorCode": "executionFailed"}"#)
    );
    assert_eq!(
        bare.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Unservable)
    );
}

/// A tool payload that reports `status: "error"` is an execution failure
/// on every path, including the GitHub history arms.
#[test]
fn error_status_payload_is_an_execution_failure() {
    let failed = value_result(json_fixture(
        r#"{"status": "error", "error": "compare failed"}"#,
    ));
    assert_eq!(failed.status, Some("error"));
    assert_eq!(
        failed.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Unservable)
    );
    let empty = value_result(json_fixture(r#"{"status": "empty"}"#));
    assert_eq!((empty.status, empty.failure), (Some("empty"), None));
    let ok = value_result(json_fixture(r#"{"items": []}"#));
    assert_eq!((ok.status, ok.failure), (None, None));
}

/// Contract validation already passed, so a row the typed parse rejects
/// is core/native drift. Every local tool reports it with one code.
#[test]
fn typed_shape_mismatch_is_invalid_input_for_every_local_tool() {
    let root = tempfile::tempdir().expect("fixture directory");
    let path = root.path().to_string_lossy().into_owned();
    let paths = PathPolicy::new(octocode_runtime_base::policy::path::PathPolicyConfig {
        workspace_root: Some(root.path().to_path_buf()),
        ..Default::default()
    })
    .expect("path policy");
    let security = ContentSecurity::new();
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    for (tool, query) in [
        (ToolId::LocalFetch, json_fixture(r#"{"path": 5}"#)),
        (ToolId::LocalSearch, json!({"path": path, "matchString": 5})),
        (
            ToolId::StructureSearch,
            json!({"operation": "tree", "path": 5}),
        ),
        (ToolId::StructureSearch, json!({"path": path})),
    ] {
        let row = execute_local(
            tool,
            &query,
            &context,
            &LocalEnv {
                memory_only: true,
                graph_home: None,
                lsp: None,
                cargo: None,
                paths: &paths,
                security: &security,
                clasify: false,
                graph_rows: None,
                graph_snapshots: None,
                local_index: None,
                saved_outlines: None,
            },
        )
        .unwrap_or_else(|_| panic!("{tool} returns a row"));
        assert_eq!(row.status, Some("error"), "{tool}");
        assert_eq!(
            row.data["errorCode"], "invalidInput",
            "{tool}: {}",
            row.data
        );
        assert_eq!(
            row.failure,
            Some(octocode_runtime_base::id::error_codes::ErrorClass::CorrectInput),
            "{tool}"
        );
    }
}

#[test]
fn a_non_local_tool_is_a_routing_error() {
    let root = tempfile::tempdir().expect("fixture directory");
    let paths = PathPolicy::new(octocode_runtime_base::policy::path::PathPolicyConfig {
        workspace_root: Some(root.path().to_path_buf()),
        ..Default::default()
    })
    .expect("path policy");
    let context = ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
        response_window: None,
        github_credential: None,
    };
    for tool in [ToolId::GhSearchCode, ToolId::LspSearch, ToolId::Clasify] {
        let routed = execute_local(
            tool,
            &json!({}),
            &context,
            &LocalEnv {
                memory_only: true,
                graph_home: None,
                lsp: None,
                cargo: None,
                paths: &paths,
                security: &ContentSecurity::new(),
                clasify: false,
                graph_rows: None,
                graph_snapshots: None,
                local_index: None,
                saved_outlines: None,
            },
        );
        assert!(
            matches!(routed, Err(ExecutionError::UnroutedTool)),
            "{tool}"
        );
    }
}

/// Every provider/transport row states each fact once, in one order, with
/// absent facts omitted; a status the code already names (`rateLimited` is
/// 429) is not repeated as `httpStatus`.
#[test]
fn provider_rows_have_one_shape() {
    let next = json_fixture(
        r#"{
            "retry": {"tool": "artifactSearch", "query": {"queries": []}}
        }"#,
    );
    let row = DomainResult::provider(
        ErrorCode::RateLimited,
        "slow down",
        vec!["Wait.".into()],
        Some(next.clone()),
        Upstream {
            retryable: true,
            http_status: Some(429),
            rate_limit: Some(json_fixture(
                r#"{"resource": "core", "retryAfterSeconds": 60}"#,
            )),
        },
    );
    assert_eq!(row.status, Some("error"));
    assert_eq!(
        row.failure,
        Some(octocode_runtime_base::id::error_codes::ErrorClass::Transient)
    );
    let keys: Vec<&str> = row
        .data
        .as_object()
        .expect("record")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "error",
            "errorCode",
            "retryable",
            "rateLimit",
            "hints",
            "next"
        ]
    );
    let bare = DomainResult::provider(
        ErrorCode::Transport,
        "Network connection failed",
        vec![],
        None,
        Upstream::default(),
    );
    assert_eq!(
        bare.data,
        json_fixture(
            r#"{
                "error": "Network connection failed",
                "errorCode": "transport",
                "retryable": false
            }"#
        ),
        "retryable is stated only when true"
    );
    // Registry and language-server rows use the same builder; an
    // emitter's own retry verdict wins over the derived one.
    let lsp = provider_failure(
        ToolId::LspSearch,
        "crashed".into(),
        ErrorCode::ServerCrashed,
        vec!["h".into()],
        None,
        Some(true),
    );
    assert_eq!(
        lsp.data,
        json_fixture(
            r#"{
                "error": "crashed",
                "errorCode": "serverCrashed",
                "retryable": true,
                "hints": ["h"]
            }"#
        )
    );
}

/// B233: the calling tool's own recovery decides a shared code. A
/// ghGetFileContent bad pattern names its repair in the message, so it
/// carries no hint; a `notFound` on securityCheck or artifactSearch gets that
/// tool's own package or advisory recovery, never the shared path advice.
#[test]
fn the_calling_tools_own_recovery_decides_the_hint() {
    let failure =
        |tool, code| provider_failure(tool, "miss".into(), code, vec![], Some(404), None).data;
    let pattern = failure(ToolId::GhGetFileContent, ErrorCode::InvalidPattern);
    assert!(pattern.get("hints").is_none(), "{pattern}");
    let security = failure(ToolId::SecurityCheck, ErrorCode::NotFound);
    let artifact = failure(ToolId::ArtifactSearch, ErrorCode::NotFound);
    let shared = octocode_runtime_base::response::output::NOT_FOUND_HINT;
    for (row, names) in [(&security, "GHSA"), (&artifact, "packageName")] {
        let hint = row["hints"][0].as_str().unwrap_or_default();
        assert!(hint.contains(names), "{row}");
        assert_ne!(hint, shared, "{row}");
    }
}

#[test]
fn http_status_is_carried_when_present_and_absent_when_not() {
    let with = provider_failure(
        ToolId::ArtifactSearch,
        "upstream said no".into(),
        ErrorCode::ProviderError,
        vec![],
        Some(429),
        None,
    );
    assert_eq!(with.data["httpStatus"], serde_json::json!(429));
    assert_eq!(with.data["errorCode"], "providerError");
    assert_eq!(with.data["retryable"], true);
    assert!(with.data["hints"][0].is_string());
    let without = provider_failure(
        ToolId::ArtifactSearch,
        "client-side".into(),
        ErrorCode::InvalidInput,
        vec![],
        None,
        None,
    );
    assert!(without.data.get("httpStatus").is_none(), "absence is valid");
    assert!(without.data.get("retryable").is_none(), "{}", without.data);
    // The message states the rejected field or the registry's reason; a
    // static hint would only restate it.
    assert!(without.data.get("hints").is_none(), "{}", without.data);

    for (code, status, retryable, hint_fragment) in [
        (ErrorCode::Authentication, Some(401), false, "credentials"),
        (ErrorCode::RateLimited, Some(429), true, "limit to reset"),
        (ErrorCode::HttpStatus, Some(408), true, "Retry once"),
        (ErrorCode::HttpStatus, Some(404), false, "httpStatus"),
        (ErrorCode::Timeout, None, true, "Retry once"),
        (
            ErrorCode::CapabilityUnavailable,
            None,
            false,
            "exact package lookup",
        ),
    ] {
        let failure = provider_failure(
            ToolId::ArtifactSearch,
            format!("{code} failure"),
            code,
            vec![],
            status,
            None,
        );
        assert_eq!(
            failure.data.get("retryable"),
            (octocode_runtime_base::id::error_class(failure.data["errorCode"].as_str().unwrap())
                == octocode_runtime_base::id::error_codes::ErrorClass::Transient)
                .then_some(&serde_json::json!(retryable)),
            "{code}"
        );
        assert!(
            failure.data["hints"][0]
                .as_str()
                .is_some_and(|hint| hint.contains(hint_fragment)),
            "{code}: {}",
            failure.data
        );
    }
}
