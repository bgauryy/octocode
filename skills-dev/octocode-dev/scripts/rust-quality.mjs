#!/usr/bin/env node
// Opt-in Rust quality tools for packages/octocode-native, pinned in its dev-tools.json.
// Usage: node skills-dev/octocode-dev/scripts/rust-quality.mjs <tools|pins|fuzz|miri|llvm-lines> [options]
//   tools [--json]                                   pinned vs installed; prints install commands, installs nothing
//   pins <tool...>                                   `name@version,...` for CI installs (taiki-e/install-action, cargo install)
//   fuzz [--smoke] [--seconds N] [--target-dir D] [target...]   libFuzzer on the pinned nightly, time-bounded
//   miri [--target-dir D]                            the selected tests under Miri, with a deadline
//   llvm-lines [package] [--timings] [--target-dir D] [-- extra]   LLVM IR lines per generic instantiation
//   units [--file <cargo.jsonl>] [-- <cargo build args>]   units cargo rebuilt (fresh:false) vs reused, as JSON;
//                                                    without --file it runs cargo build through the build-slot wrapper
//   unit-diff <a.json> <b.json>                      unit keys only in A, only in B and shared, from two
//                                                    `cargo build --unit-graph -Z unstable-options` files
import { spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { isMainModule } from './lib/entrypoint.mjs';
import { ROOT } from './lib/workspaces.mjs';

export const NATIVE = path.join(ROOT, 'packages', 'octocode-native');
const require = createRequire(import.meta.url);

function defaultTargets() {
  const { PLATFORMS } = require(path.join(NATIVE, 'bin', 'platform.cjs'));
  return [...new Set(Object.values(PLATFORMS).map(entry => entry.triple))];
}

export function loadManifest(file = path.join(NATIVE, 'dev-tools.json')) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

export function parseVersion(text) {
  return /\d+\.\d+\.\d+/.exec(text)?.[0] ?? null;
}

export function installCommand(tool) {
  return `cargo install --locked ${tool.name}@${tool.version}`;
}

/** `name@version` of each named tool, comma-joined; throws on a name the manifest does not pin. */
export function pinSpec(manifest, names) {
  if (names.length === 0) throw new Error('name at least one pinned tool');
  return names.map(name => {
    const tool = manifest.tools.find(entry => entry.name === name);
    if (!tool) throw new Error(`${name} is not pinned in dev-tools.json`);
    return `${tool.name}@${tool.version}`;
  }).join(',');
}

/** Each pinned tool against the installed one; `run` only executes version probes. */
export function inventory(manifest, run = probe) {
  return manifest.tools.map(tool => {
    const [command, ...args] = tool.versionCommand;
    const { status, stdout } = run(command, args);
    const have = status === 0 ? parseVersion(stdout) : null;
    const state = have === null ? 'missing' : have === tool.version ? 'ok' : 'mismatch';
    return { name: tool.name, want: tool.version, have, state, optional: Boolean(tool.optional), install: installCommand(tool), use: tool.use };
  });
}

function probe(command, args) {
  const result = spawnSync(command, args, { cwd: NATIVE, encoding: 'utf8' });
  return { status: result.status, stdout: `${result.stdout ?? ''}${result.stderr ?? ''}` };
}

const nightly = manifest => `+${manifest.toolchains.nightly.channel}`;

export function fuzzInvocation(manifest, { target, seconds, targetDir }) {
  const { dir, targets, libfuzzer } = manifest.fuzz;
  if (!targets.includes(target)) throw new Error(`unknown fuzz target "${target}" (known: ${targets.join(', ')})`);
  const corpus = `${dir}/corpus/${target}`;
  const seeds = `${dir}/seeds/${target}`;
  const args = [nightly(manifest), 'fuzz', 'run', '--fuzz-dir', dir, '--target-dir', targetDir ?? `${dir}/target`];
  return { command: 'cargo', args: [...args, target, corpus, seeds, '--', `-max_total_time=${seconds}`, ...libfuzzer], corpus };
}

export function miriInvocations(manifest, { targetDir }) {
  return manifest.miri.runs.map(run => {
    const tests = run.exact ? ['--exact', ...run.exact] : [run.filter];
    const skips = (run.skip ?? []).flatMap(name => ['--skip', name]);
    const env = { ...run.env, ...(run.miriflags && { MIRIFLAGS: run.miriflags }), ...(targetDir && { CARGO_TARGET_DIR: targetDir }) };
    const args = [nightly(manifest), 'miri', 'test', '--locked', '-p', run.package, '--lib', '--', ...tests, ...skips];
    return { command: 'cargo', args, env, why: run.why };
  });
}

export function llvmLinesInvocations(manifest, { pkg, timings, targetDir, extra = [] }) {
  const selection = ['--locked', '-p', pkg ?? manifest.llvmLines.package, ...manifest.llvmLines.args];
  const env = { CARGO_TARGET_DIR: path.resolve(NATIVE, targetDir ?? manifest.llvmLines.targetDir) };
  const lines = { command: 'cargo', args: ['llvm-lines', ...selection, ...extra], env };
  return timings ? [{ command: 'cargo', args: ['build', ...selection, '--timings'], env }, lines] : [lines];
}

/** Workspace package name → crate directory. */
export function crateDirs() {
  const crates = path.join(NATIVE, 'crates');
  return new Map(readdirSync(crates).flatMap(dir => {
    const name = /^name = "([^"]+)"/m.exec(readFileSync(path.join(crates, dir, 'Cargo.toml'), 'utf8'))?.[1];
    return name ? [[name, path.join(crates, dir)]] : [];
  }));
}

