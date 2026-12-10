use super::{Args, Result, WasmEvalQuery, Window, bail, checked_opt_path};

pub(super) fn parse(window: &mut impl Window, args: &Args) -> Result<WasmEvalQuery> {
    let wasm_base64 = args.opt_string("wasmBase64");
    let plugin_id = args.opt_string("pluginId");
    let wasm_path = if plugin_id.is_some() {
        let path = args
            .opt_string("wasmPath")
            .ok_or_else(|| anyhow::anyhow!("pluginId requires wasmPath"))?;
        let hook = tiny_config::WasmHook {
            event: tiny_config::HookEvent::BeforeTool,
            plugin: plugin_id.clone(),
            wasm_path: path.clone(),
            tools: vec![],
        };
        hook.validate()?;
        Some(path)
    } else {
        checked_opt_path(window, args, "wasmPath")?
    };
    match (&wasm_base64, &wasm_path) {
        (Some(_), Some(_)) => {
            bail!("`wasm_eval` accepts either `wasmBase64` or `wasmPath`, not both")
        }
        (None, None) => bail!("`wasm_eval` requires either `wasmBase64` or `wasmPath`"),
        _ => {}
    }
    let input_json = args
        .opt_string("inputJson")
        .unwrap_or_else(|| "{}".to_owned());
    Ok(WasmEvalQuery {
        plugin_id,
        wasm_base64,
        wasm_path,
        input_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_hook_source_is_confined_and_requires_a_path() {
        let mut window = crate::tests::FakeWindow::with_files(&[]);
        let args = |value: serde_json::Value| Args(value.as_object().unwrap().clone());
        let query = parse(
            &mut window,
            &args(serde_json::json!({"pluginId":"policy", "wasmPath":"hooks/check.wasm"})),
        )
        .unwrap();
        assert_eq!(query.plugin_id.as_deref(), Some("policy"));
        for value in [
            serde_json::json!({"pluginId":"../escape", "wasmPath":"check.wasm"}),
            serde_json::json!({"pluginId":"policy", "wasmPath":"../check.wasm"}),
            serde_json::json!({"pluginId":"policy", "wasmBase64":"AGFzbQEAAAA="}),
        ] {
            assert!(parse(&mut window, &args(value)).is_err());
        }
    }
}
