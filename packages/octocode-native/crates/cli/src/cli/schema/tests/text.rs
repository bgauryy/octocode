//! What an agent reads: every schema as the compact signature the
//! presentation stores, after the legend of its notation; never the JSON.
use super::*;
use crate::cli::schema::text;

/// The stored lean form of `tool`'s row `key` (`query`, a gate or a selection).
fn lean(tool: &str, group: &str, key: Option<&str>) -> (&'static str, &'static str) {
    let entry = &presented(tool)["lean"][group];
    let entry = key.map_or(entry, |key| &entry[key]);
    (
        entry["signature"].as_str().expect("signature"),
        entry["legend"].as_str().expect("legend"),
    )
}

/// `text` is a view, not JSON: its schema is `signature`, right after the
/// one legend line of its notation (none when it uses no notation).
fn states(text: &str, signature: &str, legend: &str, place: &str) {
    assert!(serde_json::from_str::<Value>(text).is_err(), "{place}");
    let legends: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("Legend: "))
        .collect();
    if legend.is_empty() {
        assert!(legends.is_empty(), "{place}: {legends:?}");
        assert!(text.ends_with(&format!("\n{signature}")), "{place}");
    } else {
        assert_eq!(legends, [format!("Legend: {legend}")], "{place}");
        assert!(
            text.ends_with(&format!("\nLegend: {legend}\n{signature}")),
            "{place}: {text}"
        );
    }
}

#[test]
fn every_query_row_prints_its_stored_signature_after_its_legend() {
    let m = machine(&[]);
    for tool in super::super::tools(
        octocode_runtime_base::contracts::cli_presentation().expect("presentation"),
    ) {
        let name = tool["name"].as_str().expect("name");
        let view = tool_view(&m, name, None, None).expect("JSON view");
        let shown = text::tool(&m, name, None, None).expect("text view");
        let (signature, legend) = lean(name, "query", None);
        states(&shown, signature, legend, name);
        // JSON keeps the routing markup. Terminal help prints the same
        // lead and the entire remaining description as plain text.
        let (lead, rest) = view["description"]
            .as_str()
            .and_then(|description| description.strip_prefix("<when>"))
            .and_then(|description| description.split_once("</when>"))
            .unwrap_or_else(|| panic!("{name} has no routing lead"));
        assert!(
            shown.starts_with(&format!("{name}: {lead}{rest}")),
            "{name}"
        );
        assert!(
            shown.contains(&format!("\nRun: {}", view["run"].as_str().expect("run"))),
            "{name}"
        );
        assert_eq!(
            text::tool(&m, name, Some("query"), None).expect("query view"),
            shown
        );
        for key in tool["selections"].as_object().expect("selections").keys() {
            let place = format!("{name} {key}");
            let selected = text::tool(&m, name, None, Some(key)).expect(&place);
            let (signature, legend) = lean(name, "selections", Some(key));
            states(&selected, signature, legend, &place);
        }
    }
}

/// An operation whose tool the runtime leaves out leaves the row: the gated
/// signature is served, in the tool's view and in the full catalog.
#[test]
fn a_row_without_an_unlisted_tool_serves_its_gated_signature() {
    let mut gates = 0;
    for tool in super::super::tools(
        octocode_runtime_base::contracts::cli_presentation().expect("presentation"),
    ) {
        let name = tool["name"].as_str().expect("name");
        for key in tool["lean"]["gated"]
            .as_object()
            .into_iter()
            .flat_map(serde_json::Map::keys)
        {
            gates += 1;
            let off: Vec<&str> = key.split(',').collect();
            let m = machine(&off);
            let (signature, legend) = lean(name, "gated", Some(key));
            let place = format!("{name} without {key}");
            states(
                &text::tool(&m, name, None, None).expect(&place),
                signature,
                legend,
                &place,
            );
            let full = text::catalog(&m, Some("full"), ToolPackage::Research).expect("catalog");
            assert!(full.contains(signature), "{place}");
            assert_ne!(signature, lean(name, "query", None).0, "{place}");
        }
    }
    assert!(gates > 0, "the presentation gates no row");
}

