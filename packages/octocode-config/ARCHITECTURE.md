# Config architecture

`@octocodeai/config` owns Octocode environment and product-home policy, the configuration contract, and the generated tool contract. It is a private workspace package, never published: public packages bundle it at build time (as a `workspace:*` devDependency) and must not reimplement its rules.

## Data flow

```text
process environment + home .env + workspace .octocode/.env
                 │
                 ▼
      parse → protected-key policy → environment   (TypeScript: `.env` only)
                 │
                 └── CLI launcher / MCP server → native runtime (also reads both .octocoderc files)
```

## Declarative contract

Cross-language field policy has one source: the Zod declaration in
`scripts/config-contract/declaration/`, shaped by `scripts/config-contract/schema.ts`.
The generator validates it with that schema and emits `config-contract.json` and
`config-contract.schema.json` (`z.toJSONSchema`), field
metadata, defaults, environment policy, and user documentation. A test fails when
any generated file drifts from the declaration. Native
`build.rs` reads the emitted JSON without Node, then emits Rust structs,
defaults, environment policy, and the generic resolver metadata the runtime
resolves settings with. Generated files are never edited by hand.

```text
declaration/ (Zod schema.ts validates)
      ├── emit → config-contract.json + config-contract.schema.json
      ├── contract.generated.ts → field metadata, defaults, .env policy
      ├── documentation generation → the settings table in docs/CONFIGURATION.md
      └── config-contract.json → Rust build → OUT_DIR/config_contract.rs → native resolver
```

Hand-written source owns language mechanics only. It must not contain
per-setting paths, defaults, environment names, bounds, enum sets, or
known-key lists.

## Ownership

- `src/home.ts` owns `OCTOCODE_HOME` and the platform default.
- `src/dotenv.ts` owns `.env` parsing, precedence, propagation, protected keys, and workspace override restrictions.
- `.octocoderc` parsing and setting resolution are native (`npx @octocodeai/octocode-mcp config` shows the result).
- The root export exposes generated `CONFIG_FIELDS` and `DEFAULT_CONFIG` for configuration editors.
- Native management uses the same metadata to validate edits and redact secret values.
- The CLI transports management requests without adding a second configuration model.
- `@octocodeai/octocode-core` supplies research-tool Zod schemas, capability
  gates, descriptions and examples, including the `clasify` previews.
  [schema.ts](src/contracts/schema.ts) and [mcp.ts](src/contracts/mcp.ts)
  register the graph tools and re-export Core. The root `.` entry never imports Core.
- This package owns the generated Rust tool **types** (see below). No surface
  hand-writes a tool wire type in TypeScript or Rust; TypeScript uses core's Zod
  schemas.

## Tool types

This package is the **only** tool-contract generator. `node skills-dev/octocode-dev/scripts/dev.mjs contracts:regen`
(repo root: refresh the core copy, then `generate:tool-contract`) is the whole
change for every consumer:

`src/contracts/{schema,mcp}.ts` join core with the graph tools' contract
(`packages/octocode-graph/contract`), so "core" below means both.

```text
core Zod schemas ── buildEnforcementContractIr ──▶ contract/tool-contract.json ─┐
      ├── buildNativeParityFixtures ─────────────▶ contract/contract-fixtures.json├─ embedded by
      └── tool-contract/bundle.ts ──▶ contract/tool-types.schema.json             │  build.rs, in place
            └── tool-contract/rust.ts (typify) ▶ contract/tool_types.rs ──────────┤
                                               contract/tool_types_base.rs ───────┤
core Zod schemas ── tool-contract/presentation.ts
      └── compact-schema.ts ─────────────────────▶ contract/cli-presentation.json ┘
```

`presentation.ts` uses the published input schema from `./schema` for MCP `tools/list`.
The generator uses `@octocodeai/mcp-to-cli/presentation` for command summaries,
query field types and result fields required by at least one response form.
Native embeds these as static help alongside the examples for each tool.
At build time, `compact-schema.ts` turns its `queries.items` and local `$defs`
into text for CLI `schema`. The same renderer handles gated tools and selected
operation rows, including those exposed as MCP contract resources. The CLI
needs no server connection. `--json` keeps the original schemas and native
validates calls with `tool-contract.json`. Tests compare the listing with `./schema`
and check the fields, bounds, defaults and notes in every signature.

Native keeps no copy, pin, or regeneration script: cargo reruns `build.rs`
when `contract/` changes, and the build fails if the files disagree on the
fingerprint. The contract itself owns that fingerprint; package-version
bookkeeping is not a build input. The fingerprint excludes presentation changes.
Before platform builds, `dev build:publish` runs `check:core-contract-sync:published`.
It installs the exact core dependency from npm in a fresh directory, then runs
the generator there to compare every JSON file and both Rust headers. A local
workspace override cannot satisfy this check. Before publication, run
`yarn workspace @octocodeai/config check:core-contract-sync:packed /absolute/path/to/core.tgz`
with the candidate from `npm pack`. This separate check also verifies the
package identity and version. The normal contract check compares the Rust bodies.

**Naming is owned by core.** Each tool yields `<Tool>Query` (one row),
`<Tool>Input` (bulk envelope), and `<Tool>Output` (result envelope). A schema
core names — `.meta({ id })` or `.meta({ title })` — becomes one global type
(`ChunkType`, `MinifyMode`, `ResponseScope`, `AstRule`, …); give a vocabulary
shared across tools a title in core. Other shapes are named by position
(`LocalSearchQueryCaseMode`). In the Rust projection, repeated anonymous string
constraints share a definition named from those constraints: the same validation
compiles once instead of once per field. Named core types remain distinct, and
use-site defaults remain at their fields. Native callers infer anonymous field
types rather than depending on their generated names. Unrelated contract changes
do not rename these types. Two shapes under one core name, or a recursive schema
core left unnamed, fail generation.

