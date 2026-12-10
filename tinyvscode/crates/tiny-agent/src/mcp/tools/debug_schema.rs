//! The bounded set of workspace debugger operations, shared with Tiny Agent.
use serde_json::{Value, json};
pub(super) fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["action"],"properties":{
        "action":{"type":"string","enum":["status","output","stack","scopes","start","breakpoints","frame","variables","continue","next","stepIn","stepOut","stop"]},
        "offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":200},
        "sessionId":{"type":"integer","minimum":0},"generation":{"type":"integer","minimum":0},
        "adapter":{"type":"string","minLength":1,"description":"javascript (bundled; needs Node), codelldb or package:NAME (explicitly installed), executable command, or tcp://IP:port"},"arguments":{"type":"object","additionalProperties":true},
        "attach":{"type":"boolean"},"path":{"type":"string","minLength":1},
        "lines":{"type":"array","items":{"type":"integer","minimum":1,"maximum":u32::MAX}},
        "frameId":{"type":"integer"},"reference":{"type":"integer","minimum":1}
    }})
}
