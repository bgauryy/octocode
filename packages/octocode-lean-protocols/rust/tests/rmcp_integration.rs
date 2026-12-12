#![cfg(feature = "rmcp")]

use octocode_lean_protocols::{
    LeanRmcpOptions, LeanSchemaOptions, LeanServer, SIGNATURE_LEGEND, SimplifyMode,
    SimplifyOptions, render_signature, simplify_json_schema, to_lean_schema,
};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Role {
    Admin,
    Member,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct InviteUser {
    /// Invitee email address
    email: String,
    /// Target workspace UUID
    workspace_id: String,
    /// Role assigned to the invitee
    role: Option<Role>,
    /// Invite expiry in days
    expires_in_days: Option<u32>,
}

struct DemoServer;

impl DemoServer {
    fn invite_tool() -> Tool {
        let schema = schemars::schema_for!(InviteUser);
        let schema_val = serde_json::to_value(schema).unwrap_or_default();
        let schema_obj = schema_val.as_object().cloned().unwrap_or_default();
        Tool::new(
            "invite_user",
            "Invite a user to a workspace",
            Arc::new(schema_obj),
        )
    }
}

impl ServerHandler for DemoServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("demo-server", "0.1.0"))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(vec![Self::invite_tool()]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if request.name != "invite_user" {
            return Err(ErrorData::invalid_params("unknown tool", None));
        }
        let args_val = Value::Object(request.arguments.unwrap_or_default());
        let parsed: InviteUser = serde_json::from_value(args_val)
            .map_err(|e| ErrorData::invalid_params(format!("validation failed: {e}"), None))?;
        let role = match parsed.role.unwrap_or(Role::Member) {
            Role::Admin => "admin",
            Role::Member => "member",
        };
        let reply = format!(
            "invited {} ({}) as {role} for {}d",
            parsed.email,
            parsed.workspace_id,
            parsed.expires_in_days.unwrap_or(7)
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(reply)]).into())
    }
}

#[test]
fn simplifies_schemars_and_zod_style_schemas() {
    let raw = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "InviteUser",
        "type": "object",
        "properties": {
            "email": {
                "type": "string",
                "format": "email",
                "pattern": "^(?:[A-Za-z0-9_'+\\-]+\\.)*[A-Za-z0-9_'+\\-]*[A-Za-z0-9_+-]@(?:[A-Za-z0-9][A-Za-z0-9\\-]*\\.)+[A-Za-z]{2,}$",
                "description": "Invitee address"
            },
            "teamId": {
                "type": "string",
                "format": "uuid",
                "pattern": "^([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[1-8][0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12})$"
            },
            "expiresInDays": {
                "type": "integer",
                "format": "uint32",
                "minimum": 0,
                "maximum": 30
            },
            "payload": {
                "type": "object",
                "propertyNames": { "type": "string" }
            }
        },
        "required": ["email", "teamId"]
    });

    let res = to_lean_schema(&raw, &LeanSchemaOptions::default());
    assert!(res.stats.json_bytes < res.stats.raw_bytes);
    assert!(res.stats.signature_bytes < res.stats.raw_bytes);
    assert!(res.json.get("$schema").is_none());
    assert!(res.json.get("title").is_none());
    assert!(res.json["properties"]["email"].get("pattern").is_none());
    assert_eq!(
        res.json["properties"]["email"]["description"],
        "Invitee address (fmt:email)"
    );
    assert!(
        res.json["properties"]["payload"]
            .get("propertyNames")
            .is_none()
    );

    // Strict mode widens optional fields to nullable and marks all keys required
    let strict = simplify_json_schema(
        &raw,
        &SimplifyOptions {
            mode: SimplifyMode::Strict,
            ..Default::default()
        },
    );
    assert_eq!(strict["additionalProperties"], false);
    assert_eq!(strict["required"].as_array().map(Vec::len), Some(4));

    // `signature` in `to_lean_schema` is rendered from raw schema, never corrupted by `Strict` mode
    let strict_res = to_lean_schema(
        &raw,
        &LeanSchemaOptions {
            json: SimplifyOptions {
                mode: SimplifyMode::Strict,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    assert_eq!(strict_res.signature, res.signature);
    assert!(strict_res.signature.contains("str<email>"));
    assert!(SIGNATURE_LEGEND.contains("@rule"));
}

#[test]
fn preserves_draft7_definitions_and_shortens_shared_defs() {
    let raw = json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "type": "object",
        "properties": {
            "start": { "$ref": "#/definitions/Point" },
            "end": { "$ref": "#/definitions/Point" }
        },
        "definitions": {
            "Point": {
                "type": "object",
                "properties": { "x": { "type": "number" }, "y": { "type": "number" } },
                "required": ["x", "y"]
            }
        }
    });

    let lean = simplify_json_schema(
        &raw,
        &SimplifyOptions {
            shorten_def_names: true,
            ..Default::default()
        },
    );
    assert!(lean.get("definitions").is_some());
    assert!(lean["definitions"].get("d0").is_some());
    assert_eq!(lean["properties"]["start"]["$ref"], "#/definitions/d0");
}

