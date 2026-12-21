use super::build;
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

fn presentation() -> &'static Value {
    octocode_runtime_base::contracts::cli_presentation().expect("embedded presentation")
}

/// A catalog with the named tools available.
fn catalog(available: &[&str], presentation: Value, lsp_servers: Value) -> Value {
    let tools = presentation_tools()
        .into_iter()
        .map(|name| json!({"name": name, "available": available.contains(&name.as_str())}))
        .collect::<Vec<_>>();
    json!({"tools": tools, "presentation": presentation, "lspServers": lsp_servers})
}

fn presentation_tools() -> Vec<String> {
    presentation()["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

fn names(tools: &[Value]) -> Vec<&str> {
    tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect()
}

#[test]
fn lists_available_tools_in_catalog_order_with_published_inputs() {
    let catalog = catalog(
        &["localSearch", "localFetch"],
        json_fixture(r#"{"selection": false}"#),
        json!([]),
    );
    let listing = build(presentation(), &catalog).expect("listing");
    let expected = presentation_tools()
        .into_iter()
        .filter(|name| ["localSearch", "localFetch"].contains(&name.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(names(&listing.tools), expected);
    for tool in &listing.tools {
        assert!(tool.get("title").is_none(), "{tool}");
        assert!(tool["description"].is_string(), "{tool}");
        assert!(tool["inputSchema"].is_object(), "{tool}");
        assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
    }
}

/// The served instructions are core's composition for exactly the listed
/// tools (byte equality with core is the runtime's `compose_instructions`
/// test), with no CLI notes.
#[test]
fn instructions_are_core_s_composition_for_the_listed_tools() {
    let optional: Vec<String> = presentation()["instructions"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .filter_map(|block| block["tool"].as_str().map(str::to_owned))
        .collect();
    assert!(optional.iter().any(|name| name == "clasify"));
    let plain: Vec<String> = presentation_tools()
        .into_iter()
        .filter(|name| !optional.contains(name))
        .collect();
    let mut sets: Vec<Vec<String>> = vec![
        vec!["localSearch".into()],
        plain.clone(),
        presentation_tools(),
    ];
    sets.extend(optional.iter().map(|name| {
        let mut set = plain.clone();
        set.push(name.clone());
        set
    }));
    for set in sets {
        let available: Vec<&str> = set.iter().map(String::as_str).collect();
        let catalog = catalog(
            &available,
            json_fixture(r#"{"selection": true}"#),
            json!([]),
        );
        let text = build(presentation(), &catalog)
            .expect("listing")
            .instructions;
        assert_eq!(
            text,
            octocode_runtime_base::contracts::compose_instructions(presentation(), |name| {
                available.contains(&name)
            }),
            "{available:?}"
        );
        assert!(!text.contains("<cli>"), "{text}");
        // A tool that is not listed is not named, by its block or by a route.
        for name in presentation_tools() {
            if !available.contains(&name.as_str()) {
                assert!(!text.contains(&name), "{name}: {text}");
            }
        }
    }
}

#[test]
fn lsp_search_names_the_resolved_language_servers() {
    let catalog = catalog(
        &["lspSearch"],
        json_fixture(r#"{"selection": false}"#),
        json_fixture(r#"["rust", "ts/js"]"#),
    );
    let listing = build(presentation(), &catalog).expect("listing");
    let description = listing.tools[0]["description"].as_str().expect("text");
    assert!(
        description.contains(" Servers found here: rust, ts/js.</when>"),
        "{description}"
    );
}

#[test]
fn every_enabled_tool_is_listed_with_its_exact_schema() {
    let available = presentation_tools();
    let names = available.iter().map(String::as_str).collect::<Vec<_>>();
    let catalog = catalog(&names, json_fixture(r#"{"selection": false}"#), json!([]));
    let listing = build(presentation(), &catalog).unwrap();
    assert_eq!(listing.tools.len(), available.len());
    for listed in listing.tools {
        let source = presentation()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == listed["name"])
            .unwrap();
        assert_eq!(listed["inputSchema"], source["mcp"]["inputSchema"]);
    }
}

#[test]
fn a_catalog_without_available_tools_is_an_error() {
    let catalog = catalog(&[], json_fixture(r#"{"selection": false}"#), json!([]));
    assert!(build(presentation(), &catalog).is_err());
}

#[test]
fn a_catalog_tool_without_a_presentation_is_an_error() {
    let catalog = json_fixture(
        r#"{
            "tools": [{"name": "unknownTool", "available": true}],
            "presentation": {"selection": false},
            "lspServers": []
        }"#,
    );
    let Err(message) = build(presentation(), &catalog) else {
        panic!("an unknown tool has no contract");
    };
    assert!(message.contains("unknownTool"), "{message}");
}

/// What `tools/list` sends is what core published: each entry, after the
/// MCP `Tool` the handler serves it as, is the presentation's `mcp`
/// definition, and its `inputSchema` is byte for byte the embedded one.
#[test]
fn tools_list_serves_the_core_published_definitions_byte_for_byte() {
    let names = presentation_tools();
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    for selection in [false, true] {
        let catalog = catalog(&names, json!({"selection": selection}), json!([]));
        let listing = build(presentation(), &catalog).expect("listing");
        for listed in listing.tools {
            let name = listed["name"].as_str().expect("name").to_owned();
            let source = presentation()["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .find(|tool| tool["name"] == name.as_str())
                .expect("presented");
            let mcp = &source
                .get("selection")
                .filter(|_| selection)
                .unwrap_or(source)["mcp"];
            let served: crate::cli::mcp_server::protocol::Tool =
                serde_json::from_value(listed).expect("an MCP tool definition");
            let wire = serde_json::to_value(&served).expect("serialized tool");
            let mut expected = mcp.clone();
            expected["name"] = json!(name);
            // The listing carries no title: the name labels the tool.
            if let Some(entry) = expected.as_object_mut() {
                entry.remove("title");
            }
            // Listing instructions, never served: every tool is listed here,
            // so each gated clause stays in the description and each gated
            // operation in the input schema.
            if let Some(entry) = expected.as_object_mut() {
                for key in ["gatedClauses", "gatedOperations", "gatedViews"] {
                    entry.remove(key);
                }
            }
            // The one runtime addition: the language servers this host has,
            // and ghStructure's readOnlyHint when materialize is exposed.
            if name == "lspSearch" {
                let text = mcp["description"].as_str().expect("description");
                expected["description"] =
                    json!(super::super::super::schema::with_lsp_servers(text, &[]));
            }
            if name == "ghStructure" {
                expected["annotations"] = json!({
                    "readOnlyHint": false,
                    "destructiveHint": false,
                    "idempotentHint": true,
                    "openWorldHint": true,
                });
            }
            assert_eq!(wire, expected, "{name} selection={selection}");
            assert_eq!(
                serde_json::to_string(&wire["inputSchema"]).expect("schema text"),
                serde_json::to_string(&mcp["inputSchema"]).expect("schema text"),
                "{name} selection={selection}"
            );
        }
    }
}

/// Instructions are stated once per connection: `initialize` carries them and
/// no `tools/list` entry repeats one of their statements, in either variant.
/// A host that copies server instructions into each tool's text (Codex code
/// mode does, per `ALL_TOOLS` entry) repeats them itself; this server must not.
#[test]
fn no_listed_tool_repeats_the_instructions() {
    use crate::cli::test_support::{instruction_sentences, strings_of};
    let names = presentation_tools();
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    for selection in [false, true] {
        let catalog = catalog(&names, json!({"selection": selection}), json!([]));
        let listing = build(presentation(), &catalog).expect("listing");
        let sentences = instruction_sentences(&listing.instructions);
        assert!(sentences.len() > 20, "{sentences:?}");
        for sentence in &sentences {
            assert_eq!(
                listing.instructions.matches(sentence).count(),
                1,
                "stated twice: {sentence}"
            );
        }
        for tool in &listing.tools {
            let text = strings_of(tool);
            for sentence in &sentences {
                assert!(
                    !text.contains(sentence),
                    "{} selection={selection} repeats: {sentence}",
                    tool["name"]
                );
            }
        }
    }
}

/// When local tools are disabled, `ghStructure` never advertises `materialize`
/// or points to disabled local tools in its MCP schema or description.
#[test]
fn gh_structure_omits_materialize_when_local_tools_are_disabled() {
    let catalog = catalog(
        &["ghSearchRepo", "ghStructure", "ghGetFileContent"],
        json!({"selection": false}),
        json!([]),
    );
    let listing = build(presentation(), &catalog).expect("listing");
    let gh_structure = listing
        .tools
        .iter()
        .find(|tool| tool["name"] == "ghStructure")
        .expect("ghStructure");
    let serialized = serde_json::to_string(gh_structure).expect("json");
    assert!(
        !serialized.contains("materialize"),
        "materialize leaked: {serialized}"
    );
    assert!(
        !serialized.contains("local tools"),
        "local tools leaked: {serialized}"
    );
    assert_eq!(
        gh_structure["annotations"]["readOnlyHint"], true,
        "{gh_structure}"
    );
}

/// The listing offers materialize exactly when admission takes it: the
/// tree it writes is read with localFetch, so a server with localSearch but
/// not localFetch lists ghStructure without it.
#[test]
fn materialize_is_listed_only_beside_its_reader() {
    let materialize_listed = |available: &[&str]| {
        let catalog = catalog(available, json!({"selection": false}), json!([]));
        let listing = build(presentation(), &catalog).expect("listing");
        let tool = listing
            .tools
            .iter()
            .find(|tool| tool["name"] == "ghStructure")
            .expect("ghStructure");
        tool["inputSchema"]["properties"]["queries"]["items"]["properties"]
            .get("materialize")
            .is_some()
    };
    let reader = octocode_runtime_base::execution::availability::MATERIALIZE_READER.as_str();
    assert!(!materialize_listed(&["ghStructure", "localSearch"]));
    assert!(materialize_listed(&["ghStructure", reader]));
}

/// Materialize writes under the home, so a catalog that reports memory
/// storage lists `ghStructure` without it even when local tools are listed.
#[test]
fn memory_storage_strips_materialize_from_ghstructure() {
    let names = presentation_tools();
    let names = names.iter().map(String::as_str).collect::<Vec<_>>();
    let property = |catalog: &Value| {
        let listing = build(presentation(), catalog).unwrap();
        let tool = listing
            .tools
            .into_iter()
            .find(|tool| tool["name"] == "ghStructure")
            .unwrap();
        let has_materialize = tool["inputSchema"]["properties"]["queries"]["items"]["properties"]
            .get("materialize")
            .is_some();
        let read_only = tool["annotations"]["readOnlyHint"].as_bool().unwrap();
        (has_materialize, read_only)
    };
    let mut catalog = catalog(&names, json_fixture(r#"{"selection": false}"#), json!([]));
    assert_eq!(property(&catalog), (true, false));
    catalog["persistentStorage"] = json!(true);
    assert_eq!(property(&catalog), (true, false));
    catalog["persistentStorage"] = json!(false);
    assert_eq!(property(&catalog), (false, true));
}

/// Every tool an entry of `presentation` gates a clause on, with the tool
/// that carries the clause and the clause's text.
fn gated_clauses() -> Vec<(String, String, String)> {
    presentation()["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .flat_map(|tool| {
            let name = tool["name"].as_str().expect("name").to_owned();
            tool["mcp"]["gatedClauses"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |clause| {
                    (
                        name.clone(),
                        clause["needs"].as_str().expect("needs").to_owned(),
                        clause["text"].as_str().expect("text").to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A description sends the agent to another section's tool only while that
/// tool is listed: without it the clause is gone and the tool unnamed, with
/// it the clause is served word for word. The entry never carries the
/// `gatedClauses` list itself.
#[test]
fn a_gated_clause_is_served_only_while_its_tool_is_listed() {
    let clauses = gated_clauses();
    assert!(!clauses.is_empty(), "the contract gates no clause");
    let all = presentation_tools();
    for (tool, needs, text) in clauses.clone() {
        let description = |listed: &[&str]| {
            let listing =
                build(presentation(), &catalog(listed, json!({}), json!([]))).expect("listing");
            let entry = listing
                .tools
                .iter()
                .find(|entry| entry["name"] == tool.as_str())
                .expect("tool")
                .clone();
            assert!(entry.get("gatedClauses").is_none(), "{tool}");
            entry["description"]
                .as_str()
                .expect("description")
                .to_owned()
        };
        let with: Vec<&str> = all.iter().map(String::as_str).collect();
        let without: Vec<&str> = with.iter().copied().filter(|name| *name != needs).collect();
        assert!(description(&with).contains(&text), "{tool} with {needs}");
        let lean = description(&without);
        assert!(!lean.contains(&needs), "{tool} still names {needs}: {lean}");
        // Every clause of the tool that needs it goes, and nothing else.
        let ungated = clauses
            .iter()
            .filter(|(of, need, _)| *of == tool && *need == needs)
            .fold(description(&with), |rest, (_, _, clause)| {
                rest.replacen(clause.as_str(), "", 1)
            });
        assert_eq!(lean, ungated, "{tool}");
    }
}

/// Every operation an entry of `presentation` gates on another tool: the tool
/// that carries it, the tool it needs and the operation.
fn gated_operations() -> Vec<(String, String, String)> {
    presentation()["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .flat_map(|tool| {
            let name = tool["name"].as_str().expect("name").to_owned();
            tool["mcp"]["gatedOperations"]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |gate| {
                    (
                        name.clone(),
                        gate["needs"].as_str().expect("needs").to_owned(),
                        gate["operation"].as_str().expect("operation").to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The operations a listed input schema offers its queries.
fn operations(entry: &Value) -> Vec<String> {
    let query = &entry["inputSchema"]["properties"]["queries"]["items"];
    let variants = query["anyOf"].as_array().or(query["oneOf"].as_array());
    let mut found = variants
        .into_iter()
        .flatten()
        .chain(std::iter::once(query))
        .flat_map(|row| {
            let operation = &row["properties"]["operation"];
            operation["enum"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .chain(operation.get("const").cloned())
        })
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    found.sort_unstable();
    found.dedup();
    found
}

/// A query operation that runs on another tool is offered only while that
/// tool is listed: without it the listed schema has no such operation, with
/// it the schema is the one core published.
#[test]
fn a_gated_operation_is_listed_only_while_its_tool_is_listed() {
    let gates = gated_operations();
    assert!(!gates.is_empty(), "the contract gates no operation");
    let all = presentation_tools();
    for (tool, needs, operation) in gates {
        let entry = |listed: &[&str]| {
            let listing =
                build(presentation(), &catalog(listed, json!({}), json!([]))).expect("listing");
            listing
                .tools
                .iter()
                .find(|entry| entry["name"] == tool.as_str())
                .expect("tool")
                .clone()
        };
        let with: Vec<&str> = all.iter().map(String::as_str).collect();
        let without: Vec<&str> = with.iter().copied().filter(|name| *name != needs).collect();
        let full = entry(&with);
        let lean = entry(&without);
        for served in [&full, &lean] {
            assert!(served.get("gatedOperations").is_none(), "{tool}");
            assert!(served.get("gatedViews").is_none(), "{tool}");
        }
        assert!(
            operations(&full).contains(&operation),
            "{tool} with {needs}"
        );
        assert!(
            !operations(&lean).contains(&operation),
            "{tool} still offers {operation} without {needs}"
        );
        assert!(
            operations(&lean).len() < operations(&full).len(),
            "{tool}: the lean schema keeps every other operation"
        );
        assert!(
            !lean["inputSchema"].to_string().contains(&needs),
            "{tool} still names {needs}"
        );
    }
}

/// A server whose settings turn every tool off says which settings to look
/// at.
#[test]
fn a_catalog_with_no_available_tool_names_the_settings_to_check() {
    let Err(error) = build(presentation(), &json!({"tools": []})) else {
        panic!("an empty catalog lists no tools");
    };
    assert!(error.contains("TOOLS_TO_RUN"), "{error}");
    assert!(error.contains("DISABLE_TOOLS"), "{error}");
    assert!(
        error.contains(
            octocode_runtime_base::config::field::TOOLS_PRESET
                .env_name()
                .unwrap()
        ),
        "{error}"
    );
}

#[test]
fn a_single_tool_never_routes_to_an_unlisted_peer() {
    let names = presentation_tools();
    for name in names.iter().filter(|name| !name.starts_with("graph")) {
        let listing = build(
            presentation(),
            &catalog(&[name], json!({"selection":false}), json!([])),
        )
        .expect("listing");
        let description = listing.tools[0]["description"]
            .as_str()
            .expect("description");
        for peer in names.iter().filter(|peer| *peer != name) {
            assert!(
                !description.contains(peer.as_str()),
                "{name} sends the caller to {peer}: {description}"
            );
        }
    }
}

#[test]
fn clone_only_recommends_materialize_when_the_reader_is_available() {
    let listing = build(
        presentation(),
        &catalog(
            &["ghCloneRepo", "ghStructure"],
            json!({"selection":false}),
            json!([]),
        ),
    )
    .expect("listing");
    for tool in listing.tools {
        assert!(
            !tool["description"]
                .as_str()
                .expect("description")
                .contains("materialize"),
            "{tool}"
        );
    }
}

#[test]
fn materialize_route_requires_storage_and_the_reader() {
    let mut machine = catalog(
        &["ghStructure", "localSearch", "localFetch"],
        json!({}),
        json!([]),
    );
    let has_route = |catalog: &Value| {
        build(presentation(), catalog)
            .expect("listing")
            .instructions
            .contains("materialize:true")
    };
    assert!(has_route(&machine));
    machine["persistentStorage"] = json!(false);
    assert!(!has_route(&machine));
    assert!(!has_route(&catalog(
        &["ghStructure", "localSearch"],
        json!({}),
        json!([])
    )));
}

#[test]
fn clasify_lists_only_the_readers_this_session_can_run() {
    for enabled in [
        vec!["clasify"],
        vec!["clasify", "localSearch"],
        vec!["clasify", "localFetch"],
        vec!["clasify", "ghGetFileContent"],
        vec!["clasify", "localFetch", "ghGetFileContent", "lspSearch"],
    ] {
        let listing =
            build(presentation(), &catalog(&enabled, json!({}), json!([]))).expect("listing");
        let tool = listing
            .tools
            .iter()
            .find(|tool| tool["name"] == "clasify")
            .expect("clasify");
        let input = &tool["inputSchema"];
        let fields = &input["properties"]["queries"]["items"]["properties"];
        let local = enabled.contains(&"localFetch");
        let files = local || enabled.contains(&"ghGetFileContent");
        assert_eq!(fields.get("source").is_some(), enabled.len() > 1);
        assert_eq!(fields.get("assets").is_some(), files);
        assert_eq!(fields.get("resources").is_some(), files);
        assert_eq!(fields["source"]["properties"].get("url").is_some(), local);
        assert!(fields.get("content").is_some());
        assert!(!input.to_string().contains("\"anyOf\":[]"), "{enabled:?}");
        for reader in [
            "localFetch",
            "ghGetFileContent",
            "localSearch",
            "lspSearch",
            "ghSearchCode",
        ] {
            assert_eq!(
                input.to_string().contains(reader),
                enabled.contains(&reader),
                "{enabled:?} {reader}"
            );
        }
    }
}

#[test]
fn github_routes_follow_the_selected_readers() {
    let instructions = |names: &[&str]| {
        build(
            presentation(),
            &catalog(names, json!({"selection":false}), json!([])),
        )
        .expect("listing")
        .instructions
    };
    let code = instructions(&["ghSearchCode", "ghStructure", "ghGetFileContent"]);
    assert!(code.lines().any(|line| line.contains("ghSearchCode")
        && line.contains("ghGetFileContent")
        && line.contains("commitSha")));
    assert!(
        code.lines()
            .any(|line| line.contains("ghStructure") && line.contains("parent"))
    );
    assert!(!code.contains("ghSearchRepo"));
    assert!(!instructions(&["ghGetFileContent"]).contains("## Route"));
}

#[test]
fn signature_discovery_retains_gated_choices_and_the_full_resource() {
    let all = presentation_tools();
    let names = all.iter().map(String::as_str).collect::<Vec<_>>();
    for group in [
        names.as_slice(),
        &["ghGetHistoryItem", "ghSearchHistory", "ghStructure"][..],
    ] {
        let listing =
            build(presentation(), &catalog(group, json!({}), json!([]))).expect("gated listing");
        for value in listing.tools {
            let full: crate::cli::mcp_server::protocol::Tool =
                serde_json::from_value(value).expect("served tool");
            let snapshot = serde_json::to_value(&full).expect("full definition");
            let short = super::super::signatures::project(&full);
            assert_eq!(serde_json::to_value(&full).unwrap(), snapshot);
            let view = serde_json::to_value(&short).unwrap();
            assert_eq!(view["name"], snapshot["name"]);
            assert_eq!(view["annotations"], snapshot["annotations"]);
            let input = &snapshot["inputSchema"];
            let brief = &view["inputSchema"];
            let description = short.description.as_deref().unwrap();
            for (key, field) in input["properties"].as_object().unwrap() {
                if key != "queries" {
                    assert_eq!(&brief["properties"][key], field);
                }
            }
            let batch = &input["properties"]["queries"];
            assert_eq!(
                batch["maxItems"],
                brief["properties"]["queries"]["maxItems"]
            );
            let row = &batch["items"];
            for (field, schema) in row["properties"].as_object().unwrap() {
                assert!(description.contains(field), "{} {field}", full.name);
                if schema["items"]["enum"].is_array()
                    && let Some(note) = schema["description"].as_str()
                {
                    assert!(
                        description.contains(note),
                        "{} {field} lost applicability",
                        full.name
                    );
                }
            }
            if !group.contains(&"ghCloneRepo") && full.name == "ghSearchHistory" {
                assert!(!description.contains("|diff"));
            }
            if !group.contains(&"localSearch") && full.name == "ghStructure" {
                assert!(!description.contains("materialize"));
            }
        }
    }
}
