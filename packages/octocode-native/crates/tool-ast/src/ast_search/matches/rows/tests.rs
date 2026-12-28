use super::*;

fn diagnostic(code: &str) -> StructuralDiagnostic {
    StructuralDiagnostic {
        code: code.to_owned(),
        severity: "error".to_owned(),
        stage: "search".to_owned(),
        message: "failed".to_owned(),
        path: None,
        recovery: None,
    }
}

#[test]
fn diagnostic_errors_carry_only_declared_error_codes() {
    for (engine, wire) in [
        (octocode_syntax::structural::RULE_INVALID, "invalidPattern"),
        ("structural.file.unreadable", "fileReadFailed"),
        (octocode_syntax::structural::MATCH_DEADLINE, "timeout"),
        ("structural.unknown.failure", "executionFailed"),
    ] {
        assert_eq!(
            octocode_runtime_base::id::error_codes::as_str(
                diagnostic_error(&diagnostic(engine)).code
            ),
            wire,
            "{engine}"
        );
    }
}