**Faithful Rust shapes.** typify drops a string `const` and flattens `anyOf`,
so the bundle states both precisely: a string `const` becomes a one-value
`enum` (enforced), and `anyOf` over closed objects becomes `oneOf` (an enum).
When branches share a discriminator value, variants are named from it
(`GraphQueryImpactTarget` / `…ImpactChanged`). Maps are `BTreeMap`
(deterministic). Boolean `const`s remain a contract-validator check.

**Derives by role.** Every generated type derives `Serialize`. `Deserialize` is
derived only where something decodes: what a tool's `*Query` or `*Input`
reaches, what native source names (saved pages and plans, rows checked against
their type), and what no tool schema reaches; a type only a `*Output` reaches is
encode-only (`rust-serde.ts`). The types native names through
`octocode_contract_base::` go to `contract/tool_types_base.rs` (crate
`contract-base`, which the GitHub crate depends on), with what they reach and the
shared conversion error; `tool_types.rs` re-exports them, so each has one
definition.

Both Rust headers carry the core contract fingerprint; `tool_types.rs` also pins the bundle's SHA-256.
Development builds use `--check=fast` to compare all generated JSON and both Rust headers without running typify.
Release builds, `check:tool-contract` (`--check`), package verification and the repo gates regenerate and compare both
complete Rust bodies too: matching headers alone cannot detect a hand-edited body or generator change.
Both config and tool generation write only changed files through `scripts/generated-files.ts`,
preserving Cargo's freshness checks when their contracts are unchanged.
Regenerating needs `cargo install cargo-typify --version 0.8.0 --locked`. Where core's
output schema is open (`unknown[]` payloads), the generated type is open too:
tightening a payload shape is a core schema change, never a hand-written type.

### Changing shared fields

Define a public row once in Core. Use a stable schema id when the Rust producer
or a TypeScript consumer needs to name it. Mark identifying text with
`identity()` so later pages retain the name. Use `evidenceCollection()` for
independently pageable lists. Keep caller input, normalized input and the
serialized response distinct when testing defaults, omitted fields and null.

Run `contracts:regen` from the repository root, then build the graph package.
Its declaration generator reads the same bundle as Rust. Run the config tests
and `check:tool-contract`, then verify the native producers and local end-to-end
cases against the rebuilt binary. The end-to-end harness parses native replies
with Core's `directToolOutputSchema` before comparing normalized output.

The config test `wire-types.test.ts` compares the fresh bundle with
[`open-wire-fields.json`](tests/open-wire-fields.json). Paths start at a named
definition. An open array element, unrestricted property, or open record needs
an explicit entry. Remove entries when fields become typed. To add one, review
the producer and document why a fixed shape would lose information. A caller
can supply arbitrary JSON in classification content, instructions and criteria.
Provider extensions and detector-specific dictionaries can also be open.
An intersection may constrain a field more than one branch alone suggests.

The `sections` operation accepts the same `noul`, `choice` and `score`
questions as `evaluate`. Its text-only union excludes `box`, so the schema
inlines those three branches in the query, resource and related-call types.
Their open fields preserve the caller's nested instructions and criteria.
The [selection producer](../octocode-native/crates/tool-clasify/src/selection/judge/units.rs)
adds the target to those instructions while retaining the original values.

The two `clasify` result-row branches share the same extensible row, metadata,
diagnostics and evidence fields. Both retain provider extensions when a row
continues on another page. A split resource map may also contain a complete
resource alongside an unfinished one. Its score legend preserves the caller's
criteria, including nested JSON values. The separate schema paths for these
fields have the same meaning in both branches.

[`wire-replies.json`](tests/wire-replies.json) contains accepted and rejected
result data. The config and runtime-base tests wrap each case in the same
single-row response. Both validators must agree with the authored result and
preserve every accepted reply. These cases complement the generated input
fixtures that check admission, diagnostics and normalization.

## Invariants

- Importing the library performs no environment mutation.
- For each environment key: non-empty process value → workspace `.octocode/.env` → home `.env`. For API keys and GitHub credentials, the order is process → home `.env` → workspace `.octocode/.env` (home wins; a workspace file only fills a key the home file lacks). Classification credentials (`OCTOCODE_TYPESAFE_KEY`) are home-only: process → home `.env`.
- Workspace dotenv loads by default. Node hosts may explicitly opt out with `trusted:false`; native `trustedProject` remains separate permission for executable LSP configuration.
- Process bootstrap keys stay blocked in both files. Home-only keys are skipped in a workspace `.env`, except the narrowing values the contract allows. A present-but-blank process `OCTOCODE_TYPESAFE_KEY` stays an explicit opt-out.
- Credential source priority applies across aliases before alias priority within the same source; token discovery, refresh, and storage remain native responsibilities.
- Parsing is deterministic and does not execute shell syntax.
- Consumers receive explicit environment objects where isolation matters.
- The root entry uses Node builtins only, so public packages and standalone skills can bundle it without importing another policy owner; only `./schema` imports core. The config-contract generator's Zod declaration and the tests' Ajv are build/test-only; the root entry imports neither.

## Distribution

Consumers declare it as a devDependency so workspace build ordering and declaration generation stay deterministic, and bundle it into their output.
