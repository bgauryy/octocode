/// Query arguments for the read-only `wasm_eval` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmEvalQuery {
    pub plugin_id: Option<String>,
    pub wasm_base64: Option<String>,
    pub wasm_path: Option<String>,
    pub input_json: String,
}
