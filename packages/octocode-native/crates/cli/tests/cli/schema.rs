use super::*;

/// The stored compact signature of each query row `name` may serve:
/// its whole row, or one without an operation whose tool is unlisted.
fn served_signatures(name: &str) -> Vec<&'static str> {
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let tool = presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["name"] == name)
        .expect("presented");
    let lean = &tool["lean"];
    std::iter::once(&lean["query"])
        .chain(
            lean["gated"]
                .as_object()
                .into_iter()
                .flat_map(|gated| gated.values()),
        )
        .filter_map(|row| row["signature"].as_str())
        .collect()
}

/// Every listed tool's fields: its signature in the full text catalog and in
/// `schema <tool>`; the same row as JSON Schema with `--json`.
#[test]
fn schema_catalog_lists_enabled_tools_with_discoverable_fields() {
    let workspace = Workspace::new();
    let schema = |args: &[&str]| {
        let output = workspace
            .cli()
            .env("OCTOCODE_STORAGE_MODE", "persistent")
            .args(args)
            .output()
            .expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        stdout(&output).to_owned()
    };
    let catalog: serde_json::Value =
        serde_json::from_str(&schema(&["schema", "--view", "full", "--json"])).expect("JSON");
    let full = schema(&["schema", "--view", "full"]);
    assert!(
        serde_json::from_str::<serde_json::Value>(&full).is_err(),
        "{full}"
    );
    let tools = catalog["tools"].as_array().expect("tools");
    assert_eq!(catalog["toolCount"], tools.len());
    for tool in tools {
        assert!(tool.get("fields").is_none(), "{tool}");
        let name = tool["name"].as_str().expect("name");
        let shown = schema(&["schema", name]);
        let signature = served_signatures(name)
            .into_iter()
            .find(|signature| shown.trim_end().ends_with(signature))
            .unwrap_or_else(|| panic!("{name}: {shown}"));
        assert!(full.contains(signature), "{name}");
        assert!(!shown.contains("Not enabled here"), "{name}: {shown}");
        let value: serde_json::Value =
            serde_json::from_str(&schema(&["schema", name, "--json"])).expect("JSON");
        assert_eq!(value["availability"]["enabled"], true, "{value}");
        assert!(value["querySchema"].is_object(), "{value}");
    }
}

/// The catalog, its instructions and the read tools' fields follow the key:
/// the same gate MCP serves.
#[test]
fn schema_lists_clasify_only_with_a_key() {
    let workspace = Workspace::new();
    let run = |key: Option<&str>, args: &[&str]| {
        let mut command = workspace.cli();
        command.env("OCTOCODE_STORAGE_MODE", "persistent");
        if let Some(key) = key {
            command.env("OCTOCODE_TYPESAFE_KEY", key);
        }
        let output = command.args(args).arg("--json").output().expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stdout(&output));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("JSON")
    };
    let text = |key: Option<&str>| {
        let mut command = workspace.cli();
        command.env("OCTOCODE_STORAGE_MODE", "persistent");
        if let Some(key) = key {
            command.env("OCTOCODE_TYPESAFE_KEY", key);
        }
        let output = command.arg("schema").output().expect("schema");
        assert!(output.status.success(), "{}", stderr(&output));
        stdout(&output).to_owned()
    };
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let scout = presentation["instructions"]["blocks"]
        .as_array()
        .expect("blocks")
        .iter()
        .find(|block| block["tool"] == "clasify")
        .and_then(|block| block["text"].as_str())
        .expect("clasify block");
    let contract_tools = octocode_runtime_base::id::ToolId::ALL
        .into_iter()
        .filter(|id| !matches!(id.as_str(), "graphBuild" | "graphQuery"))
        .count();
    for (key, listed) in [
        (None, false),
        (Some("  "), false),
        (Some("fixture-key"), true),
    ] {
        let compact = run(key, &["schema"]);
        let full = run(key, &["schema", "--view", "full"]);
        assert_eq!(text(key).contains("\nclasify ("), listed, "{key:?}");
        for catalog in [&compact, &full] {
            let tools = catalog["tools"].as_array().expect("tools");
            let names: Vec<_> = tools
                .iter()
                .filter_map(|tool| tool["name"].as_str())
                .collect();
            assert_eq!(names.contains(&"clasify"), listed, "{key:?}: {names:?}");
            assert_eq!(catalog["toolCount"], tools.len(), "{key:?}");
            // MCP exposure settings do not remove CLI commands.
            assert_eq!(
                tools.len(),
                contract_tools - usize::from(!listed),
                "{key:?}: {names:?}"
            );
        }
        let text = full["instructions"].as_str().expect("instructions");
        assert_eq!(text.contains(scout), listed, "{key:?}");
        assert_eq!(text.contains("clasify"), listed, "{key:?}: {text}");
        // No search or read takes an inline filter, with a key or without.
        let local = run(key, &["schema", "localSearch"]);
        assert!(
            local["querySchema"]["properties"]
                .get("classification")
                .is_none(),
            "{key:?}"
        );
    }
}

