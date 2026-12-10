# octocode-security

Secret detection and content redaction. It holds the known secret formats (cloud and AI provider keys,
tokens, private keys, connection strings, labelled values), a literal prescan built from them, the
detector, and byte-exact redaction edits. Octocode redacts every tool output with it.

The crate depends on no other Octocode crate, so any Rust project can use it. Its only dependencies are
`regex`, `regex-automata`, `regex-syntax`, `aho-corasick`, `memchr`, `serde`, `sha2` and `hex`.

## Use it from another project

The crate is not on crates.io (`publish = false`, like every crate in this workspace). Add it as a git
dependency and pin a revision:

```toml
[dependencies]
octocode-security = { git = "https://github.com/bgauryy/octocode.git", rev = "<commit>" }
```

It needs Rust 1.99 or later and edition 2024, matching `packages/octocode-native/rust-toolchain.toml`.

```rust
use octocode_security::{sanitizer, secret_spans, SANITIZER_FAILURE_PLACEHOLDER};

let text = "token = \"ghp_0123456789abcdefghijklmnopqrstuvwxyzAB\"";

// Redact: borrowed unchanged when nothing matches, `[REDACTED-<NAME>]` per secret otherwise.
let clean = match sanitizer::sanitize_content(text) {
    Ok(result) => result.content.into_owned(),
    // A scan fails only when the detector panics on pathological input: fail closed.
    Err(_) => SANITIZER_FAILURE_PLACEHOLDER.to_owned(),
};

// Locate without rewriting: byte ranges and the placeholder each one gets.
for span in secret_spans(text) {
    println!("{:?} -> {}", span.range, span.placeholder());
}
```

## API

| Item | What it does |
|---|---|
| `sanitizer::sanitize_content(text)` / `sanitize_content_in(text, ValueForm)` | Redacted text with the names of the formats found, a warning, and the `Edits` it made |
| `sanitizer::sanitize_leaf(text)` | Redacted text, or `None` when nothing matched, so clean text is not copied |
| `sanitizer::sanitize_leaf_edits(text)` | `sanitize_leaf` plus the `Edits` |
| `sanitizer::request_holds_credential(text)` | Whether a request string holds a credential, written out or spelled as a regex |
| `secret_spans(text)` / `secret_spans_in(text, ValueForm)` | The byte range of every secret and its pattern |
| `ValueForm::{Code, Config}` | How the source writes values after a label. In `Config` (`.env`, YAML, TOML, `.ini`) a bare value after a label counts as a value. In `Code` only a quoted one does |
| `Edits` | What a redaction replaced, by input byte position. Lets you check whether a cut of the input overlaps a secret (`overlaps`) and compose passes (`then`) |
| `LongLine` | A window around a hit on a line longer than `LONG_LINE_BYTES` |
| `redaction_placeholder(name)`, `placeholder_regex()`, `pattern_placeholders()` | The placeholders, and a regex that matches them |
| `patterns_identity()` | A digest of the pattern list. Two builds with the same digest redact the same spans, so you can use it as a cache key for results derived from redacted text |
| `MAX_CONTENT_SIZE`, `LONGEST_BOUNDED_MATCH` | The largest input a scan reads, and the length of the longest match any bounded pattern can make |
| `on_kept_caches(KeptBytes)` | Count the search caches kept between scans against your memory budget. A pattern keeps at most one cache per core; a cache the budget refuses is dropped |

Each `sanitize_*` function returns `octocode_security::Result`, whose error type is `octocode_security::Error`.

## Layout

| Path | Contents |
|---|---|
| `src/patterns.rs`, `src/patterns/` | The list of known formats, the only place a format is defined |
| `build.rs` | Turns each pattern into prescan literals and writes `OUT_DIR/secret_gates.rs`, so no process parses the patterns at startup |
| `src/detector.rs`, `src/detector/` | The prescan, regex matching (`regex_forms.rs`: each pattern's compiled forms and the search caches kept between scans), labelled values and long-line handling |
| `src/sanitizer.rs`, `src/types.rs`, `src/edits.rs` | The redaction entry points and their result types |

Octocode's file-aware policy sits in `octocode-runtime-base` (`src/security/`), not here: configuration value syntax,
private-key blocks split across a read window, and JSON output walks.

Only registered patterns and explicit private-key armor trigger secret redaction. Ordinary base64,
public certificates and generic `token` or pagination labels do not. Credential paths are denied before
reading; the content scanner does not blanket-mask a file based on its name.

## Change it

Add a format in `src/patterns/<group>.rs`. The build script regenerates the prescan gate. Then run the crate's
tests from the repository root:

```bash
node skills-dev/octocode-dev/scripts/dev.mjs test:dev --crate security
```

The tests check every pattern against generated samples, the prescan gate, and a corpus of the workspace's
own sources.