/** Compiled units in cargo `--message-format json` lines: how many cargo rebuilt (`fresh: false`) and which. */
export function countUnits(text) {
  const artifacts = String(text).split('\n').flatMap(line => {
    try { const message = JSON.parse(line); return message.reason === 'compiler-artifact' ? [message] : []; } catch { return []; }
  });
  const rebuilt = artifacts.filter(artifact => artifact.fresh === false);
  const label = artifact => `${artifact.package_id.split(/[#@ ]/).filter(Boolean).at(-2) ?? artifact.package_id} ${artifact.target.kind.join(',')} ${artifact.target.name}${artifact.profile?.test ? ' (test)' : ''}`;
  return { units: artifacts.length, fresh: artifacts.length - rebuilt.length, rebuilt: rebuilt.length, rebuiltUnits: rebuilt.map(label).toSorted() };
}

const profileFlags = profile => [
  profile?.opt_level ?? '',
  profile?.debuginfo ?? '',
  profile?.debug_assertions ?? '',
  profile?.overflow_checks ?? '',
  profile?.lto ?? '',
  profile?.panic ?? '',
  profile?.codegen_units ?? '',
  profile?.incremental ?? '',
  profile?.test ? 'test' : 'notest',
].join(':');

/** One identity per unit of a `--unit-graph` file: package, target, mode, compilation flags and features. */
const unitKey = unit => [
  unit.pkg_id,
  unit.target?.name,
  (unit.target?.kind ?? []).join(','),
  unit.mode,
  profileFlags(unit.profile),
  (unit.features ?? []).toSorted().join(','),
].join(' | ');

/** Unit keys only in graph A, only in B, and how many both share (build vs test sharing proof). */
export function diffUnitGraphs(a, b) {
  const left = new Set((a.units ?? []).map(unitKey));
  const right = new Set((b.units ?? []).map(unitKey));
  return { onlyA: [...left].filter(key => !right.has(key)).toSorted(), onlyB: [...right].filter(key => !left.has(key)).toSorted(), shared: [...left].filter(key => right.has(key)).length };
}

function units(_manifest, options) {
  let text;
  if (options.file) {
    text = readFileSync(path.resolve(options.file), 'utf8');
  } else {
    const run = spawnSync(process.execPath, [path.join(NATIVE, 'scripts', 'build-slot.cjs'), '--', 'cargo', 'build', '--message-format=json', ...options.extra], { cwd: NATIVE, encoding: 'utf8', maxBuffer: 512 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
    if (run.status !== 0) { console.error(`rust-quality: cargo build exited ${run.status}`); return run.status ?? 1; }
    text = run.stdout;
  }
  console.log(JSON.stringify(countUnits(text), null, 2));
  return 0;
}

function unitDiff(_manifest, options) {
  const [a, b] = options.positional;
  if (!a || !b) { console.error('Usage: rust-quality.mjs unit-diff <a.json> <b.json>'); return 2; }
  const read = file => JSON.parse(readFileSync(path.resolve(file), 'utf8'));
  const diff = diffUnitGraphs(read(a), read(b));
  console.log(JSON.stringify(diff, null, 2));
  return diff.onlyA.length || diff.onlyB.length ? 1 : 0;
}

function parseOptions(argv) {
  const options = { positional: [], extra: [] };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === '--') {
      options.extra = argv.slice(index + 1);
      break;
    }
    if (arg === '--seconds' || arg === '--target-dir' || arg === '--file') options[arg.slice(2)] = argv[++index];
    else if (arg.startsWith('--')) options[arg.slice(2)] = true;
    else options.positional.push(arg);
  }
  return options;
}