#[test]
fn schema_routing_uses_mcp_permissions_and_stable_order() {
    let workspace = Workspace::new();
    let run = |names: &str, json: bool| {
        let mut cli = workspace.cli();
        cli.env("TOOLS_TO_RUN", names)
            .args(["schema", "--view", "routing"]);
        if json {
            cli.arg("--json");
        }
        let output = cli.output().expect("routing");
        assert!(output.status.success(), "{}", stderr(&output));
        stdout(&output).trim().to_owned()
    };
    let hint = run("ghGetHistoryItem,ghStructure", false);
    let json: serde_json::Value =
        serde_json::from_str(&run("ghStructure,ghGetHistoryItem", true)).expect("JSON");
    assert_eq!(json["routing"], hint);
    assert!(hint.starts_with("With deferred Octocode tools"), "{hint}");
    assert!(
        hint.ends_with("ghStructure for paths, refs and local inspection of selected files at a tag or SHA (materialize if offered), ghGetHistoryItem for history details."),
        "{hint}"
    );
    assert!(!hint.contains("ghSearchCode") && !hint.contains("localFetch"));
}

/// The guide the CLI catalog points to, whole, as the skill's own part files.
#[test]
fn schema_flow_prints_the_tool_flow_guide() {
    let workspace = Workspace::new();
    let flow = workspace
        .cli()
        .args(["schema", "--view", "flow"])
        .output()
        .expect("flow");
    assert!(flow.status.success(), "{}", stderr(&flow));
    assert_eq!(stdout(&flow), support::tool_flow_guide());
    let machine = workspace
        .cli()
        .args(["schema", "--view", "flow", "--json"])
        .output()
        .expect("flow JSON");
    assert!(machine.status.success(), "{}", stderr(&machine));
    let guide: serde_json::Value = serde_json::from_slice(&machine.stdout).expect("flow JSON");
    assert_eq!(guide["flow"], stdout(&flow));
    for args in [
        vec!["schema", "--view", "full"],
        vec!["schema", "--view", "full", "--json"],
    ] {
        let output = workspace.cli().args(&args).output().expect("catalog");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        assert!(!stdout(&output).contains("octocode://"), "{args:?}");
    }
    let bad = workspace
        .cli()
        .args(["schema", "localSearch", "--view", "flow"])
        .output()
        .expect("tool flow");
    assert_eq!(exit_code(&bad), Some(2), "{}", stdout(&bad));
}

#[test]
fn schema_views_and_help_examples_are_usable_without_node() {
    let workspace = Workspace::new();
    workspace.write("src/example.ts", "export function registerHandler() {}\n");
    let shown = |args: &[&str]| {
        let output = workspace.cli().args(args).output().expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        stdout(&output).to_owned()
    };
    let query = |args: &[&str]| {
        serde_json::from_str::<serde_json::Value>(&shown(&[args, &["--json"]].concat()))
            .expect("JSON")
    };
    assert_eq!(
        query(&["schema", "localSearch"]),
        query(&["schema", "localSearch", "--view", "query"])
    );
    assert_eq!(
        shown(&["schema", "localSearch"]),
        shown(&["schema", "localSearch", "--view", "query"])
    );
    let local = shown(&["schema", "localSearch"]);
    let original = query(&["schema", "localSearch"]);
    let description = original["description"].as_str().expect("description");
    let (when, _) = description
        .strip_prefix("<when>")
        .unwrap()
        .split_once("</when>")
        .unwrap();
    assert!(local.contains(when) && !local.contains("<when>") && !local.contains("</when>"));
    let variants = query(&["schema", "structureSearch", "--view", "variants"]);
    assert!(
        variants["variants"]
            .as_array()
            .is_some_and(|items| items.len() > 1)
    );
    let selected = query(&["schema", "structureSearch", "--select", "operation=symbols"]);
    assert!(
        selected["querySchema"]["properties"]["symbolFilter"].is_object(),
        "{selected}"
    );
    // A named tool's view stays readable: it says what would enable it.
    let off = shown(&["schema", "clasify"]);
    assert!(
        off.contains("Not enabled here: set OCTOCODE_TYPESAFE_KEY"),
        "{off}"
    );
    let clasify = query(&["schema", "clasify"]);
    assert_eq!(clasify["availability"]["enabled"], false, "{clasify}");
    assert_eq!(
        clasify["availability"]["envVar"], "OCTOCODE_TYPESAFE_KEY",
        "{clasify}"
    );
    for args in [
        vec!["schema", "unknownTool"],
        vec!["schema", "localSearch", "--view", "bad"],
        vec!["schema", "structureSearch", "--select", "operation=unknown"],
    ] {
        let output = workspace
            .cli()
            .args(&args)
            .output()
            .expect("invalid discovery");
        assert_eq!(exit_code(&output), Some(2), "{args:?}");
    }
    let help = workspace
        .cli()
        .args(["localSearch", "--help"])
        .output()
        .expect("help");
    assert!(help.status.success());
    let example = stdout(&help)
        .split("\n  octocode-mcp localSearch '")
        .nth(1)
        .and_then(|example| example.split_once('\''))
        .map(|(input, _)| input)
        .expect("JSON example");
    let input: serde_json::Value = serde_json::from_str(example).expect("example JSON");
    assert!(input["queries"].is_array());
    // The example searches the repository it is read in: give it the Go
    // package it names, so its hit is the fixture's.
    workspace.write("pkg/registry.go", "func NewRegistry() {}\n");
    let output = workspace
        .cli()
        .args(["localSearch", example, "--json"])
        .output()
        .expect("example execution");
    assert!(output.status.success(), "{}", stdout(&output));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).expect("result");
    assert!(
        result["results"][0]["data"]["matchCount"]
            .as_u64()
            .is_some_and(|count| count > 0),
        "{result}"
    );
}

