//! The bounded set of workspace debugger operations, shared with Tiny Agent.
use serde_json::{Value, json};
pub(super) fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["action"],"properties":{
        "action":{"description":"Controls enqueue work. Poll status until the relevant pending command clears; inspect resulting state before using fresh sessionId/generation. Output rows include stdout, stderr, console and telemetry categories.","type":"string","enum":["status","output","stack","scopes","start","breakpoints","frame","variables","continue","next","stepIn","stepOut","stop"]},
        "offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":200},
        "sessionId":{"type":"integer","minimum":0,"description":"Required except for status/start. Copy sessionId from current status; JS child targets have their own IDs."},"generation":{"type":"integer","minimum":0,"description":"Required except for status/start. Copy current status generation; refresh after pause, step or frame changes."},
        "adapter":{"type":"string","minLength":1,"description":"javascript (bundled; needs Node), codelldb or package:NAME (explicitly installed), executable command, or tcp://IP:port"},"arguments":{"type":"object","additionalProperties":true,"description":"Launch/attach settings. javascript defaults to the workspace cwd, pwa-node, internalConsole and sourceMaps. Set program; stopOnEntry pauses before execution."},
        "attach":{"type":"boolean"},"path":{"type":"string","minLength":1},
        "lines":{"type":"array","items":{"type":"integer","minimum":1,"maximum":u32::MAX}},
        "frameId":{"type":"integer"},"reference":{"type":"integer","minimum":1}
    }})
}
