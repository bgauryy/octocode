use super::*;

#[test]
fn row_window_tools_fill_the_rows_share_and_other_tools_the_automatic_page() {
    let context = |response_window| ExecutionContext {
        cancellation: octocode_io::cancellation::Cancellation::new(),
        deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(5)),
        response_window,
        github_credential: None,
    };
    // A listing continues by its row offset: its pages fill the caller's page.
    assert!(ToolId::StructureSearch.pages_by_row_window());
    for tool in ToolId::ALL
        .into_iter()
        .filter(|tool| tool.family() == ToolFamily::Local)
    {
        for window in [Some(5_000), Some(50_000)] {
            let expected = if tool.pages_by_row_window() {
                window
            } else {
                Some(20_000)
            };
            assert_eq!(
                local_response_window(tool, &context(window), 20_000),
                expected,
                "{tool} {window:?}"
            );
        }
        assert_eq!(
            local_response_window(tool, &context(None), 20_000),
            Some(20_000),
            "{tool}"
        );
    }
    assert_eq!(
        local_response_window(ToolId::LspSearch, &context(None), 0),
        None
    );
}