/// `flow` and `routing` are catalog views: a tool asked for one is a usage
/// error naming the catalog call that reads it. `full` with a tool prints the
/// tool's three views.
#[test]
fn a_catalog_view_asked_of_a_tool_is_refused_with_the_catalog_call() {
    let workspace = Workspace::new();
    for view in ["flow", "routing"] {
        let output = workspace
            .cli()
            .args(["schema", "ghSearchCode", "--view", view])
            .output()
            .expect("schema");
        assert_eq!(exit_code(&output), Some(2), "{view}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            text.contains(&format!("octocode-mcp schema --view {view}"))
                && text.contains("without a tool name"),
            "{view}: {text}"
        );
    }
    let output = workspace
        .cli()
        .args(["schema", "ghSearchCode", "--view", "full", "--json"])
        .output()
        .expect("schema");
    assert!(output.status.success(), "{}", stdout(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(value["tool"], "ghSearchCode");
    for view in ["query", "variants", "output"] {
        assert!(value["views"][view].is_object(), "{view}: {value}");
    }
}

/// Memory storage refuses clone and materialize: the CLI says what to set and
/// leaves materialize out of the `ghStructure` view.
#[test]
fn memory_storage_hides_clone_and_materialize_from_the_schema() {
    let workspace = Workspace::new();
    let run = |storage: &str, args: &[&str]| {
        let output = workspace
            .cli()
            .env("OCTOCODE_STORAGE_MODE", storage)
            .args(args)
            .arg("--json")
            .output()
            .expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stdout(&output));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("JSON")
    };
    let shown = |storage: &str, args: &[&str]| {
        let output = workspace
            .cli()
            .env("OCTOCODE_STORAGE_MODE", storage)
            .args(args)
            .output()
            .expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        stdout(&output).to_owned()
    };
    // The view, and in the full catalog the signatures after the instructions.
    let fields = |text: String| match text.split_once("\nLegend: ") {
        Some((_, signatures)) => signatures.to_owned(),
        None => text,
    };
    for args in [
        vec!["schema", "ghStructure"],
        vec!["schema", "ghStructure", "--view", "variants"],
        vec!["schema", "--view", "full"],
    ] {
        assert!(
            !fields(shown("memory", &args)).contains("materialize"),
            "{args:?}"
        );
        assert!(
            fields(shown("persistent", &args)).contains("materialize"),
            "{args:?}"
        );
    }
    let clone = run("memory", &["schema", "ghCloneRepo"]);
    assert_eq!(clone["availability"]["enabled"], false, "{clone}");
    assert_eq!(
        clone["availability"]["envVar"], "OCTOCODE_STORAGE_MODE",
        "{clone}"
    );
    let memory = run("memory", &["schema", "ghStructure"]);
    assert!(!memory.to_string().contains("materialize"), "{memory}");
    let persistent = run("persistent", &["schema", "ghStructure"]);
    assert!(
        persistent.to_string().contains("materialize"),
        "{persistent}"
    );
    assert_eq!(
        run("persistent", &["schema", "ghCloneRepo"])["availability"]["enabled"],
        true
    );
}

#[test]
fn graph_run_matches_separate_schema_views() {
    let workspace = Workspace::new();
    let schema = |args: &[&str]| {
        let output = workspace
            .cli()
            .args(args)
            .arg("--json")
            .output()
            .expect("schema");
        assert!(output.status.success(), "{args:?}: {}", stdout(&output));
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("JSON")
    };
    let bundle = schema(&["__graph", "schema", "__graphRun"]);
    let mut legacy = vec![
        schema(&["schema", "--view", "full"]),
        schema(&["__graph", "schema", "--view", "full"]),
    ];
    for op in ["unresolved", "witnesses", "symbols"] {
        legacy.push(schema(&[
            "__graph",
            "schema",
            "graphQuery",
            "--select",
            &format!("operation={op}"),
        ]));
    }
    assert_eq!(bundle, serde_json::Value::Array(legacy));
}
