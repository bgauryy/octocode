# Startup measurements on macOS arm64

The native schema change reduced five independent child launches to one. It uses the two existing full catalogs and the existing selected query views for unresolved references, witnesses and symbols. The caller still checks each limit. A direct engine that explicitly rejects the private request takes the older five-request path. That fallback costs one unsuccessful probe on a cold cache. Custom launchers still use the separate views.

## Native schema isolation

[Raw samples](t3-schema.csv) cover 20 paired rounds after launching each image once. The order reversed each round. The middle arm used the same candidate as the single request, with its five separate views. Both returned identical JSON values in every round. The native regression test also compared the five views directly. With and without `DISABLE_TOOLS=lspSearch`, these CLI catalogs retained LSP with batch size 5. A simulated catalog without LSP verified the null limit. CLI tool availability can differ from MCP routing.

| Native requests | Wall median / p95, ms | Median CPU, ms | Median largest child RSS, bytes | Median JSON bytes |
|---|---:|---:|---:|---:|
| Baseline, five | 142.17 / 223.62 | 209.36 | 42,467,328 | 37,922 |
| Candidate, five | 150.05 / 173.61 | 211.03 | 43,008,000 | 37,866 |
| Candidate, one | 105.57 / 130.95 | 44.53 | 43,155,456 | 37,868 |

The paired median difference for one request was −47.59 ms against baseline (95% interval −70.64 to −32.06) and −38.91 ms against five requests on the same candidate (−51.84 to −35.53). These intervals apply to schema discovery after initial launch. One request raised the median largest child RSS by 688,128 bytes against the baseline and 147,456 bytes against the candidate's five requests. RSS here is the largest individual child, with no estimate of concurrent total memory. Array framing added two bytes over the candidate's separate outputs. Raw catalog byte counts also include local executable names.

## First build and reuse

[Build trials](t3-wall.csv) used the same T3 native executable for both JavaScript packages. Each comparison alternated eight paired fresh homes. Each home then built a second empty repository with the same file. These were fresh processes with no graph chunk hits and LSP off. The packages came from a shared working tree. The native comparison above isolates the effect of combining schema calls.

| Branch and home | T2 median / p95, ms | T3 median / p95, ms | Median paired change, ms | Paired 95% interval, ms |
|---|---:|---:|---:|---:|
| Override, fresh | 11,262 / 20,796 | 9,163 / 11,437 | −2,595 | −6,958 to −195 |
| Override, reused | 1,960 / 4,470 | 1,826 / 3,354 | +63 | −357 to +336 |
| Installed, fresh | 2,899 / 4,834 | 2,554 / 6,487 | −171 | −1,001 to +683 |
| Installed, reused | 1,544 / 2,234 | 1,538 / 3,196 | +112 | −240 to +1,316 |

**Only fresh overrides cleared the paired speed criterion.** The median time to first byte across all schema launches fell from 4,179 to 3,492 ms in that cell. Copying and hashing the executable took 3,762 and 3,565 ms respectively. Installed startup had a different bottleneck. Its median cold digest took 918 and 1,056 ms, while first byte took 252 and 181 ms. First use means an empty home, with the operating system free to retain prior launch checks.

**Regressions.** Installed p95 increased for fresh and reused homes. Median fresh RSS rose from 159.1 to 162.4 MB on overrides and 168.3 to 172.8 MB installed. Median reused CPU rose from 230 to 310 ms and 205 to 215 ms respectively. Publishing an override image with the new integrity stamp took 57 ms median against 12 ms. Reused override verification rose from 8 to 29 ms. The [complete regression ledger](t3-metrics.csv) includes each lower-level increase in the `median_up` and `p95_up` columns. The intervals use 10,000 paired bootstrap resamples of the median difference, with no adjustment for multiple comparisons. The one-minute host load ranged from 36 to 85. With eight pairs the nearest-rank p95 is the slowest observation. Repeat installed trials on a quiet host before a release decision.

**Accuracy.** All 64 verified exports matched after removing the metrics clock, normalizing the recorded source root and replacing the generated chunk graph ID. All 64 contract hashes matched. The caller `entry` invoked `leaf` at line 2 in every graph. Every cold override copied the image once. Installed runs copied none. Neither branch made schema calls or copied images on reuse.

