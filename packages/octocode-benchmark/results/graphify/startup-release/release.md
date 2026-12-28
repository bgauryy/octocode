# Graph package verification and release checklist

**Public installation is blocked.** On 2026-12-28 the registry returned Core 22.0.0, MCP 20.3.2 and Graph 0.1.0. Graph 0.1.0 requires MCP `^20.4.0`. An explicit range lookup returned E404 and a clean public install failed with ETARGET before either interface could start. Retain the dependency floor. A successful local installation cannot establish public availability.

| Check | Evidence and scope |
|---|---|
| Packed baseline, macOS arm64 | The frozen runtime subset passed both fresh builds and saved queries. CLI and stdio MCP each reported one call, line 2 and zero chunk hits. Both ran the packaged binary with SHA-256 `59457c54af74e1e431cf320c52a7cd3d6ef90e838f3453161232abc2b2a079f5`. Strict checking rejected the baseline subset because it excluded the exported skill. Only this measurement used `--runtime-only`. |
| Full packed candidate | Passed on macOS arm64, including the skill export. Each interface ran the installed binary twice, with one schema call, zero chunk hits and one verified line-2 call. The [receipt](packed.json) records the exact archive and executable hashes, pins and capabilities. |
| Version alignment | Rust, MCP and all eight platform manifests specify 20.4.0. The launcher pins those platforms exactly. Only the host platform was exercised here. |
| Read-only prepublish checks | Both packages fail on eight local platform portal resolutions. Graph 0.1.0 is occupied and its workspace dependency MCP 20.4.0 is absent. No resolution, version or registry tag was changed by these checks. |

The baseline runtime-only tarball SHA-256 values were `08f81211513b89e47350e78728e88cb4ed942765e08bbe3766f05ac3ee2a6868` for Graph, `6668f106eb21c16be1a23cd8d389b2234a5778d52b7128ffdee4638793bb6739` for MCP and `c15a50d040c7142f82e4046dcc6db2eb9a8a79fbfa02b95b0bb809e43f46601c` for Darwin arm64. That subset omits non-runtime files, so its archive size is unsuitable as a release-size baseline.

The [stamp repair](packed-final.json) and [subsequent LSP coverage fix](packed-gated.json) passed the same strict installation test. Both retained the same Graph and MCP archive hashes as the original candidate. The native archives changed. Core’s four selector additions live in the sibling checkout. This checkout uses a local `file:` resolution for Core, with the existing local platform portals intact. A clean install from the registry cannot reproduce that dependency until a compatible Core and launcher are available.

## Reproduce locally

Run from the repository root after a host build. Set `P` to the Python environment for the MCP benchmark. These commands use fresh paths under the checkout. The installed processes reject imports from ancestor dependencies, including symlinks that resolve outside the install. The probe verifies npm's dependency tree, archive integrity against the lock, the native catalog path and digest, and the executable actually spawned by Graph. It uses independent empty homes for CLI and MCP with LSP off.

```sh
export OCTOCODE_LANE=graph-package
B="$PWD/packages/octocode-benchmark/results/graphify"
W="$PWD/.octocode/tmp/package-probe-$(date +%s)"
mkdir -p "$W/packed" "$W/public"
export TMPDIR="$W" npm_config_cache="$W/npm-cache" npm_config_audit=false npm_config_fund=false
node skills-dev/octocode-dev/scripts/dev.mjs pin --dir "$W/pins" > "$W/pin.json"
for package in octocode-native/npm/darwin-arm64 octocode-mcp octocode-graph
do
  npm pack --ignore-scripts --pack-destination "$W/packed" "$PWD/packages/$package"
done
(
  cd "$W/packed" || exit 1
  printf '{"name":"packed-check","private":true}\n' > package.json
  npm install --ignore-scripts --offline ./*.tgz
)
"$P" -B "$B/package_probe.py" "$W/packed" "$W/pin.json" "$W/check"
```

Use the matching host platform directory on another machine. The example packages built outputs with install and pack scripts disabled. The optional TypeScript preview dependency and LSP behavior are outside this check.

Run the public checks separately. Preserve the install failure and both guard results if a dependency is still missing.

```sh
npm view @octocodeai/octocode-graph@0.1.0 dependencies --json
npm view '@octocodeai/octocode-mcp@^20.4.0' version --json
(
  cd "$W/public" || exit 1
  printf '{"name":"public-check","private":true}\n' > package.json
  npm install --ignore-scripts @octocodeai/octocode-graph@0.1.0
)
node skills-dev/octocode-dev/scripts/prepublish.mjs --package @octocodeai/octocode-mcp
node skills-dev/octocode-dev/scripts/prepublish.mjs --package @octocodeai/octocode-graph
```

## Release owner checklist

1. Choose an available compatible Core version for the added selectors. After it is available, pin it in the consumer, restore registry resolution in a release checkout, regenerate the contracts and check the generated schema and presentation. Rebuild the consumer and test the standard and all-grammar variants.
2. Confirm Rust, all eight platform packages and the launcher's exact platform pins agree. Verify the release checksums, test the full packed artifacts, review every regression and clear the managed local resolutions in the release checkout. Repeat the read-only guard checks at each applicable stage.
3. Follow [canary and promotion](../../../../octocode-native/docs/PUBLISHING.md#canary-and-promotion). The owner handles platform packages first, confirms all eight exact versions resolve, then handles the launcher. Check a clean registry installation, version, schema, stdio and real tool calls on each supported platform.
4. Repeat the public range lookup and installation of Graph 0.1.0. Verify both graph interfaces against a fresh fixture and confirm the saved query reports its caller. If shipping the new Graph code, choose an unused Graph version and repeat the full package, guard and registry checks.
5. Record accepted evidence and prior tags for rollback. Keep promotion on hold for any missing package, bad checksum, incorrect witness or unresolved release gate. The owner alone controls publishing and tag changes.
