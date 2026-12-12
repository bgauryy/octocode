Load before stating a claim from a graph row: what a witness, a `via` value, zero rows or an incomplete probe proves.

# Interpreting graph evidence

A native witness gives the source of a relationship. For example, an import at a particular line establishes a dependency. Use a call site and an LSP definition or caller when a claim depends on a specific overload, implementation or receiver.

An exact overload ID does not imply exact overload resolution. Syntax linkage can connect one call site to every same-name overload of the selected type at medium confidence, including overloads with incompatible argument counts. Treat those rows as method-family candidates; do not count them as confirmed bindings or distinct executed calls. Confirm the target at the call site with `lspSearch` before making an overload-specific claim.

In a saved graph, `via: graph` identifies static linkage, `via: lsp` a call the language server found, and `via: both` agreement. A cross-chunk name match can be ambiguous. The exporter matches an LSP target to its declaration by file, member name and declaration line. When two declarations share all three, the probe records the ambiguous location and call sites. For `locationsWithheld`, a returned definition can confirm its own edge by file, name and declaration line while the overall probe stays incomplete. The final `callStats.unanswered` records each incomplete probe and its reasons.

When a query returns zero rows, check the snapshot scope, freshness, confidence filter and unresolved sites before concluding a symbol has no consumers. Dynamic dispatch, configuration and registration can need a source read or runtime check. For a count, the response and row continuations identify the remaining evidence. [Native results](build-and-read.md) · [Saved-graph coverage lines](../output.md#saved-result)

Bulk exports save the raw cursor replies. The viewer streams each completed graph slice, joining all parts of a split edge first. A cursor failure, conflicting snapshot, or inconsistent exact total invalidates the walk.

For a method with several owners, use native `graphQuery find` with `Owner.method` or `Owner::method`. If the call site is known, `lspSearch definition` with `view:"files"` returns its target path and line. To identify every declaration with the same name in that file, use `structureSearch symbols` with an exact symbol filter. A single `localFetch` batch can then read the call site and the chosen declaration.

For an unresolved member call (`member-unknown-receiver-in-repo`: a matching name exists in the repository), locate the call with `structureSearch match`, then ask `lspSearch` for the definition at the method name and line; keep the reason beside the open call site.
