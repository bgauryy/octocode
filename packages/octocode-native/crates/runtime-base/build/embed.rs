//! Tool contract embedding: fingerprint and provenance guards, per-tool byte
//! spans, and the `tool_contract.rs` include of the exact bytes read.

use super::tool_gen::{render_listing_roles, render_query_limits, render_tool_ids};
use super::{config_path, inputs, integer, invalid, string};
use serde_json::Value;
use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

/// Lines of the generated `tool_types.rs` header that hold its fingerprint.
const TOOL_TYPES_HEADER_LINES: usize = 32;

/// Self-contained FIPS 180-4 SHA-256 (lowercase hex) so build.rs verifies
/// `provenance.json`'s `contractSha256` without adding external build deps.
fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((input.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

/// Byte span of every `tools[]` element inside the embedded contract text, in
/// contract (= `ToolId::ALL`) order. The runtime parses only the tool a call
/// touches from its span instead of the whole multi-megabyte contract, the
/// dominant cost of a fresh CLI process. Every span is verified to parse back
/// to exactly its element, so a scanner mistake fails the build.
fn tool_spans(text: &str, tools: &[Value]) -> Result<Vec<(usize, usize)>, Box<dyn Error>> {
    let bytes = text.as_bytes();
    let (mut depth, mut index) = (0usize, 0usize);
    let (mut key, mut in_tools, mut start) = ("", false, 0usize);
    let mut spans = Vec::new();
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let open = index + 1;
                index = open;
                while bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                if depth == 1 {
                    key = &text[open..index];
                }
            }
            b'{' | b'[' => {
                if in_tools && depth == 2 && bytes[index] == b'{' {
                    start = index;
                }
                if depth == 1 && bytes[index] == b'[' && key == "tools" {
                    in_tools = true;
                }
                depth += 1;
            }
            b'}' | b']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid("tool contract JSON is unbalanced"))?;
                if in_tools && depth == 2 && bytes[index] == b'}' {
                    spans.push((start, index + 1));
                }
                if in_tools && depth == 1 {
                    in_tools = false;
                }
            }
            _ => {}
        }
        index += 1;
    }
    if spans.len() != tools.len() {
        return Err(invalid(format!(
            "tool contract span scan found {} tools, contract has {}",
            spans.len(),
            tools.len()
        )));
    }
    for (index, ((start, end), tool)) in spans.iter().zip(tools).enumerate() {
        if serde_json::from_str::<Value>(&text[*start..*end])? != *tool {
            return Err(invalid(format!(
                "tool contract span {index} does not parse to tools[{index}]"
            )));
        }
    }
    Ok(spans)
}

/// The CLI presentation parts every command line reads, so a CLI process
/// never parses the whole presentation (its `schema` views) to build its
/// flags: each tool's `name`, `cli` and `selection.cli` as compact JSON, and
/// each tool's `help` as `("name", "help")` Rust tuples.
fn cli_tool_help(presentation: &Value) -> Result<String, Box<dyn Error>> {
    let tools = presentation
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let mut help = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let name = string(
            tool.get("name")
                .ok_or_else(|| invalid(format!("cli presentation tools[{index}] has no name")))?,
            "cli presentation tool name",
        )?;
        if let Some(text) = tool.get("help").and_then(Value::as_str) {
            help.push(format!("({name:?}, {text:?})"));
        }
    }
    Ok(help.join(", "))
}