#[tokio::test]
async fn live_rmcp_client_server_roundtrip_serves_lean_tools_and_validates_calls() {
    // 1. Raw rmcp server
    let (raw_client_io, raw_server_io) = tokio::io::duplex(16 * 1024);
    let raw_server = tokio::spawn(async move {
        let svc = DemoServer.serve(raw_server_io).await.expect("raw serve");
        let _ = svc.waiting().await;
    });
    let raw_client = ().serve(raw_client_io).await.expect("raw client");
    let raw_tools = raw_client.list_all_tools().await.expect("raw list_tools");
    let raw_bytes = serde_json::to_string(&raw_tools).expect("json").len();
    drop(raw_client);
    raw_server.abort();

    // 2. LeanServer::new(DemoServer)
    let (lean_client_io, lean_server_io) = tokio::io::duplex(16 * 1024);
    let lean_server = tokio::spawn(async move {
        let svc = LeanServer::new(DemoServer)
            .serve(lean_server_io)
            .await
            .expect("lean serve");
        let _ = svc.waiting().await;
    });
    let lean_client = ().serve(lean_client_io).await.expect("lean client");
    let lean_tools = lean_client.list_all_tools().await.expect("lean list_tools");
    let lean_bytes = serde_json::to_string(&lean_tools).expect("json").len();
    eprintln!(
        "Live rmcp schemars InviteUser: raw={raw_bytes} B -> lean={lean_bytes} B (-{:.1}%)",
        ((raw_bytes as f64 - lean_bytes as f64) / raw_bytes as f64) * 100.0
    );

    assert!(
        lean_bytes < raw_bytes,
        "expected lean tools ({lean_bytes} B) < raw tools ({raw_bytes} B)"
    );
    assert!(lean_tools[0].input_schema.get("$schema").is_none());
    assert!(lean_tools[0].input_schema.get("title").is_none());

    // Valid call passes through to DemoServer's real Rust serde deserializer
    let mut valid_args = serde_json::Map::new();
    valid_args.insert("email".into(), json!("guy@octocode.ai"));
    valid_args.insert(
        "workspace_id".into(),
        json!("550e8400-e29b-41d4-a716-446655440000"),
    );
    let ok = lean_client
        .call_tool(CallToolRequestParams::new("invite_user").with_arguments(valid_args))
        .await
        .expect("valid call_tool");
    assert_ne!(ok.is_error, Some(true));

    // Invalid call (wrong type for expires_in_days) is rejected by original Rust serde validation
    let mut bad_args = serde_json::Map::new();
    bad_args.insert("email".into(), json!("guy@octocode.ai"));
    bad_args.insert("workspace_id".into(), json!("ws-1"));
    bad_args.insert("expires_in_days".into(), json!("not-a-number"));
    let err = lean_client
        .call_tool(CallToolRequestParams::new("invite_user").with_arguments(bad_args))
        .await;
    assert!(err.is_err(), "expected invalid payload to be rejected");

    drop(lean_client);
    lean_server.abort();
}

