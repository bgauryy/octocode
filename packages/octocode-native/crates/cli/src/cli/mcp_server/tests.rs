use super::{McpLine, read_mcp_line_bounded};
use tokio::io::BufReader;

#[test]
fn tool_reply_moves_text_through_the_rpc_envelope() {
    use octocode_native::runtime::error::McpResult;
    use serde_json::{Value, json};

    for is_error in [false, true] {
        let text = "payload 🎶\t\n\"".repeat(1024);
        let id = json!("request");
        let expected = json!({
            "jsonrpc": "2.0", "id": id,
            "result": {
                "content": [{"type": "text", "text": text}],
                "isError": is_error,
            }
        });
        let allocation = text.as_ptr();
        let result = super::handler::tool_result(McpResult { text, is_error });
        assert_eq!(
            result["content"][0]["text"].as_str().unwrap().as_ptr(),
            allocation
        );
        let reply = super::result_envelope(id, result);
        let payload = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(payload.as_ptr(), allocation);
        assert_eq!(
            serde_json::from_str::<Value>(&reply.to_string()).unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn read_mcp_line_bounded_drains_oversized_line_and_reads_next_message() {
    let payload = b"0123456789ABCDEF\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n";
    let mut reader = BufReader::with_capacity(4, &payload[..]);

    let first = read_mcp_line_bounded(&mut reader, 8).await.unwrap();
    assert_eq!(first, McpLine::TooLong);

    let second = read_mcp_line_bounded(&mut reader, 128).await.unwrap();
    assert_eq!(
        second,
        McpLine::Line("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n".to_owned())
    );

    let third = read_mcp_line_bounded(&mut reader, 128).await.unwrap();
    assert_eq!(third, McpLine::Eof);
}

#[tokio::test]
async fn read_mcp_line_bounded_handles_exact_limit_and_multibyte_utf8_boundaries() {
    // 1. Exact `len == limit` (8 bytes including `\n`) -> `McpLine::Line`
    // 2. `len == limit + 1` where byte `limit + 1` is `\n` (9 bytes) -> `McpLine::TooLong`, no double-drain
    // 3. Multi-byte UTF-8 (`\xC3\xA9`, `\xF0\x9F\x92\xA9`) straddling byte `limit + 1` -> `McpLine::TooLong`
    // 4. Invalid UTF-8 within `<= limit` -> `McpLine::InvalidUtf8`
    // 5. Subsequent valid JSON-RPC frame -> `McpLine::Line`
    let mut payload = Vec::new();
    payload.extend_from_slice(b"1234567\n");
    payload.extend_from_slice(b"12345678\n");
    payload.extend_from_slice(b"01234567\xC3\xA9\xF0\x9F\x92\xA9tail\n");
    payload.extend_from_slice(b"bad\xFF\n");
    payload.extend_from_slice(b"{\"a\":1}\n");

    let mut reader = BufReader::with_capacity(5, &payload[..]);

    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::Line("1234567\n".to_owned())
    );
    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::TooLong
    );
    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::TooLong
    );
    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::InvalidUtf8
    );
    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::Line("{\"a\":1}\n".to_owned())
    );
    assert_eq!(
        read_mcp_line_bounded(&mut reader, 8).await.unwrap(),
        McpLine::Eof
    );
}