function execute({ command, args, env }, timeoutSeconds) {
  console.error(`$ ${Object.entries(env ?? {}).map(([key, value]) => `${key}=${value} `).join('')}${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, {
    cwd: NATIVE,
    stdio: 'inherit',
    env: { ...process.env, ...env },
    ...(timeoutSeconds && { timeout: timeoutSeconds * 1000, killSignal: 'SIGTERM' }),
  });
  if (result.error?.code === 'ETIMEDOUT') {
    console.error(`rust-quality: deadline of ${timeoutSeconds}s reached; stopped.`);
    return 124;
  }
  if (result.error) {
    console.error(`rust-quality: ${command} failed to start: ${result.error.message}`);
    return 1;
  }
  return result.status ?? 1;
}

/**
 * Inspect installed rustup channels, required components and cross-compilation targets without
 * triggering rustup's auto-install on an absent channel.
 */
export function toolchainInventory(manifest, run = probe, expectedTargets = defaultTargets()) {
  const listed = run('rustup', ['toolchain', 'list']);
  const installedChannels = listed.status === 0
    ? listed.stdout.split('\n').map(line => line.trim().split(/\s+/)[0]).filter(Boolean)
    : [];
  const hasChannel = channel => installedChannels.some(entry => entry === channel || entry.startsWith(`${channel}-`));

  const inspect = (spec, wantTargets = []) => {
    if (!spec?.channel) return null;
    if (!hasChannel(spec.channel)) {
      return {
        channel: spec.channel,
        state: 'missing',
        missingComponents: [...(spec.components ?? [])],
        missingTargets: [...wantTargets],
      };
    }
    let missingComponents = [];
    if ((spec.components ?? []).length > 0) {
      const comps = run('rustup', ['component', 'list', '--installed', '--toolchain', spec.channel]);
      const lines = comps.status === 0 ? comps.stdout.split('\n').map(line => line.trim()).filter(Boolean) : [];
      missingComponents = spec.components.filter(comp => !lines.some(line => line === comp || line.startsWith(`${comp}-`)));
    }
    let missingTargets = [];
    if (wantTargets.length > 0) {
      const targets = run('rustup', ['target', 'list', '--installed', '--toolchain', spec.channel]);
      const lines = new Set(targets.status === 0 ? targets.stdout.split('\n').map(line => line.trim()).filter(Boolean) : []);
      missingTargets = wantTargets.filter(triple => !lines.has(triple));
    }
    return {
      channel: spec.channel,
      state: missingComponents.length === 0 ? 'ok' : 'incomplete',
      missingComponents,
      missingTargets,
    };
  };

  return {
    stable: inspect(manifest.toolchains?.stable, expectedTargets),
    nightly: inspect(manifest.toolchains?.nightly, []),
  };
}

/** Exit code 2 with the install commands when a needed tool or the nightly (and its components) is absent. */
export function requireTools(
  manifest,
  names,
  needsNightly,
  { run = probe, logError = console.error, setExitCode = code => { process.exitCode = code; } } = {},
) {
  const missing = inventory({ ...manifest, tools: manifest.tools.filter(tool => names.includes(tool.name)) }, run)
    .filter(row => row.state !== 'ok')
    .map(row => `${row.name} ${row.have ?? 'missing'} (want ${row.want}): ${row.install}`);
  if (needsNightly && manifest.toolchains?.nightly) {
    const { channel, install } = manifest.toolchains.nightly;
    const { nightly: state } = toolchainInventory(manifest, run, []);
    if (state?.state === 'missing') {
      missing.push(`${channel} toolchain missing: ${install}`);
    } else if (state?.missingComponents.length > 0) {
      missing.push(
        `${channel} missing components (${state.missingComponents.join(', ')}): rustup component add --toolchain ${channel} ${state.missingComponents.join(' ')}`,
      );
    }
  }
  if (missing.length === 0) return true;
  logError(`rust-quality: install first (nothing installs automatically):\n  ${missing.join('\n  ')}`);
  setExitCode(2);
  return false;
}

function tools(manifest, options) {
  const rows = inventory(manifest);
  const channels = toolchainInventory(manifest);
  if (options.json) {
    console.log(JSON.stringify(rows, null, 2));
  } else {
    for (const row of rows) {
      const flag = row.state === 'ok' ? 'ok      ' : row.optional ? 'optional' : row.state.padEnd(8);
      const fix = row.state === 'ok' ? '' : `  → ${row.install}`;
      console.log(`${flag} ${row.name.padEnd(17)} want ${row.want.padEnd(8)} have ${(row.have ?? '-').padEnd(8)} ${row.use}${fix}`);
    }
    const { stable, nightly: pinned } = manifest.toolchains;
    const stableState = channels.stable?.state ?? 'unknown';
    const nightlyState = channels.nightly?.state ?? 'unknown';
    console.log(
      `toolchains: stable ${stable.channel} [${stableState}] (${stable.pinnedBy}); nightly ${pinned.channel} [${nightlyState}] (${pinned.usedBy.join(', ')})`,
    );
    if (channels.stable?.state === 'missing') {
      console.log(`  → rustup toolchain install ${stable.channel} --component ${(stable.components ?? []).join(',')}`);
    } else if (channels.stable?.missingComponents.length > 0) {
      console.log(`  → rustup component add --toolchain ${stable.channel} ${channels.stable.missingComponents.join(' ')}`);
    }
    if (channels.stable?.missingTargets.length > 0) {
      console.log(`  cross targets not installed (${channels.stable.missingTargets.length}): rustup target add --toolchain ${stable.channel} ${channels.stable.missingTargets.join(' ')}`);
    }
    if (channels.nightly?.state === 'missing') {
      console.log(`  → ${pinned.install}`);
    } else if (channels.nightly?.missingComponents.length > 0) {
      console.log(`  → rustup component add --toolchain ${pinned.channel} ${channels.nightly.missingComponents.join(' ')}`);
    }
  }
  const toolchainFailed = channels.stable?.state !== 'ok' || channels.nightly?.state !== 'ok';
  return rows.some(row => row.state !== 'ok' && !row.optional) || toolchainFailed ? 1 : 0;
}

function pins(manifest, options) {
  try {
    console.log(pinSpec(manifest, options.positional));
    return 0;
  } catch (error) {
    console.error(`rust-quality: ${error.message}`);
    return 1;
  }
}

function fuzz(manifest, options) {
  if (!requireTools(manifest, ['cargo-fuzz'], true)) return process.exitCode;
  const seconds = Number(options.seconds ?? (options.smoke ? manifest.fuzz.smokeSeconds : manifest.fuzz.seconds));
  const targets = options.positional.length > 0 ? options.positional : manifest.fuzz.targets;
  for (const target of targets) {
    const invocation = fuzzInvocation(manifest, { target, seconds, targetDir: options['target-dir'] });
    // libFuzzer grows the first corpus directory (gitignored) and only reads the seeds.
    mkdirSync(path.join(NATIVE, invocation.corpus), { recursive: true });
    const status = execute(invocation);
    if (status !== 0) return status;
  }
  return 0;
}

function miri(manifest, options) {
  if (!requireTools(manifest, [], true)) return process.exitCode;
  for (const invocation of miriInvocations(manifest, { targetDir: options['target-dir'] })) {
    console.error(`miri: ${invocation.why}`);
    const status = execute(invocation, manifest.miri.deadlineSeconds);
    if (status !== 0) return status;
  }
  return 0;
}

function llvmLines(manifest, options) {
  if (!requireTools(manifest, ['cargo-llvm-lines'], false)) return process.exitCode;
  const invocations = llvmLinesInvocations(manifest, {
    pkg: options.positional[0],
    timings: options.timings,
    targetDir: options['target-dir'],
    extra: options.extra,
  });
  for (const invocation of invocations) {
    const status = execute(invocation);
    if (status !== 0) return status;
  }
  return 0;
}

const COMMANDS = { tools, pins, fuzz, miri, 'llvm-lines': llvmLines, units, 'unit-diff': unitDiff };

function main() {
  const [name, ...rest] = process.argv.slice(2);
  const command = COMMANDS[name];
  if (!command) {
    console.error(`Usage: rust-quality.mjs <${Object.keys(COMMANDS).join('|')}> [options] (see the header of this file)`);
    process.exit(1);
  }
  process.exit(command(loadManifest(), parseOptions(rest)) ?? 0);
}

if (isMainModule(import.meta.url)) main();
