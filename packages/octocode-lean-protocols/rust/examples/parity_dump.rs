use octocode_lean_protocols::{SimplifyMode, SimplifyOptions, simplify_json_schema};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::env;
use std::fs;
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
}

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: parity_dump <fixtures.json>");
        process::exit(2);
    };
    let raw = match fs::read_to_string(&path) {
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
        let simplified = simplify_json_schema(&case.input, &opts);
        out.insert(case.name, simplified);
    }

    match serde_json::to_string(&Value::Object(out)) {
        Ok(json) => println!("{json}"),
        Err(err) => {
            eprintln!("failed to serialize output: {err}");
            process::exit(1);
        }
    }
}