/// The text catalog lists what the JSON catalog lists; the full view adds
/// the instructions, then one legend for every enabled tool's signature.
#[test]
fn the_text_catalog_states_the_json_catalog_and_one_legend() {
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let m = machine(&["clasify"]);
    for view in [None, Some("full")] {
        let value = catalog(&m, view).expect("catalog");
        let shown = text::catalog(&m, view, ToolPackage::Research).expect("text catalog");
        let place = format!("{view:?}");
        assert!(serde_json::from_str::<Value>(&shown).is_err(), "{place}");
        for command in crate::cli::test_support::strings_of(&value["commands"]).lines() {
            assert!(shown.contains(command), "{place}: {command}");
        }
        let legends = shown
            .lines()
            .filter(|line| line.starts_with("Legend: "))
            .count();
        assert_eq!(legends, usize::from(view.is_some()), "{place}");
        for row in super::super::tools(&value) {
            let name = row["name"].as_str().expect("name");
            assert!(
                shown.contains(&format!(
                    "{name} ({})",
                    row["title"].as_str().expect("title")
                )),
                "{place}: {name}"
            );
            if let Some(when) = row["when"].as_str() {
                assert!(shown.contains(when), "{place}: {name}");
            }
            let (signature, _) = lean(name, "query", None);
            assert_eq!(shown.contains(signature), view.is_some(), "{place}: {name}");
        }
        assert!(
            !shown.contains("clasify ("),
            "{place}: a disabled tool is listed"
        );
        if view.is_some() {
            assert!(
                shown.starts_with(value["instructions"].as_str().expect("instructions")),
                "{place}"
            );
            assert!(
                shown.contains(&format!(
                    "\nLegend: {}\n",
                    presentation["signatureLegend"].as_str().expect("legend")
                )),
                "{place}"
            );
        }
    }
}

/// Each form of the variants view: its name, operations, required and other
/// fields, and its example row as JSON to send.
#[test]
fn the_variants_text_states_every_form() {
    let m = machine(&[]);
    for tool in super::super::tools(
        octocode_runtime_base::contracts::cli_presentation().expect("presentation"),
    ) {
        let name = tool["name"].as_str().expect("name");
        let value = tool_view(&m, name, Some("variants"), None).expect("variants");
        let shown = text::tool(&m, name, Some("variants"), None).expect("variants text");
        // One `- name …` line per form, in the view's order (forms may share a name).
        let (_, listed) = shown.split_once("\nForms (").expect("the forms");
        let form_lines: Vec<&str> = listed
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect();
        let forms = value["variants"].as_array().expect("forms");
        assert_eq!(form_lines.len(), forms.len(), "{name}: {shown}");
        for (form, line) in forms.iter().zip(form_lines) {
            let rest = line
                .strip_prefix("- ")
                .and_then(|rest| rest.strip_prefix(form["name"].as_str().expect("name")))
                .unwrap_or_else(|| panic!("{name}: {form} at {line}"));
            assert!(
                rest.starts_with(" (operation ") || rest.starts_with(": requires "),
                "{name}: {line}"
            );
            for field in form["fields"].as_array().expect("fields") {
                assert!(
                    line.contains(field.as_str().expect("field")),
                    "{name}: {line}"
                );
            }
            for operation in form["operations"].as_array().expect("operations") {
                assert!(
                    line.contains(operation.as_str().expect("operation")),
                    "{name}"
                );
            }
            let requires = form["requires"].as_array().expect("requires");
            let stated = line
                .split_once(": requires ")
                .map(|(_, rest)| rest.split("; also ").next().unwrap_or_default())
                .expect("requires");
            if requires.is_empty() {
                assert_eq!(stated, "nothing", "{name}: {line}");
            } else {
                let listed: Vec<&str> = stated.split(", ").collect();
                let expected: Vec<&str> = requires.iter().filter_map(Value::as_str).collect();
                assert_eq!(listed, expected, "{name}: {line}");
            }
            if !form["example"].is_null() {
                assert!(
                    shown.contains(&format!("  e.g. {}", form["example"])),
                    "{name}: {form}"
                );
            }
        }
    }
}

/// The MCP resource of one operation: that selection's signature after its
/// legend, never the JSON row.
#[test]
fn an_operation_resource_is_its_selection_signature() {
    let mut served = 0;
    for tool in super::super::tools(
        octocode_runtime_base::contracts::cli_presentation().expect("presentation"),
    ) {
        let name = tool["name"].as_str().expect("name");
        for key in tool["selections"].as_object().expect("selections").keys() {
            let Some(operation) = key
                .strip_prefix("operation=")
                .filter(|op| !op.contains(','))
            else {
                continue;
            };
            served += 1;
            let shown = text::operation(name, operation).expect("operation text");
            let (signature, legend) = lean(name, "selections", Some(key));
            states(&shown, signature, legend, key);
        }
    }
    assert!(served > 0);
    assert_eq!(text::operation("structureSearch", "nope"), None);
}