#[test]
fn benchmark_octocode_native_cli_presentation_with_and_without_lean() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../octocode-config/contract/cli-presentation.json");
    if !path.exists() {
        return;
    }
    let text = std::fs::read_to_string(&path).expect("read cli-presentation.json");
    let pres: Value = serde_json::from_str(&text).expect("parse cli-presentation.json");
    let tools = pres["tools"].as_array().expect("tools array");

    let opts = SimplifyOptions {
        shorten_def_names: true,
        ..Default::default()
    };

    let mut total_raw = 0usize;
    let mut total_lean = 0usize;
    let mut total_sig = 0usize;

    for tool in tools {
        let name = tool["name"].as_str().unwrap_or("?");
        let Some(input_schema) = tool.get("mcp").and_then(|m| m.get("inputSchema")) else {
            continue;
        };
        let res = to_lean_schema(
            input_schema,
            &LeanSchemaOptions {
                json: opts.clone(),
                ..Default::default()
            },
        );
        total_raw += res.stats.raw_bytes;
        total_lean += res.stats.json_bytes;
        total_sig += res.stats.signature_bytes;
        eprintln!(
            "  {name:<20} raw={:>5} B -> lean={:>5} B ({:>+5.1}%) | sig={:>5} B ({:>+5.1}%)",
            res.stats.raw_bytes,
            res.stats.json_bytes,
            -res.stats.json_reduction_pct,
            res.stats.signature_bytes,
            -res.stats.signature_reduction_pct,
        );
    }

    let lean_pct = ((total_raw as f64 - total_lean as f64) / total_raw as f64) * 100.0;
    let sig_pct = ((total_raw as f64 - total_sig as f64) / total_raw as f64) * 100.0;
    eprintln!(
        "TOTAL ({} tools): raw={total_raw} B -> lean={total_lean} B (-{lean_pct:.1}%) | sig={total_sig} B (-{sig_pct:.1}%)",
        tools.len()
    );
    assert!(total_lean < total_raw, "lean must shrink cli-presentation");
}

#[test]
fn inlines_single_use_intersection_without_a_dangling_name() {
    // Only hoisted shapes may appear by name. A single-use shape contributes its fields.
    let raw = json!({
        "type": "object",
        "properties": {
            "rule": {
                "allOf": [
                    { "$ref": "#/$defs/Rule" },
                    { "type": "object", "properties": { "field": { "type": "string" } } }
                ]
            }
        },
        "required": ["rule"],
        "$defs": { "Rule": { "type": "object", "properties": { "kind": { "type": "string" } } } }
    });
    let signature = render_signature(&raw, &Default::default());
    assert_eq!(signature, "{ rule: { kind?: str, field?: str } }");
    assert!(SIGNATURE_LEGEND.contains("A & B: meets both"));
}

#[test]
fn wraps_a_union_that_a_list_holds() {
    // Unwrapped, `"a" | "b"[]` reads as `"a"` or a list of `"b"`.
    let of = |items: serde_json::Value| {
        render_signature(
            &json!({ "type": "array", "items": items }),
            &Default::default(),
        )
    };
    assert_eq!(of(json!({ "enum": ["a", "b"] })), r#"("a" | "b")[]"#);
    assert_eq!(of(json!({ "type": ["string", "null"] })), "(str | null)[]");
    assert_eq!(of(json!({ "type": "string" })), "str[]");
}

#[test]
fn keeps_every_field_and_grouping_of_a_composed_schema() {
    let of = |schema: serde_json::Value| render_signature(&schema, &Default::default());
    let a =
        json!({ "type": "object", "properties": { "a": { "type": "string" } }, "required": ["a"] });
    let b = json!({ "type": "object", "properties": { "b": { "type": "integer" } }, "required": ["b"] });
    // The forms the TypeScript renderer writes (tests/signature.test.ts).
    let cases = [
        (
            json!({ "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"], "anyOf": [a, b] }),
            "{ id: str } & ({ a: str } | { b: int })",
        ),
        (
            json!({ "type": "object", "properties": { "path": { "type": "string" }, "content": { "type": "string" } },
                "oneOf": [{ "required": ["path"] }, { "required": ["content"] }] }),
            "{ path?: str, content?: str, /* @rule: needs exactly one of: path | content */ }",
        ),
        (
            json!({ "type": "array", "items": { "anyOf": [a, b] } }),
            "({ a: str } | { b: int })[]",
        ),
        (
            json!({ "type": "array", "items": { "enum": ["a | b"] } }),
            r#""a | b"[]"#,
        ),
        (
            json!({ "type": "array", "items": [{ "type": "string" }, { "type": "integer" }] }),
            "[str, int]",
        ),
        (
            json!({ "type": "array", "items": [{ "type": "string" }], "additionalItems": { "enum": ["x", "y"] } }),
            r#"[str, ...("x" | "y")[]]"#,
        ),
        (
            json!({ "type": "array", "prefixItems": [{ "type": "string" }], "items": { "type": "integer" } }),
            "[str, ...int[]]",
        ),
        (json!({ "type": "array", "items": false }), "[]"),
        (
            json!({ "type": "array", "items": { "anyOf": [{ "enum": ["/* > "] }, { "type": "null" }] } }),
            r#"("/* > " | null)[]"#,
        ),
        (
            json!({ "type": "object", "properties": { "x": false, "y": { "not": {} }, "z": true } }),
            "{ x?: never, y?: never, z?: any }",
        ),
        (
            json!({ "type": "object", "properties": { "b": { "type": "integer" } }, "required": ["b"], "allOf": [a] }),
            "{ a: str, b: int }",
        ),
        (
            json!({ "type": "object", "additionalProperties": false }),
            "{}",
        ),
    ];
    for (schema, expected) in cases {
        assert_eq!(of(schema), expected);
    }
}

