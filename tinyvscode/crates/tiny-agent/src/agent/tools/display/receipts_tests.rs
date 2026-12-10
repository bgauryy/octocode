use super::super::{ToolCall, finished, tool};
use serde_json::json;

#[test]
fn public_receipts_exclude_private_arguments_and_skill_bytes() {
    for (name, args) in [
        ("write", json!({"path":"a.rs","content":"secret"})),
        (
            "edit",
            json!({"path":"b.rs","oldText":"secret","newText":"new secret"}),
        ),
        ("bash", json!({"command":"export TOKEN=secret"})),
        ("codemod", json!({"runtime":"python","source":"secret"})),
        ("mcp__some_tool", json!({"apiKey":"secret"})),
    ] {
        let call = ToolCall {
            id: "c",
            name,
            args,
        };
        let receipt = tool(&call, "pending");
        assert!(receipt["_meta"][crate::acp::PUBLIC_TOOL_REQUEST].is_string());
        assert!(receipt["rawInput"].is_object());
        assert!(!receipt.to_string().contains("secret"), "{receipt}");
        let denied = finished(
            &call,
            &Err(anyhow::anyhow!("The user denied this tool call")),
            true,
            None,
        );
        assert_eq!(denied["status"], "failed");
        assert_eq!(
            denied["content"][0]["content"]["text"],
            "The user denied this tool call"
        );
        assert!(!denied.to_string().contains("secret"));
    }
    let digest = "a".repeat(64);
    let call = ToolCall {
        id: "c",
        name: "activate_skill",
        args: json!({"id":"workspace/qa"}),
    };
    let result = Ok(
        json!({"content":[{"type":"text","text":json!({"id":"workspace/qa","path":"skills/qa/SKILL.md","sha256":digest,"instructions":"secret body"}).to_string()}]}),
    );
    let got = finished(&call, &result, false, None).to_string();
    assert!(got.contains(&digest) && got.contains("skills/qa/SKILL.md"));
    assert!(!got.contains("secret"));
    let remote = ToolCall {
        id: "c",
        name: "skl__sample",
        args: json!({"uri":"https://user:pass@example.test/skills/a/SKILL.md?token=secret#private"}),
    };
    let public=finished(&remote,&Ok(json!({"uri":remote.args["uri"],"untrustedContent":"private body","revision":format!("sha256:{digest}")})),false,None).to_string();
    assert!(public.contains("example.test/skills/a/SKILL.md") && public.contains(&digest));
    for private in ["secret", "user:pass", "private"] {
        assert!(!public.contains(private));
    }
}

#[test]
fn failed_terminal_retains_display_output_and_exit_status() {
    let call = ToolCall {
        id: "c",
        name: "bash",
        args: json!({"command":"false"}),
    };
    let event = finished(
        &call,
        &Ok(
            json!({"isError":true,"exitStatus":{"exitCode":3},"output":"fixture error","truncated":true}),
        ),
        true,
        None,
    );
    assert_eq!(event["status"], "failed");
    let public = event["content"][0]["content"]["text"].as_str().unwrap();
    assert!(
        public.contains("Exit code 3")
            && public.contains("truncated")
            && public.contains("fixture error")
    );
}

#[test]
fn async_bash_receipts_report_running_and_stopped_without_unavailable_status() {
    let poll_call = ToolCall {
        id: "p1",
        name: "bash",
        args: json!({"action":"poll","terminalId":"term-7","waitMs":2500}),
    };
    let pending = tool(&poll_call, "pending");
    let req_text = pending["_meta"][crate::acp::PUBLIC_TOOL_REQUEST]
        .as_str()
        .unwrap();
    assert!(req_text.contains("action  poll"));
    assert!(req_text.contains("terminalId  term-7"));
    assert!(req_text.contains("waitMs  2500"));

    let running_ev = finished(
        &poll_call,
        &Ok(json!({"terminalId":"term-7","status":"running","output":"building..."})),
        true,
        None,
    );
    let running_txt = running_ev["content"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(running_txt.contains("Running (term-7)"));
    assert!(running_txt.contains("building..."));
    assert!(!running_txt.contains("unavailable"));

    let kill_call = ToolCall {
        id: "k1",
        name: "bash",
        args: json!({"action":"kill","terminalId":"term-7"}),
    };
    let killed_ev = finished(
        &kill_call,
        &Ok(json!({"terminalId":"term-7","status":"killed","output":""})),
        true,
        None,
    );
    let killed_txt = killed_ev["content"][0]["content"]["text"].as_str().unwrap();
    assert_eq!(killed_txt, "Stopped (term-7)");
}
#[test]
fn commands_are_shown_with_credentials_masked_and_file_contents_stay_sizes() {
    // Commands are shown (credentials masked, bounded); file contents stay byte counts.
    for (command, shown) in [
        ("cargo test -p tiny-agent", "cargo test -p tiny-agent"),
        (
            "GITHUB_TOKEN=ghp_abcdefghijkl git push",
            "GITHUB_TOKEN=[redacted] git push",
        ),
        (
            "curl -H \"Authorization: Bearer abc.def\" https://x",
            "curl -H \"Authorization: Bearer [redacted]\" https://x",
        ),
        (
            "tool --password hunter2 --verbose",
            "tool --password [redacted] --verbose",
        ),
        ("echo sk-ant-api03-abcdefgh", "echo [redacted]"),
    ] {
        let call = ToolCall {
            id: "c",
            name: "bash",
            args: json!({"command": command}),
        };
        let receipt = tool(&call, "pending");
        assert_eq!(receipt["rawInput"]["command"], shown, "{command}");
        assert!(
            receipt["_meta"][crate::acp::PUBLIC_TOOL_REQUEST]
                .as_str()
                .unwrap()
                .contains(shown)
        );
    }
    let long = tool(
        &ToolCall {
            id: "c",
            name: "bash",
            args: json!({"command": "x".repeat(5_000)}),
        },
        "pending",
    );
    assert!(
        long["rawInput"]["command"]
            .as_str()
            .unwrap()
            .ends_with("(5000 bytes)")
    );
    let mcp = tool(
        &ToolCall {
            id: "c",
            name: "mcp",
            args: json!({"type":"call","server":"gh","tool":"issue","arguments":{"title":"Fix","token":"t0p","nested":{"apiKey":"k"}}}),
        },
        "pending",
    );
    assert_eq!(mcp["rawInput"]["arguments"]["title"], "Fix");
    assert_eq!(mcp["rawInput"]["arguments"]["token"], "[redacted]");
    assert_eq!(
        mcp["rawInput"]["arguments"]["nested"]["apiKey"],
        "[redacted]"
    );
    let write = tool(
        &ToolCall {
            id: "c",
            name: "write",
            args: json!({"path":"a.rs","content":"body text"}),
        },
        "pending",
    );
    assert_eq!(write["rawInput"]["content"], "9 bytes");
}
