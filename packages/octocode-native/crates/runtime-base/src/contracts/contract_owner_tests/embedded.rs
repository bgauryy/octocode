use super::*;
use octocode_test_support::json_fixture;

#[test]
fn routing_uses_only_selected_contract_names_once() {
    use super::super::research_routing;
    assert_eq!(research_routing(&[]), "");
    assert_eq!(research_routing(&["unexpected"]), "");
    let presentation = super::super::cli_presentation().expect("presentation");
    let routing = &presentation["researchRouting"];
    let lead = routing["lead"].as_str().unwrap();
    let routes = routing["routes"].as_array().unwrap();
    assert_eq!(
        routes.len(),
        presentation["tools"].as_array().unwrap().len()
    );
    for route in routes {
        let name = route["name"].as_str().unwrap();
        let text = route["text"].as_str().unwrap();
        assert_eq!(
            research_routing(&[name, "unexpected", name]),
            format!("{lead} {text}.")
        );
    }
}

#[test]
fn cli_help_is_the_embedded_core_presentation() {
    let presentation = super::super::cli_presentation().expect("presentation");
    for tool in presentation["tools"].as_array().expect("tools") {
        assert_eq!(
            super::super::cli_tool_help(tool["name"].as_str().unwrap()),
            tool["help"].as_str()
        );
    }
}

/// Each tool's CLI trigger is a whole first sentence of its `<when>` text: it
/// ends where the text ends or where the next sentence starts, never inside an
/// abbreviation such as "e.g." that a lowercase word follows.
#[test]
fn cli_tool_trigger_is_a_whole_sentence() {
    let presentation = super::super::cli_presentation().expect("presentation");
    for tool in presentation["tools"].as_array().expect("tools") {
        let name = tool["name"].as_str().expect("tool name");
        let description = tool["mcp"]["description"].as_str().expect("description");
        let when = description
            .strip_prefix("<when>")
            .and_then(|rest| rest.split("</when>").next())
            .unwrap_or(description);
        let trigger = super::super::cli_tool_trigger(name).expect("tool trigger");
        let rest = when
            .strip_prefix(trigger)
            .unwrap_or_else(|| panic!("{name}: {trigger:?} does not start {when:?}"));
        let next = rest.strip_prefix(". ").map(str::trim_start);
        assert!(
            rest.is_empty()
                || rest == "."
                || next.is_some_and(|next| !next.starts_with(char::is_lowercase)),
            "{name}: trigger {trigger:?} stops mid-sentence before {rest:?}"
        );
    }
}

/// Every classification notice native renders is authored in the
/// embedded contract.
#[test]
fn every_classification_notice_comes_from_the_contract() {
    for key in ["failedWithRead", "failed", "imageInspection"] {
        assert!(
            !super::super::classification_notice(key).is_empty(),
            "classificationNotices.{key}"
        );
    }
}