/// Each tool's trigger as `("name", "when")` Rust tuples: the first sentence
/// of its `<when>` text, for the list a CLI agent chooses a tool from.
fn cli_tool_triggers(presentation: &Value) -> Result<String, Box<dyn Error>> {
    let tools = presentation
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("cli presentation has no tools[]"))?;
    let mut triggers = Vec::new();
    for tool in tools {
        let (Some(name), Some(description)) = (
            tool.get("name").and_then(Value::as_str),
            tool.pointer("/mcp/description").and_then(Value::as_str),
        ) else {
            return Err(invalid(
                "cli presentation tool lacks name or mcp.description",
            ));
        };
        let when = description
            .strip_prefix("<when>")
            .and_then(|rest| rest.split("</when>").next())
            .unwrap_or(description);
        // A sentence ends at ". " before a word that starts a sentence, so an
        // abbreviation such as "e.g. a body" stays inside it.
        let sentence = when
            .match_indices(". ")
            .find(|(at, _)| !when[at + 2..].trim_start().starts_with(char::is_lowercase))
            .map_or_else(|| when.trim_end_matches('.'), |(at, _)| &when[..at]);
        triggers.push(format!("({name:?}, {sentence:?})"));
    }
    Ok(triggers.join(", "))
}

/// Embeds the tool contract that `@octocodeai/config` generates (its
/// `generate:tool-contract` script is the only generator). Native keeps no copy:
/// regenerating in config is the whole change, and cargo rebuilds from it.
/// Returns the set of wire tool names in `tool-contract.json` so config codegen
/// can cross-check `toolPresets`.
pub(super) fn embed_tool_contract() -> Result<BTreeSet<String>, Box<dyn Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let dir = fs::canonicalize(config_path(&manifest_dir, "contract"))?;
    let file = |name: &str| dir.join(name);
    for name in inputs::CONTRACT_FILES {
        println!("cargo:rerun-if-changed={}", file(name).display());
    }
    // Re-serialize compactly: the source is pretty-printed, and every artifact
    // embeds the full contract. Key order is kept (`preserve_order`), so the
    // spans below are computed on the exact bytes that are embedded.
    let raw_contract_bytes = fs::read(file("tool-contract.json"))?;
    let contract: Value = serde_json::from_slice(&raw_contract_bytes)?;
    let text = serde_json::to_string(&contract)?;
    let tools = contract
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("tool contract has no tools[]"))?;
    let spans = tool_spans(&text, tools)?;
    let mut tool_names = BTreeSet::new();
    for (index, tool) in tools.iter().enumerate() {
        let name = string(
            tool.get("name")
                .ok_or_else(|| invalid(format!("tool contract tools[{index}] has no name")))?,
            "tool contract tool name",
        )?;
        tool_names.insert(name.to_owned());
    }
    let fingerprint = string(
        contract
            .get("fingerprint")
            .ok_or_else(|| invalid("tool contract has no fingerprint"))?,
        "tool contract fingerprint",
    )?;
    // Required field; native reads nothing else from it.
    integer(
        contract
            .get("contractFormatVersion")
            .ok_or_else(|| invalid("tool contract has no contractFormatVersion"))?,
        "contractFormatVersion",
    )?;
    // All artifacts come from one generator run; a mismatch means a partial or
    // hand edit in octocode-config, so fail the build instead of shipping it.
    let provenance_text = fs::read_to_string(file("provenance.json"))?;
    let provenance: Value = serde_json::from_str(&provenance_text)?;
    if provenance
        .get("contractFingerprint")
        .and_then(Value::as_str)
        != Some(fingerprint)
    {
        return Err(invalid(
            "octocode-config contract/provenance.json does not match tool-contract.json; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    let actual_sha = sha256_hex(&raw_contract_bytes);
    if provenance.get("contractSha256").and_then(Value::as_str) != Some(actual_sha.as_str()) {
        return Err(invalid(
            "octocode-config contract/provenance.json contractSha256 does not match tool-contract.json bytes; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    // The generator writes the fingerprint in the file's header; only the
    // header is read, never the multi-megabyte type definitions.
    let fingerprint_line =
        format!("pub const TOOL_TYPES_CONTRACT_FINGERPRINT: &str = \"{fingerprint}\";");
    let header = BufReader::new(fs::File::open(file("tool_types.rs"))?)
        .lines()
        .take(TOOL_TYPES_HEADER_LINES)
        .collect::<Result<Vec<_>, _>>()?;
    if !header.contains(&fingerprint_line) {
        return Err(invalid(
            "octocode-config contract/tool_types.rs was generated from a different contract; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    let base_fingerprint_line =
        format!("// Source: @octocodeai/octocode-core Zod contract {fingerprint}.");
    let base_header = BufReader::new(fs::File::open(file("tool_types_base.rs"))?)
        .lines()
        .take(TOOL_TYPES_HEADER_LINES)
        .collect::<Result<Vec<_>, _>>()?;
    if !base_header.contains(&base_fingerprint_line) {
        return Err(invalid(
            "octocode-config contract/tool_types_base.rs was generated from a different contract; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    // CLI discovery content (`schema`, `<tool> --help`) is projected from the
    // same core contract; a different fingerprint means a partial regeneration.
    let presentation_text = fs::read_to_string(file("cli-presentation.json"))?;
    let presentation: Value = serde_json::from_str(&presentation_text)?;
    if presentation.get("fingerprint").and_then(Value::as_str) != Some(fingerprint) {
        return Err(invalid(
            "octocode-config contract/cli-presentation.json does not match tool-contract.json; run `yarn workspace @octocodeai/config generate:tool-contract`",
        ));
    }
    let cli_help = cli_tool_help(&presentation)?;
    let cli_triggers = cli_tool_triggers(&presentation)?;
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out_dir.join("tool_ids.rs"), render_tool_ids(&contract)?)?;
    fs::write(
        out_dir.join("query_limits.rs"),
        render_query_limits(&contract)?,
    )?;
    fs::write(
        out_dir.join("listing_roles.rs"),
        render_listing_roles(&contract)?,
    )?;
    // Embed the exact bytes read above: spans and fingerprint come from this
    // read, so a regeneration racing the build cannot pair them with newer
    // text that `include_str!` of the source file would pick up.
    fs::write(out_dir.join("tool-contract.json"), &text)?;
    fs::write(out_dir.join("provenance.json"), &provenance_text)?;
    fs::write(out_dir.join("cli-presentation.json"), &presentation_text)?;
    fs::copy(
        file("contract-fixtures.json"),
        out_dir.join("contract-fixtures.json"),
    )?;
    let include = |name: &str| {
        format!(
            "include_str!({:?})",
            out_dir.join(name).display().to_string()
        )
    };
    let output = format!(
        "// @generated by crates/runtime-base/build.rs from packages/octocode-config/contract/.\n\
         pub const CONTRACT_JSON: &str = {};\n\
         /// Byte span of each `tools[]` element in `CONTRACT_JSON`, in `ToolId::ALL` order.\n\
         pub const CONTRACT_TOOL_SPANS: [(usize, usize); {}] = [{}];\n\
         /// CLI discovery content projected from the same contract by octocode-config.\n\
         pub const CLI_PRESENTATION_JSON: &str = {};\n\
         /// Each presentation tool's `<tool> --help` section, by name.\n\
         pub const CLI_TOOL_HELP: &[(&str, &str)] = &[{}];\n\
         /// When to use each presentation tool, by name.\n\
         pub const CLI_TOOL_TRIGGERS: &[(&str, &str)] = &[{cli_triggers}];\n\
         // Read only by tests: contract-ownership and fixture-replay checks\n\
         // (the fixtures also by the tests of the crates above, `test-support`).\n\
         #[cfg(test)]\n\
         pub const CONTRACT_FINGERPRINT: &str = {fingerprint:?};\n\
         #[cfg(any(test, feature = \"test-support\"))]\n\
         pub const CONTRACT_FIXTURES_JSON: &str = {};\n\
         #[cfg(test)]\n\
         pub const CONTRACT_PROVENANCE_JSON: &str = {};\n",
        include("tool-contract.json"),
        spans.len(),
        spans
            .iter()
            .map(|(start, end)| format!("({start}, {end})"))
            .collect::<Vec<_>>()
            .join(", "),
        include("cli-presentation.json"),
        cli_help,
        include("contract-fixtures.json"),
        include("provenance.json"),
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("tool_contract.rs"),
        output,
    )?;
    Ok(tool_names)
}
