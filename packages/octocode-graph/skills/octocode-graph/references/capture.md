Load when a trusted Node workload needs local instrumentation against a saved graph.

# Capture a Node workload

Prefer a matching artifact when one exists. Use `capture` only with authorization to execute the specific trusted workload locally. The process inherits your privileges, environment and working directory. It can change data or contact services. There is no sandbox. Builds, queries and MCP provide no automatic execution of this entry.

1. Choose a saved build directory with retained native snapshots. The entry must be a file in its scope that the current Node executable can run directly. Paths are relative to your working directory. Pass application arguments after the script. No shell, package runner or preload is required.
2. Use a new directory under an existing parent. Keep it outside indexed source directories. Capture verifies the selected inventory and native snapshots before launch and after exit, and rechecks the base digest during import. Resolve stale inputs by refreshing the base and collecting again. Checks at these boundaries cannot detect temporary changes that were undone or changes outside the graph.
3. Keep `raw/`, `manifest.json` and `measured.json` private. Profiles and coverage can expose paths and source data. The revision defaults to the SHA-256 of the base export. Supply `--revision` for your own build label. The manifest also pins the export and each artifact by digest.

```sh
octocode-graph capture .octocode/base --out .octocode/off --workload off -- src/app.mjs
octocode-graph capture .octocode/base --out .octocode/on --workload on -- src/app.mjs --feature
octocode-graph query .octocode/off/measured.json 'trace workload:off COVERS'
octocode-graph query .octocode/on/measured.json 'trace workload:on COVERS'
```

Compare the endpoints after paging both answers. Confirm the same base digest and partial scope. Use a separate run for `--mode cpu` or `--mode heap` to avoid measuring under the coverage collector. Sampling can miss short calls. For existing artifacts, other runners or remote services use `enrich`.

The CLI prints JSON on stdout with the result and a suggested query for the entry. Workload output goes to stderr and stdin is closed. Coverage reports `fileObservations` counted once per mapped file per artifact and `unmappedScripts` for positive local scripts outside the file set. Child Node processes may inherit coverage. Only files available when the entry exits are collected. Wait for children in the workload and avoid background services.

The default timeout is 60 seconds. Change it with `--timeout-ms`. On interruption or timeout the CLI attempts to stop the process group on POSIX and the direct process on Windows. An unsuccessful run can leave diagnostic files. Discard them and retry with a new directory. The command cannot undo workload side effects.

[Interpret file evidence and choose a provider](providers.md#start-with-a-file)

## Check what an observation proves

For measured stacks add `--mode cpu --stacks` or `--mode heap --stacks` before the separator. Supply `--comparison-key KEY` when recording a controlled comparison. [Compare profiles](provider-profiles.md#compare-observed-paths) explains the matching conditions.

Two commands can import the same module even if only one calls its handler. On the graph package, `overview 3` and `evidence src/runtime/capture.ts` both load the query handlers through the same registry. File coverage alone cannot distinguish those calls. For a specific invocation, inspect an attributed span, a controlled test marker or a validated function counter in the raw recording.