#[test]
fn syntax_operation_is_rejected_without_core_alias() {
    assert!(
        validate_built_query(
            "structureSearch",
            json_fixture(r#"{"operation": "syntax", "path": "/tmp/lib.rs"}"#),
        )
        .is_err()
    );
}

#[test]
fn each_tool_span_parses_to_its_contract_entry() {
    // `tool_contract` parses one tool from its span when the full contract
    // is not yet parsed; every span must yield exactly `tools[i]`.
    let contract = super::super::parsed_contract().expect("generated contract");
    let tools = contract["tools"].as_array().expect("tool array");
    assert_eq!(
        super::super::generated::CONTRACT_TOOL_SPANS.len(),
        tools.len()
    );
    for ((start, end), (tool, id)) in super::super::generated::CONTRACT_TOOL_SPANS
        .iter()
        .zip(tools.iter().zip(super::super::ToolId::ALL))
    {
        let parsed: serde_json::Value =
            serde_json::from_str(&contract_json()[*start..*end]).expect("span JSON");
        assert_eq!(&parsed, tool, "{id}");
        assert_eq!(
            super::super::tool_contract(id).expect("tool contract"),
            tool
        );
        assert_eq!(
            super::super::tool_contract_named(id.as_str())
                .expect("known tool")
                .expect("tool contract"),
            tool
        );
    }
    assert!(super::super::tool_contract_named("nope").is_none());
}

#[test]
fn embedded_contract_is_compact_json() {
    // Every artifact embeds the contract, so the build re-serializes it
    // compactly (the source is pretty-printed at 3.4x the size).
    let text = contract_json();
    // Its size budget is core's (`enforcementSchemaReuse.test.ts`).
    assert!(!text.contains('\n'), "embedded contract is pretty-printed");
    assert!(
        !super::super::generated::CLI_PRESENTATION_JSON.contains('\n'),
        "embedded CLI presentation is pretty-printed"
    );
}

#[test]
fn each_presentation_mcp_span_matches_full_presentation() {
    let text = super::super::generated::CLI_PRESENTATION_JSON;
    let full = super::super::cli_presentation().expect("embedded presentation");
    let (inst_start, inst_end) = super::super::generated::CLI_PRESENTATION_INSTRUCTIONS_SPAN;
    let parsed_inst: serde_json::Value =
        serde_json::from_str(&text[inst_start..inst_end]).expect("instructions span JSON");
    assert_eq!(&parsed_inst, &full["instructions"]);

    let tools = full["tools"].as_array().expect("presentation tools");
    assert_eq!(
        super::super::generated::CLI_PRESENTATION_MCP_SPANS.len(),
        tools.len()
    );
    for (&(name, start, end), tool) in super::super::generated::CLI_PRESENTATION_MCP_SPANS
        .iter()
        .zip(tools.iter())
    {
        assert_eq!(Some(name), tool["name"].as_str());
        let parsed_mcp: serde_json::Value =
            serde_json::from_str(&text[start..end]).expect("mcp span JSON");
        assert_eq!(&parsed_mcp, &tool["mcp"], "{name}");
        if let Some(id) = super::super::ToolId::from_name(name) {
            assert_eq!(
                super::super::published_input_schema(id),
                Some(&tool["mcp"]["inputSchema"]),
                "{name} inputSchema"
            );
        }
    }
    let mcp_doc = super::super::mcp_presentation().expect("mcp presentation");
    assert_eq!(&mcp_doc["instructions"], &full["instructions"]);
}

#[test]
fn generated_contract_is_enforcement_only() {
    // Presentation and MCP instructions are core-delivered by the JS
    // layers; the embed carries machine-enforced surfaces exclusively.
    let contract = super::super::parsed_contract().expect("generated contract");
    let top = contract.as_object().expect("contract object");
    for forbidden in ["mcpInstructions", "mcpInstructionTable"] {
        assert!(!top.contains_key(forbidden), "top-level {forbidden}");
    }
    for tool in contract["tools"].as_array().expect("tool array") {
        let name = tool["name"].as_str().expect("tool name");
        let object = tool.as_object().expect("tool object");
        for forbidden in ["description", "examples", "annotations"] {
            assert!(!object.contains_key(forbidden), "{name}.{forbidden}");
        }
        assert!(
            object.contains_key("title")
                && object.contains_key("querySchema")
                && object.contains_key("inputSchema")
                && object.contains_key("outputSchema")
                && !object.contains_key("rules"),
            "{name} enforcement fields"
        );
    }
}

#[test]
fn embedded_contract_is_the_unmodified_config_output() {
    // The embed is compact; it must still be the exact generated JSON document.
    const SOURCE: &str =
        include_str!("../../../../../../octocode-config/contract/tool-contract.json");
    let source: serde_json::Value = serde_json::from_str(SOURCE).expect("source JSON");
    let embedded: serde_json::Value = serde_json::from_str(contract_json()).expect("embedded JSON");
    assert_eq!(
        embedded, source,
        "embedded contract differs from its source"
    );
}

#[test]
fn scoped_mcp_presentation_never_retains_unlisted_definitions() {
    let full = super::super::cli_presentation().expect("presentation");
    for names in [
        vec!["localFetch"],
        vec!["ghStructure", "ghSearchCode"],
        vec![],
    ] {
        let doc = super::super::mcp_presentation_for(|name| names.contains(&name))
            .expect("scoped presentation");
        let entries = doc["tools"].as_array().expect("tools");
        assert_eq!(entries.len(), names.len());
        assert_eq!(doc["instructions"], full["instructions"]);
        for name in names {
            let find = |tools: &[serde_json::Value]| {
                tools.iter().position(|t| t["name"] == name).expect("entry")
            };
            let all = full["tools"].as_array().expect("all");
            assert_eq!(entries[find(entries)]["mcp"], all[find(all)]["mcp"]);
        }
    }
    for (name, description) in full["agentText"]["resources"]
        .as_object()
        .expect("resources")
    {
        assert_eq!(
            super::super::resource_description(name),
            description.as_str()
        );
    }
    assert!(super::super::resource_description("unknown").is_none());
}

#[test]
fn def_spans_security_span_and_continuation_tables_match_full_contract() {
    let full = super::super::parsed_contract().expect("contract");
    let defs = full["$defs"].as_object().expect("$defs");
    assert_eq!(
        super::super::generated::CONTRACT_DEF_SPANS.len(),
        defs.len()
    );
    for &(name, start, end) in &super::super::generated::CONTRACT_DEF_SPANS {
        let slice = &super::super::generated::CONTRACT_JSON[start..end];
        let parsed: serde_json::Value = serde_json::from_str(slice).expect("def json");
        assert_eq!(&parsed, &defs[name], "$defs/{name}");
    }
    let sec_raw = super::super::contract_security_json().expect("security json");
    let sec_val: serde_json::Value = serde_json::from_str(sec_raw).expect("security parse");
    assert_eq!(sec_val, full["security"]);

    for tool in crate::id::ToolId::ALL {
        let entry = &full["continuationChannels"][tool.as_str()];
        let expected_collections: Vec<&str> = entry["collections"]
            .as_array()
            .expect("collections")
            .iter()
            .map(|v| v.as_str().expect("str"))
            .collect();
        assert_eq!(
            super::super::tool_continuation_collections(tool),
            expected_collections.as_slice(),
            "collections for {}",
            tool.as_str()
        );
        let expected_linear: Vec<&str> = entry["row"]
            .as_object()
            .expect("row")
            .iter()
            .filter_map(|(k, v)| (v == "linear" || v["kind"] == "linear").then_some(k.as_str()))
            .collect();
        assert_eq!(
            super::super::tool_linear_row_channels(tool),
            expected_linear.as_slice(),
            "linear row channels for {}",
            tool.as_str()
        );
    }
}