### Scope and rollback

The [metrics table](t3-metrics.csv) flags every observed median and p95 increase, including subphases, regardless of uncertainty. Times use independent monotonic spans. First byte runs from the first schema launch to the last schema process's first output. Each child start, first byte and parse interval appears in the [trace](t3-spans.csv). Installed schema reads can overlap digesting. Adding those spans overstates total wall time. The graph write span covers the verified data file. CPU comes from macOS `time -l` with user and system seconds rounded separately. Per-trial RSS is the maximum reported by that command.

Keep the private schema read for engines supporting it. The older launcher can still read every separate view. The executable cache retains the same layout and private permissions. A new identity record beside each image's leases lets the reader check older or changed images against the digest before use. Concurrent publishers use the same immutable hard-linked image. A same-size damaged image failed the new regression before the fix and now produces an explicit error. Preserve the last verified graph on any such failure. A rollback to the old reader would lose this corruption check. Use a clean home and a verified source binary for a rollback trial.

### Inputs and reproduction

The metadata baseline was `59457c54af74e1e431cf320c52a7cd3d6ef90e838f3453161232abc2b2a079f5`. The native candidate for both build arms was `e2aa862d64756edb8034e39e614d0535071820fd1c564fd08a22fb52afe52787`. These local development executables were 322,571,168 and 324,553,856 bytes respectively. The increase of 1,982,688 bytes includes concurrent workspace changes and cannot be assigned solely to this optimization. The integrated comparison uses its own candidate.

| SHA-256 input | Digest |
|---|---|
| Graph package with T2 spans | `c5cf04b9063483543b4f0cb737960aed13c5bd20ab14d6ae7fab3729082b7398` |
| Graph package with T3 request and integrity check | `22a074c4011aa431bf511a632554b78e0b12dadf097999d43327292613d112b7` |
| Python source | `f60f6eabc615da521f24d839d34048d1fb4ef052ae186c98a2617fb3715ef377` |
| Installed native package archive | `4837a6fa9e6d47f35a1521d560e7591c2cc60a390983d5b926094ea51da7a995` |
| Installed MCP package archive | `6668f106eb21c16be1a23cd8d389b2234a5778d52b7128ffdee4638793bb6739` |

Graph package digests use [package_hash](../mcp_compare.py) over the launcher, manifest and built JavaScript. Both frozen Graph packages ran against the same platform binary and MCP implementation. Installed trials resolved the actual npm platform dependency from an offline install of the local tarballs. Override trials set `OCTOCODE_NATIVE_BIN`. The child-process observer checked the selected image in each build. No trust rule changed.

Run [schema_startup.py](../schema_startup.py) with the two frozen binary paths and a new output directory under `.octocode/tmp/`. To repeat the build comparison with matching artifacts, use the two Graph launchers with [startup.py](../startup.py) and the **same candidate pin** for both arms. Use `--pairs 8` and pass both installed launcher paths. This focused run took only the build sample per invocation of `sample`, finishing overrides before installed trials. The full runner also exercises refresh, queries and Graphify. Keep results from different paths and host loads separate.

## Explicit parser verification

The [standard build](selectors-standard.json) passed 33 checks in 45 requests. The [all-grammar build](selectors-all.json) passed 33 checks in 57 requests. Each used one fresh MCP server and separate CLI calls. The native graph commands are only exposed through the CLI. Both MCP sessions closed cleanly.

For Bash (`bash`, language ID `shellscript`), PHP, Kotlin and PowerShell, the standard build reported an unsupported language on explicit selection. It advertised none of those four grammar capabilities. With all grammars enabled, a nonstandard filename selected by `parser` and a directory selected by `parserGlobs` yielded the same two declarations as the ordinary extension. Following every one-row first page recovered both declarations. The mapped and ordinary graphs each linked the single expected call. Both builds rejected unknown selectors. Two matching supported parsers produced a disclosed skip. The standard build used its enabled JavaScript and TypeScript grammars for this conflict control.

Run [selectors.mjs](../selectors.mjs) with a frozen native executable, `standard` or `all`, and a new directory under `.octocode/tmp/`. The script writes the complete local traffic to `raw.json` and the portable verdicts to `selectors.json`.
