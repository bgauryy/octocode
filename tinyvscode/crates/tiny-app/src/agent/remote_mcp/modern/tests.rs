use super::*;
use crate::agent::remote_mcp::{Process, Session};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

#[test]
fn real_http_posts_mirror_modern_headers_and_filter_invalid_schema() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        for method in ["tools/list", "tools/call"] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            let length: usize = headers
                .to_lowercase()
                .lines()
                .find_map(|l| {
                    l.strip_prefix("content-length: ")
                        .and_then(|v| v.parse().ok())
                })
                .unwrap();
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["method"], method);
            assert!(headers.contains("MCP-Protocol-Version: 2026-07-28\r\n"));
            assert!(headers.contains(&format!("Mcp-Method: {method}\r\n")));
            assert!(headers.contains("Authorization: Bearer local-fixture\r\n"));
            let result = if method == "tools/list" {
                let schema = json!({"type":"object","properties":{"outer":{"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"}}}}});
                json!({"resultType":"complete","tools":[{"name":"écho","inputSchema":schema},{"name":"invalid","inputSchema":{"type":"object","items":{"x-mcp-header":"illegal"}}}]})
            } else {
                assert!(headers.contains("Mcp-Name: =?base64?w6ljaG8=?=\r\n"));
                assert!(headers.contains("Mcp-Param-Region: =?base64?IHBhZGRlZCA=?=\r\n"));
                json!({"resultType":"complete","content":[{"type":"text","text":"wire OK"}]})
            };
            let response = json!({"jsonrpc":"2.0","id":1,"result":result}).to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).unwrap();
        }
    });
    let mut session = Session::default();
    for (method, mut params) in [
        ("tools/list", json!({})),
        (
            "tools/call",
            json!({"name":"écho","arguments":{"outer":{"region":" padded "}}}),
        ),
    ] {
        params["_meta"] = json!({(tiny_agent::mcp::version::VERSION):tiny_agent::mcp::MODERN_VERSION,(tiny_agent::mcp::version::CAPS):{}});
        let frame = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        let got = session
            .post(&url, Some("local-fixture"), &frame, &Process::default())
            .unwrap();
        if method == "tools/list" {
            assert_eq!(got[0]["result"]["tools"].as_array().unwrap().len(), 1);
        } else {
            assert_eq!(got[0]["result"]["content"][0]["text"], "wire OK");
        }
    }
    fixture.join().unwrap();
}

#[test]
fn authentication_is_terminal_and_modern_errors_do_not_become_legacy() {
    let probe = json!({"method":"server/discover","id":4});
    for status in [401, 403, 429, 500, 404] {
        let reply = http_failure(status, "not JSON", &probe).unwrap();
        assert_eq!(reply[0]["error"]["data"]["httpStatus"], status);
    }
    let modern_error =
        r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32020,"message":"Header mismatch"}}"#;
    assert_eq!(
        http_failure(400, modern_error, &probe).unwrap()[0]["error"]["code"],
        -32020
    );
    assert_eq!(
        http_failure(400, "initialize first", &probe).unwrap()[0]["error"]["code"],
        -32601
    );
    assert_eq!(
        encode("=?base64?literal?="),
        "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="
    );
}