#[test]
fn states_the_stricter_of_an_inclusive_and_an_exclusive_bound() {
    let described = |schema: serde_json::Value| {
        let schema = json!({ "type": "object", "properties": { "n": schema } });
        simplify_json_schema(&schema, &Default::default())["properties"]["n"]["description"].clone()
    };
    for (schema, expected) in [
        (
            json!({ "type": "number", "minimum": 0, "exclusiveMinimum": 10, "maximum": 20 }),
            "(10..20]",
        ),
        (
            json!({ "type": "number", "minimum": 10, "exclusiveMinimum": 0, "maximum": 20 }),
            "[10..20]",
        ),
        (
            json!({ "type": "number", "minimum": 1, "maximum": 20, "exclusiveMaximum": 20 }),
            "[1..20)",
        ),
        (
            json!({ "type": "number", "minimum": 1, "maximum": 20 }),
            "[1..20]",
        ),
    ] {
        assert_eq!(described(schema), expected);
    }
}

#[tokio::test]
async fn strict_list_only_server_normalizes_before_serde() {
    struct Strict;
    impl ServerHandler for Strict {
        fn get_info(&self) -> ServerConfig {
            DemoServer.get_info()
        }
        async fn list_tools(
            &self,
            _: Option<PaginatedRequestParams>,
            _: RequestContext<RoleServer>,
        ) -> Result<ListToolsResult, ErrorData> {
            let mut schema = serde_json::Map::new();
            schema.insert("type".into(), json!("object"));
            schema.insert(
                "properties".into(),
                json!({"count":{"type":"integer","default":0},"note":{"type":["null","string"]}}),
            );
            Ok(ListToolsResult::with_all_items(vec![Tool::new(
                "check",
                "test",
                Arc::new(schema),
            )]))
        }
        async fn call_tool(
            &self,
            request: CallToolRequestParams,
            _: RequestContext<RoleServer>,
        ) -> Result<CallToolResponse, ErrorData> {
            #[derive(Deserialize)]
            struct Input {
                #[serde(default)]
                count: u32,
            }
            let value = Value::Object(request.arguments.unwrap_or_default());
            let input: Input = serde_json::from_value(value.clone())
                .map_err(|e| ErrorData::invalid_params(e.to_string(), None))?;
            if input.count != 0 || value != json!({"note":null}) {
                return Err(ErrorData::invalid_params("unexpected arguments", None));
            }
            Ok(CallToolResult::success(vec![]).into())
        }
    }
    let (client, server) = tokio::io::duplex(16 * 1024);
    let task = tokio::spawn(async move {
        let options = LeanRmcpOptions {
            simplify: SimplifyOptions {
                mode: SimplifyMode::Strict,
                ..Default::default()
            },
            ..Default::default()
        };
        let svc = LeanServer::with_options(Strict, options)
            .serve(server)
            .await
            .expect("serve");
        let _ = svc.waiting().await;
    });
    let client = ().serve(client).await.expect("client");
    let tools = client.list_all_tools().await.expect("list");
    assert_eq!(tools[0].input_schema["required"], json!(["count", "note"]));
    let args = serde_json::from_value(json!({"count":null,"note":null})).expect("args");
    let response = client
        .call_tool(CallToolRequestParams::new("check").with_arguments(args))
        .await
        .expect("call");
    assert_ne!(response.is_error, Some(true));
    drop(client);
    task.abort();
}
