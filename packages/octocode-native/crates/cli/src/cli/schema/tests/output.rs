use super::*;

/// The output view is the meaning of each output field and coverage reason,
/// the same one the MCP resource serves.
#[test]
fn the_output_view_is_the_tools_output_reference() {
    let m = machine(&[]);
    let view = tool_view(&m, "localSearch", Some("output"), None).expect("output view");
    assert_eq!(view["name"], "localSearch");
    assert!(!view["fields"].is_null());
    assert_eq!(crate::cli::schema::output_of("localSearch"), Some(view));
    assert_eq!(crate::cli::schema::output_of("noSuchTool"), None);
}

#[test]
fn output_views_expose_the_embedded_collection_routes_for_lossless_reassembly() {
    let m = machine(&[]);
    let contract = octocode_runtime_base::contracts::parsed_contract().expect("embedded contract");
    for tool in contract["tools"].as_array().expect("tools") {
        let name = tool["name"].as_str().expect("tool name");
        let view = tool_view(&m, name, Some("output"), None).expect("output view");
        for field in ["collectionPaths", "collectionRefs"] {
            assert_eq!(view.get(field), tool.get(field), "{name}: {field}");
        }
    }
}

/// A tool's output view lists the coverage reasons that tool can emit, not
/// the one dictionary of every tool: a GitHub search reads no language
/// server reason, a language server read no provider cap.
#[test]
fn each_output_view_lists_only_the_reasons_its_tool_emits() {
    let m = machine(&[]);
    let reasons = |name: &str| {
        let view = tool_view(&m, name, Some("output"), None).expect("output view");
        view["partialReasons"]
            .as_object()
            .unwrap_or_else(|| panic!("{name} lists reasons: {view}"))
            .clone()
    };
    let (repo, lsp, search) = (
        reasons("ghSearchCode"),
        reasons("lspSearch"),
        reasons("localSearch"),
    );
    assert!(repo.contains_key("providerResultCap"));
    assert!(!repo.contains_key("serverUnhealthy"));
    assert!(lsp.contains_key("serverUnhealthy") && !lsp.contains_key("providerResultCap"));
    assert!(search.contains_key("binaryQuit") && !search.contains_key("walkWindow"));
    assert_ne!(repo, lsp);
}

/// The output text an agent reads states every field meaning, coverage
/// reason and collection route the JSON view states, in less space.
#[test]
fn the_output_text_states_every_field_reason_and_route() {
    let m = machine(&[]);
    let contract = octocode_runtime_base::contracts::parsed_contract().expect("embedded contract");
    for tool in contract["tools"].as_array().expect("tools") {
        let name = tool["name"].as_str().expect("tool name");
        let view = tool_view(&m, name, Some("output"), None).expect("output view");
        let shown = crate::cli::schema::text::output(&view);
        assert!(serde_json::from_str::<Value>(&shown).is_err(), "{name}");
        let lines: Vec<&str> = shown.lines().collect();
        for (path, meaning) in view["fields"].as_object().expect("fields") {
            let line = format!("{path}: {}", meaning.as_str().expect("meaning"));
            assert!(lines.contains(&line.as_str()), "{name}: {line}");
        }
        for (reason, meaning) in view["partialReasons"].as_object().into_iter().flatten() {
            let line = format!("  {reason}: {}", meaning.as_str().expect("meaning"));
            assert!(lines.contains(&line.as_str()), "{name}: {line}");
        }
        for path in view["collectionPaths"].as_array().into_iter().flatten() {
            assert!(
                shown.contains(path.as_str().expect("path")),
                "{name}: {path}"
            );
        }
        for reference in view["collectionRefs"].as_array().into_iter().flatten() {
            let keys: Vec<&String> = reference.as_object().expect("route").keys().collect();
            assert_eq!(keys, ["path", "target"], "{name}: {reference}");
            let route = format!(
                "{} as {}",
                reference["path"].as_str().expect("path"),
                reference["target"].as_str().expect("target")
            );
            assert!(shown.contains(&route), "{name}: {route}");
        }
        assert!(shown.len() < view.to_string().len(), "{name}");
    }
}
