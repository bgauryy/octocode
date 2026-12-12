use octocode_lean_protocols::{
    LeanSchemaOptions, SignatureOptions, SimplifyMode, SimplifyOptions, to_lean_schema,
};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::env;
use std::fs;
use std::io::{self, Read};
use std::process;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParityOptions {
    mode: Option<SimplifyMode>,
    preserve_strict: Option<bool>,
    flatten_discriminated_unions: Option<bool>,
    fold_bounds_into_description: Option<bool>,
    shorten_def_names: Option<bool>,
}

#[derive(Deserialize)]
struct ParityCase {
    name: String,
    options: ParityOptions,
    input: Value,
    #[serde(default)]
    signature: SignatureOptions,
    #[serde(default)]
    payloads: Vec<Value>,
}

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: parity_dump <fixtures.json>");
        process::exit(2);
    };
    let source = if path == "-" {
        let mut s = String::new();
        io::stdin().read_to_string(&mut s).map(|_| s)
    } else {
        fs::read_to_string(&path)
    };
    let raw = match source {
        Ok(text) => text,
        Err(err) => {
            eprintln!("failed to read {path}: {err}");
            process::exit(1);
        }
    };
    let cases: Vec<ParityCase> = match serde_json::from_str(&raw) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("failed to parse fixtures: {err}");
            process::exit(1);
        }
    };

    let mut out = Map::new();
    for case in cases {
        let opts = SimplifyOptions {
            mode: case.options.mode.unwrap_or(SimplifyMode::Lean),
            preserve_strict: case.options.preserve_strict.unwrap_or(false),
            flatten_discriminated_unions: case
                .options
                .flatten_discriminated_unions
                .unwrap_or(false),
            fold_bounds_into_description: case.options.fold_bounds_into_description.unwrap_or(true),
            shorten_def_names: case.options.shorten_def_names.unwrap_or(false),
        };
        let result = to_lean_schema(
            &case.input,
            &LeanSchemaOptions {
                json: opts,
                signature: case.signature,
            },
        );
        let normalized: Vec<_> = case
            .payloads
            .into_iter()
            .map(|v| octocode_lean_protocols::strip_strict_nulls(&case.input, v))
            .collect();
        out.insert(case.name, serde_json::json!({
            "normalized":normalized,
            "json":octocode_lean_protocols::stringify_schema(&result.json),
            "signature":result.signature,
            "bytes":[result.stats.raw_bytes,result.stats.json_bytes,result.stats.signature_bytes],
            "reductions":[result.stats.json_reduction_pct,result.stats.signature_reduction_pct]
        }));
    }

    match serde_json::to_string(&Value::Object(out)) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("failed to serialize output: {err}");
            process::exit(1);
        }
    }
}
