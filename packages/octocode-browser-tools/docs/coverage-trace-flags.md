# Capture recipes and launch flags

Run performance/footprint captures with `/cli check --recipe <name> --options '<json>'` (or MCP `check`). Outputs save to the run folder:

| Recipe | Options | Saved files | Summary metrics |
| --- | --- | --- | --- |
| `coverage` | `COVERAGE_URL`, `COVERAGE_MS`, `COVERAGE_JS`, `COVERAGE_CSS` (both default `true`) | `coverage.json`, `coverage-ranges.json` | Per-type totals + top 20 scripts/sheets by unused bytes |
| `trace-capture` | `TRACE_MS` (required), `TRACE_URL`, `TRACE_CATEGORIES` (JSON array) | `trace.json` | Bytes, streamed chunks, data-loss flag |
| `heap-snapshot` | `HEAP_COLLECT_GARBAGE` | `heap.heapsnapshot` | Total bytes streamed |
| `page-pdf` | `PDF_LANDSCAPE`, `PDF_PRINT_BACKGROUND`, `PDF_SCALE` (`0.1–2`) | `page.pdf` | Bytes + stream/base64 transfer mode |

## Recipe notes

- **`coverage`**: Combines V8 `Profiler.startPreciseCoverage` (`callCount`, `detailed`, innermost-block resolution) and Blink CSS rule tracking before loading optional `COVERAGE_URL` and waiting `COVERAGE_MS`. `usedBytes + unusedBytes == totalBytes` on every entry; `coverage-ranges.json` stores UTF-16 `{start, end}` unused spans; anonymous tool-evaluated scripts increment `skippedAnonymousScripts`.
- **`trace-capture`**: Streams `Tracing.start` (`ReturnAsStream`) → `Tracing.end` into `trace.json` (`{"traceEvents":[...]}` for Perfetto / DevTools Performance). Default categories: `devtools.timeline`, `disabled-by-default-devtools.timeline`, `v8.execute`, `blink.user_timing`, `loading`, `latencyInfo`.
- **`heap-snapshot`**: Optional `HeapProfiler.collectGarbage` followed by `takeHeapSnapshot`, streaming `addHeapSnapshotChunk` directly to disk without buffering in memory.
- **`page-pdf`**: Streams `Page.printToPDF` (`ReturnAsStream`), falling back to base64 when required by the build.

## Typed `open.launch` flags

Pass fresh-process Chrome flags inside `open.launch` (`{"launch": {"windowSize": "1280x800"}}`):

| `open.launch` field | Engine flag | Behavior |
| --- | --- | --- |
| `enableFeatures` | `--enableFeatures` | Merged into `--enable-features` (`WebMCP` is always included). |
| `disableFeatures` | `--disableFeatures` | Merged into `--disable-features`. |
| `blinkFeatures` | `--blinkFeatures` | Merged into `--enable-blink-features`. |
| `chromeFlags` | `--chrome-flags` | Extra `--name` / `--name=value` switches validated against `chromeFlagDenylist` (blocks `--disable-web-security`, `--no-sandbox`, duplicate/conflicting switches, and flags owned by typed fields). |
| `windowSize`, `userAgent`, `chromePath`, `proxy`, `profile` | Matching engine flags | Applied on fresh browser launch (`proxy` server URLs are redacted to `proxy: true` in replies). |

Reused browsers report `launchFlagsIgnored: true`; combining `attach: true` with `launch` flags is refused.
