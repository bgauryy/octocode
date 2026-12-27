# Graph tool contract

The Zod contract of `graphBuild` and `graphQuery`: every description, input and
output schema, instruction route, policy, continuation and parity case of the two
tools. `@octocodeai/octocode-core` defines none of it.

| File | Owns |
|---|---|
| `graph-build.ts`, `graph-query.ts`, `fields.ts` | Descriptions and input fields |
| `rows/` | Response rows |
| `pack.ts`, `parity-cases.ts` | Policies, continuations, unlisted fields, the instruction route and the core/native parity cases |
| `outputs.ts` | Output schemas and the facts a batch states once |
| `index.ts` | Registers all of it with core |

`packages/octocode-config/src/contracts` joins it with core's tools. Core builds its
registries once, on load, so `index.ts` must load before
`@octocodeai/octocode-core/schema` or `/mcp`; import `@octocodeai/config/schema` or
`@octocodeai/config/mcp` instead of core and the order is right. Nothing here ships in
this package's `dist`: the native binary embeds the generated contract.

After a change run `yarn workspace @octocodeai/octocode-graph test:contract`, then
`node skills-dev/octocode-dev/scripts/dev.mjs contracts:regen` and rebuild the binary.
`tests/from-core.test.ts` caps the listed size of both tools: pay for new text with cuts.

Rust owns graph storage, query execution, freshness and continuation production.

## What the evidence means

`find` discovers names and paths; `candidates` pages the exact reference resolver's
matching population. An ambiguous identity request previews candidates and continues
after those already delivered, pinning the graph and scope. Follow every response
fragment and query continuation to reach the full population without repeating the
preview. Candidate enumeration does not prove semantic identity.

`witnesses` pages the source sites supporting syntax edges, preserving repeated
occurrences, decoded UTF-8 source digests, byte ranges and versioned derivations.
An unavailable exact span has both `sourceRange` and `sourceOrigin` explicitly null
for existing call and projection rows.
`unresolved` pages unlinked syntax sites with their attempted `edge` and resolution
reason. `passes` records a direct reference in an argument slot; it does not prove
invocation, recipient binding or value propagation. Its `from` is the enclosing
owner and `to` is the argument's binding candidate. These operations reuse snapshot
identity and pagination. `linkage` reports linked, eligible and
excluded syntax call sites, with a null ratio when no eligible sites exist.
`extraction` reports parsed and reused file counts.

Constructor observations remain `calls` edges. A linked construction identifies a
candidate type declaration, not a selected overload or observed execution. Unresolved
construction retains the observed type or keyword in `targetName`:
`constructor-target-unavailable`, `constructor-binding-not-assessed`, and
`unsupported-constructor-form` block name lookup and forbid candidate identities.
These sites remain queryable and counted as unresolved but are excluded from the
eligible linkage population. Recovered syntax takes precedence.

Extraction capabilities describe admitted fact families, not every grammar construct.
Unsupported Scala export forwarding reports source-positioned `unsupported-linking`
diagnostics without inventing forwarding bindings. Declaration `exported` remains a
syntax visibility hint, not proof of effective external accessibility.

Call `coverage` reports the selected source language's snapshot-recorded
`callExtraction` capability separately from its `linkage` population. Unsupported
or unassessed extraction cannot borrow another language's linkage ratio; an empty
population retains a null ratio even when extraction is supported.

Argument rows retain the full slot `sourceRange`, selected reference-name
`selectionByteRange`, normalized `targetName`, and occurrence `parseAssessment`.
Their `recipient.occurrenceId` identifies a standalone source site, independent of
named-call extraction; `recipient.sourceRange` covers the full call-like expression,
including its arguments. `argument.groupIndex` and `argument.index` are syntactic
positions, not resolved parameter positions. Main, selection and recipient ranges
pair with `sourceOrigin`, `selectionOrigin` and `recipient.sourceOrigin`; each unit
identifies its own UTF-8 representation.

Unrepresented local bindings retain paired `bindingSourceRange` and `bindingOrigin`
and block name fallback;
unassessed scope stays unresolved. Unsupported slots retain their index and range
without an invented name. Unsupported groups retain their group index and container
range without an invented slot index. Both preserve the adapter-reported `construct`.
`unresolved` accepts the shared `edges` filter to select attempted relations.
Known non-reference values create no `passes`
edge. `argumentCoverage` records independent snapshot capabilities by language and,
when available, observed site, group and slot counts. Unsupported groups have no
enumerated slots; omitted counts are unavailable. This population never changes
syntax-call-site linkage, and snapshot scan cuts still apply.

Path `interpretation` labels candidate topology with condition compatibility
unassessed and execution unobserved.

Query operation alternatives enforce required references, path destinations and
drift baselines. Impact requires at least one of `target`, `changed` or `since`;
combinations are allowed. Options ignored by an operation are rejected instead
of advertised. Shared fields use schema references to avoid repeating their
definitions.
