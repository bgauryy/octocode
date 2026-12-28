# Caller disagreements and parser selection

The [site ledger](disagreements.csv) preserves repeated line numbers, receiver names, saved unresolved reasons and final page counts. The [pinned inputs](../rfc/language-battery.csv) identify each commit and scope. The baseline native SHA-256 was `59457c54af74e1e431cf320c52a7cd3d6ef90e838f3453161232abc2b2a079f5`. All four probes completed definition and caller pagination at low confidence. Each score counts files once across matching declarations.

| Probe | Baseline files | Source and binding decision |
|---|---:|---|
| Mixed C and assembly, `jpeg_std_error` | 8 of 8 plus 1 | The C-only oracle missed a real C++ caller. In libjpeg-turbo, `fuzz/decompress_libjpeg.cc:50–51` includes `src/jpeglib.h` inside `extern "C"`. Line 154 calls the function declared at header line 959 and defined at `src/jerror.c:228`. Keep the ninth caller. |
| Go, `FromStrings` | 81 of 83 | Prometheus has three build variants in `model/labels`. The `dedupelabels`, `slicelabels` and default implementations declare the function at lines 471, 287 and 321 of their respective files. Same-package bare calls have no import qualifier. Without a build-tag choice all 117 sites in `labels_test.go` and both in `sharding_test.go` remain ambiguous. Choosing one variant arbitrarily would create false destinations. |
| JavaScript, `isObject` | 4 of 6 | Lodash's `lib/common/minify.js:3,26` loads the installed package. No package self-reference through exports exists. The lexical hit is external. In `test/test.js:334–346`, six calls use a global or installed stable copy and 23 use a global or runtime-computed path. The latter remains unresolved. None uniquely identifies the local file or either distribution copy. |
| Scala, `tailRecM` | 29 of 31 | In Cats, `core/src/main/scala/cats/data/AbstractNonEmptyInstances.scala:35,66` explicitly casts the receiver to `Monad[NonEmptyF]`. `Monad.scala:33` inherits `FlatMap.tailRecM` at `FlatMap.scala:155`. Extraction lost the cast. In contrast, `AndThen.scala:275,287` uses an inferred factory result. Resolving it requires tracing `instances.all` through inherited members and the return type of `instances/function.scala:150`. The other `fn1` bindings at lines 296 and 316 have different types. Leave this site unresolved. |

The Scala change reads the type of an immutable value initialized directly by an explicit cast. An annotation wins. A later selection, generic method, type parameter or nearer term cannot borrow the cast. The regression fixtures check extraction and inheritance with a same-name decoy and shadowing. This changes extracted facts, so the graph facts schema moves from 51 to 52. The binding algorithm and binary encoding are unchanged. Use new homes to compare the old and new builds.

## Saved graph replay

The candidate recovered `AbstractNonEmptyInstances.scala:66`. The direct `FlatMap.tailRecM` result rose from 22 to 23 caller files. The union across 43 declarations rose from 29 to 30 of 31 files with no extras. The only remaining Scala oracle gap is the untyped `fn1` receiver. The other 14 battery probes preserved caller counts and aggregate linked site counts. The C++ caller, two Go ambiguity cases and two JavaScript files remain as classified above.

The [call-site comparison](scala-casts.csv) walks `graphQuery witnesses` with `edges: ["calls"]` and low confidence over all 37 Cats core Scala files containing `asInstanceOf` at commit `4a2ea736632c64aaf2e4915e6922e3585379382f`. Both walks consumed all eight pages. The site multiset rose from 1,293 to 1,323 with no removals. This accounts for all 30 additional links across 8,499 syntax sites in the full scope, from 3,844 to 3,874. The unknown receiver count fell from 962 to 932. Other unresolved counts held.

I checked each added site and target against source. The four immutable receivers on lines 35–38 account for 26 changes in `AbstractNonEmptyInstances`, including inherited declarations on `Foldable`, `FlatMap`, `Applicative`, `NonEmptyAlternative` and `SemigroupK`. The remaining four resolve `align` and `alignWith` on explicit `Align` casts in `NonEmptyChain` and `NonEmptyLazyList`. These results describe static declarations. They do not identify the runtime implementation. Retain the extraction change for owner review, with no inferred links for the unresolved factory.

## Next grammar

The [parser pilot](grammar-pilot.csv) measured every Lua, Ruby and Swift file under the 15 battery roots at the recorded revisions. The pilot used installed Python bindings from the benchmark environment, a warmup parse, then 100 independent parses of each source. Binding bytes count compiled extension files. They do not estimate the linked Rust binary delta. Source sizes differ, so these times describe these files only.

| Candidate | Recoverable task on these roots | Binding size | Median parse |
|---|---|---:|---:|
| Ruby | Redis `src/redis-trib.rb` has a same-file call at line 26 to `colorized` at line 3. No cross-file target exists. | 2,169,376 B | 489 µs |
| Lua | The only file is an xmake example. `add_requires` declares an external package. There is no local `require` target. | 103,296 B | 19 µs |
| Swift | The only file is a Swift package manifest importing PackageDescription. | 8,037,872 B | 69 µs |

Defer all three. Ruby has the only concrete local candidate. None supplies a real import and independently checkable local declaration, so none qualifies for a new dependency. No grammar was added and no new-parser size, startup or recall gain is claimed. Revisit with a pinned project containing a real import and an independent target oracle, then test a decoy, deletion, invalid syntax and dynamic dispatch before measuring a linked binary.

## Direct calls and negative controls

The all-grammar candidate SHA-256 was `68fea367e3812cea20ae1aadcaee569fc744de6c9301ca1999566c50e4f8c431`. All 101 scored rows match the baseline after removing the arm label. The [follow-up pin](history/README.md#follow-up-verification-and-decision) also produced a byte-identical candidate CSV. The [host offsets](history/host-offsets.csv) preserve the two script declarations on lines 2 and 3 and the single call on line 3 in both Vue and Svelte. SQL retains its table and view declarations. The SQL fixture contributes zero calls and is excluded from the call denominator. This check does not score SQL read edges.

| Fixture | [Before](history/grammar-before.csv) | [After](history/grammar-after.csv) | [Graphify](history/grammar-graphify.csv) |
|---|---:|---:|---:|
| Same-file calls among 67 extensions | 43/59 | 43/59 | 39/59 |
| Cross-file, unique target | 13/13 | 13/13 | 11/13 |
| Cross-file, same-name decoy | 13/13 | 13/13 | 10/13 |
| Script imports with decoy | 4/4 | 4/4 | 3/4 |
| False links after removing the actual script target | 0/4 | 0/4 | 2/4 |

Graphify alone found same-file calls in `swift`, `rb`, `lua`, `ex`, `groovy`, `zig`, `jl` and `f90`. Octocode alone found them in `asm`, `assembly`, `s`, `sc`, `sbt`, `hh`, `hxx`, `inl`, `ipp`, `tpp`, `cppm` and `ixx`. Both missed `dart`, `r`, `m`, `sol`, `pl`, `fs`, `hs` and `erl`. Graphify missed cross-file Scala and assembly, also Rust with the decoy, and Kotlin script-style imports. Its two removed-target false links were PowerShell and PHP. These are fixture differences, with no evidence here that every file of an extension behaves the same way.
