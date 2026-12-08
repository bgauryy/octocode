#!/usr/bin/env node
// Scaffold, Zod-validate, sign (Ed25519), and package tinyeditor plugins.
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, dirname, join, posix, resolve, sep } from 'node:path';
import {
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  sign as cryptoSign,
  verify as cryptoVerify,
} from 'node:crypto';
import { gzipSync } from 'node:zlib';
import { z } from 'zod';
import {
  ID_REGEX,
  LegacyManifestSchema,
  ManifestV1Schema,
  PluginSigSchema,
  RegistryIndexSchema,
  ViewNodeSchema,
  formatZodIssues,
  manifestJsonSchema,
} from './schema.mjs';

const MAX_MANIFEST_BYTES = 1024 * 1024;
const MAX_PAGE_BYTES = 1024 * 1024;
const MAX_ICON_BYTES = 512 * 1024;
const MAX_WASM_BYTES = 64 * 1024 * 1024;

const SKIP_TOP = new Set(['target', 'src', '.git', 'node_modules']);
const SKIP_FILES = new Set(['.install.toml', 'plugin.sig', 'Cargo.toml', 'Cargo.lock', '.DS_Store']);

const ED25519_SPKI_PREFIX = Buffer.from('302a300506032b6570032100', 'hex');
const ED25519_PKCS8_PREFIX = Buffer.from('302e020100300506032b657004220420', 'hex');

const ROOT_HELP = `Usage: node scripts/plugin-tool.mjs <subcommand> [options]

Scaffold, Zod-validate, sign (Ed25519), and package tinyeditor plugins.

Subcommands:
  init            Scaffold a plugin folder (Manifest v1 or legacy api = 4)
  validate        Validate plugin.toml (via Zod), assets, byte caps, and plugin.sig
  validate-view   Validate a tiny_view JSON ViewNode[] payload via Zod
  validate-index  Validate a plugins/index.toml registry catalog via Zod
  schema          Print or write the generated JSON Schema (from Zod ManifestV1Schema)
  keygen          Generate an Ed25519 publisher keypair (never prints secret key material)
  sign            Compute PACKAGE_SIG_V1 SHA-256 digest and write Ed25519 plugin.sig
  pack            Validate and build a deterministic .tinyplugin archive + registry snippet

Common options:
  --dir <path>            Plugin folder path (init, validate, sign, pack)
  --file <path>           JSON or TOML file path (validate-view, validate-index)
  --out <path>            Output file path (pack, schema)
  --out-dir <path>        Directory for generated keypair files (keygen)
  --id <plugin-id>        Plugin id matching ^[a-z0-9][a-z0-9_-]{0,63}$ (init)
  --name <title>          Human-readable plugin name (init)
  --template <kind>       full | panel | agent | net | data | legacy-v4 (default: panel)
  --permissions <csv>     Comma-separated permissions (init)
  --hosts <csv>           Comma-separated HTTPS/loopback host_permissions patterns (init)
  --key <path>            Private key file (.key) produced by keygen (sign)
  --key-id <id>           Publisher or official key identifier (keygen, sign)
  --force                 Overwrite existing keypair files in --out-dir (keygen)
  --strict                Require plugin.sig and compiled plugin.wasm when WASM-backed (validate)
  --allow-unsigned        Allow packing without plugin.sig for local development (pack)
  --help                  Show usage, inputs, outputs, effects, and exit codes

Outputs & Effects:
  Prints one JSON object on stdout ({ "ok": true|false, ... }).
  keygen writes <key-id>.key (mode 0600) and <key-id>.pub; sign writes <dir>/plugin.sig;
  init writes plugin files under <dir>; pack/schema write <out>; validate* are read-only.

Exit codes:
  0  Success
  2  Invalid CLI arguments, Zod schema violation, or signature failure
  1  Unexpected filesystem or runtime error
`;

const SUB_HELP = {
  init: `Usage: node scripts/plugin-tool.mjs init --dir <path> --id <id> [--name <title>] [--template full|panel|agent|net|data|legacy-v4] [--permissions <csv>] [--hosts <csv>]`,
  validate: `Usage: node scripts/plugin-tool.mjs validate --dir <path> [--strict]`,
  'validate-view': `Usage: node scripts/plugin-tool.mjs validate-view --file <view.json>`,
  'validate-index': `Usage: node scripts/plugin-tool.mjs validate-index --file <index.toml>`,
  schema: `Usage: node scripts/plugin-tool.mjs schema [--out <plugin-manifest-v1.schema.json>]`,
  keygen: `Usage: node scripts/plugin-tool.mjs keygen --out-dir <path> [--key-id <id>] [--force]`,
  sign: `Usage: node scripts/plugin-tool.mjs sign --dir <path> --key <path> [--key-id <id>]`,
  pack: `Usage: node scripts/plugin-tool.mjs pack --dir <path> --out <file.tinyplugin> [--allow-unsigned]`,
};

function parseArgs(argv) {
  const positionals = [];
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--help' || arg === '-h') {
      flags.help = true;
    } else if (arg.startsWith('--')) {
      const eq = arg.indexOf('=');
      if (eq !== -1) {
        flags[arg.slice(2, eq)] = arg.slice(eq + 1);
      } else {
        const key = arg.slice(2);
        const next = argv[i + 1];
        if (next === undefined || next.startsWith('--')) {
          flags[key] = true;
        } else {
          flags[key] = next;
          i += 1;
        }
      }
    } else {
      positionals.push(arg);
    }
  }
  return { sub: positionals[0] || null, flags };
}

function out(code, payload) {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
  process.exit(code);
}

// Dependency-free TOML parser feeding clean JS objects into Zod schemas.
function stripComment(line) {
  let inSingle = false;
  let inDouble = false;
  let escape = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (escape) { escape = false; continue; }
    if (inDouble && ch === '\\') { escape = true; continue; }
    if (ch === "'" && !inDouble) inSingle = !inSingle;
    else if (ch === '"' && !inSingle) inDouble = !inDouble;
    else if (ch === '#' && !inSingle && !inDouble) return line.slice(0, i);
  }
  return line;
}

function splitTopLevel(text, delimiter) {
  const parts = [];
  let depthSq = 0;
  let depthCurly = 0;
  let inSingle = false;
  let inDouble = false;
  let escape = false;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (escape) { escape = false; continue; }
    if (inDouble && ch === '\\') { escape = true; continue; }
    if (ch === "'" && !inDouble) inSingle = !inSingle;
    else if (ch === '"' && !inSingle) inDouble = !inDouble;
    else if (!inSingle && !inDouble) {
      if (ch === '[') depthSq += 1;
      else if (ch === ']') depthSq -= 1;
      else if (ch === '{') depthCurly += 1;
      else if (ch === '}') depthCurly -= 1;
      else if (ch === delimiter && depthSq === 0 && depthCurly === 0) {
        parts.push(text.slice(start, i));
        start = i + 1;
      }
    }
  }
  parts.push(text.slice(start));
  return parts;
}

function parseValue(raw) {
  const s = raw.trim();
  if (!s) throw new Error('empty TOML value');
  if (s === 'true') return true;
  if (s === 'false') return false;
  if (/^-?\d+$/.test(s)) return Number.parseInt(s, 10);
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    if (s.startsWith("'")) return s.slice(1, -1);
    return JSON.parse(s);
  }
  if (s.startsWith('[') && s.endsWith(']')) {
    const inner = s.slice(1, -1).trim();
    if (!inner) return [];
    return splitTopLevel(inner, ',')
      .map((item) => item.trim())
      .filter(Boolean)
      .map(parseValue);
  }
  if (s.startsWith('{') && s.endsWith('}')) {
    const inner = s.slice(1, -1).trim();
    const obj = {};
    if (!inner) return obj;
    for (const entry of splitTopLevel(inner, ',')) {
      const trimmed = entry.trim();
      if (!trimmed) continue;
      const eq = trimmed.indexOf('=');
      if (eq === -1) throw new Error(`invalid inline table entry: ${trimmed}`);
      const k = trimmed.slice(0, eq).trim().replace(/^["']|["']$/g, '');
      obj[k] = parseValue(trimmed.slice(eq + 1));
    }
    return obj;
  }
  throw new Error(`unsupported TOML literal: ${s}`);
}

export function parseToml(source) {
  const root = {};
  let current = root;
  const lines = source.split(/\r?\n/);
  let pending = '';
  const balance = (str) => {
    let sq = 0;
    let cu = 0;
    let inS = false;
    let inD = false;
    let esc = false;
    for (const ch of str) {
      if (esc) { esc = false; continue; }
      if (inD && ch === '\\') { esc = true; continue; }
      if (ch === "'" && !inD) inS = !inS;
      else if (ch === '"' && !inS) inD = !inD;
      else if (!inS && !inD) {
        if (ch === '[') sq += 1;
        else if (ch === ']') sq -= 1;
        else if (ch === '{') cu += 1;
        else if (ch === '}') cu -= 1;
      }
    }
    return sq === 0 && cu === 0 && !inS && !inD;
  };

  const ensurePath = (segments, arrayItem) => {
    let target = root;
    for (let i = 0; i < segments.length; i += 1) {
      const seg = segments[i];
      const last = i === segments.length - 1;
      if (last && arrayItem) {
        if (!Array.isArray(target[seg])) target[seg] = [];
        const obj = {};
        target[seg].push(obj);
        return obj;
      }
      if (Array.isArray(target[seg])) {
        target = target[seg][target[seg].length - 1];
      } else {
        if (!target[seg] || typeof target[seg] !== 'object') target[seg] = {};
        target = target[seg];
      }
    }
    return target;
  };

  for (let idx = 0; idx < lines.length; idx += 1) {
    const cleaned = stripComment(lines[idx]).trim();
    if (!cleaned && !pending) continue;
    pending = pending ? `${pending} ${cleaned}` : cleaned;
    if (!balance(pending)) continue;
    const stmt = pending.trim();
    pending = '';
    if (!stmt) continue;

    if (stmt.startsWith('[[') && stmt.endsWith(']]')) {
      const segs = stmt.slice(2, -2).trim().split('.').map((p) => p.trim());
      current = ensurePath(segs, true);
    } else if (stmt.startsWith('[') && stmt.endsWith(']')) {
      const segs = stmt.slice(1, -1).trim().split('.').map((p) => p.trim());
      current = ensurePath(segs, false);
    } else {
      const eq = stmt.indexOf('=');
      if (eq === -1) throw new Error(`line ${idx + 1}: expected key = value`);
      const key = stmt.slice(0, eq).trim().replace(/^["']|["']$/g, '');
      current[key] = parseValue(stmt.slice(eq + 1));
    }
  }
  if (pending) throw new Error('unterminated multi-line value in TOML');
  return root;
}

function collectPackageFiles(rootDir) {
  const entries = [];
  const symlinks = [];
  function walk(absDir, relPrefix) {
    for (const name of readdirSync(absDir).sort()) {
      const rel = relPrefix ? `${relPrefix}/${name}` : name;
      if (!relPrefix && (SKIP_TOP.has(name) || SKIP_FILES.has(name))) continue;
      if (name === '.DS_Store') continue;
      const full = join(absDir, name);
      const lst = lstatSync(full);
      if (lst.isSymbolicLink()) {
        symlinks.push(rel);
        continue;
      }
      if (lst.isDirectory()) walk(full, rel);
      else if (lst.isFile()) entries.push({ rel, full, size: lst.size });
    }
  }
  walk(rootDir, '');
  entries.sort((a, b) => Buffer.compare(Buffer.from(a.rel, 'utf8'), Buffer.from(b.rel, 'utf8')));
  return { entries, symlinks };
}

function computePackageDigest(rootDir) {
  const { entries, symlinks } = collectPackageFiles(rootDir);
  const hash = createHash('sha256');
  hash.update(Buffer.from('tinyeditor-plugin-sig-v1\0', 'utf8'));
  for (const item of entries) {
    const pathBytes = Buffer.from(item.rel, 'utf8');
    const lenBuf = Buffer.alloc(4);
    lenBuf.writeUInt32BE(pathBytes.length, 0);
    const fileDigest = createHash('sha256').update(readFileSync(item.full)).digest();
    hash.update(lenBuf);
    hash.update(pathBytes);
    hash.update(fileDigest);
  }
  const digest = hash.digest();
  return { digest, hex: digest.toString('hex'), entries, symlinks };
}

function signingPayload(digestBuf) {
  return Buffer.concat([Buffer.from('tinyeditor-plugin-ed25519-v1\0', 'utf8'), digestBuf]);
}

function verifySigFile(sigPath, expectedHex) {
  let rawSig;
  try {
    rawSig = parseToml(readFileSync(sigPath, 'utf8'));
  } catch (err) {
    return { ok: false, error: `failed to parse plugin.sig: ${err.message}` };
  }
  const parsed = PluginSigSchema.safeParse(rawSig);
  if (!parsed.success) {
    return { ok: false, error: `plugin.sig Zod error: ${formatZodIssues(parsed.error.issues).join('; ')}` };
  }
  const sigToml = parsed.data;
  if (sigToml.package_sha256 !== expectedHex) {
    return { ok: false, error: `plugin.sig package_sha256 mismatch (${sigToml.package_sha256} != ${expectedHex})` };
  }
  const pubRaw = Buffer.from(sigToml.public_key, 'base64');
  const sigRaw = Buffer.from(sigToml.signature, 'base64');
  if (pubRaw.length !== 32) return { ok: false, error: 'plugin.sig public_key must be 32-byte base64 Ed25519 key' };
  if (sigRaw.length !== 64) return { ok: false, error: 'plugin.sig signature must be 64-byte base64 Ed25519 signature' };
  const pubKey = createPublicKey({
    key: Buffer.concat([ED25519_SPKI_PREFIX, pubRaw]),
    format: 'der',
    type: 'spki',
  });
  const valid = cryptoVerify(null, signingPayload(Buffer.from(expectedHex, 'hex')), pubKey, sigRaw);
  if (!valid) return { ok: false, error: 'Ed25519 signature verification failed' };
  return { ok: true, key_id: sigToml.key_id, public_key: sigToml.public_key };
}

function validateDir(dir, strict = false) {
  const errors = [];
  const warnings = [];
  const abs = resolve(dir);
  if (!existsSync(abs) || !statSync(abs).isDirectory()) {
    return { ok: false, validator: 'zod', errors: [`plugin directory does not exist: ${abs}`], warnings };
  }
  const manifestPath = join(abs, 'plugin.toml');
  if (!existsSync(manifestPath)) {
    return { ok: false, validator: 'zod', errors: ['missing plugin.toml'], warnings };
  }
  const manifestSize = statSync(manifestPath).size;
  if (manifestSize > MAX_MANIFEST_BYTES) {
    errors.push(`plugin.toml exceeds ${MAX_MANIFEST_BYTES} bytes (${manifestSize})`);
  }

  let rawManifest;
  try {
    rawManifest = parseToml(readFileSync(manifestPath, 'utf8'));
  } catch (err) {
    return { ok: false, validator: 'zod', errors: [`failed to parse plugin.toml: ${err.message}`], warnings };
  }

  const isLegacyCandidate = rawManifest.manifest_version === undefined && rawManifest.api !== undefined;
  const parsed = isLegacyCandidate
    ? LegacyManifestSchema.safeParse(rawManifest)
    : ManifestV1Schema.safeParse(rawManifest);

  if (!parsed.success) {
    errors.push(...formatZodIssues(parsed.error.issues));
  }

  const manifest = parsed.success ? parsed.data : rawManifest;
  const isV1 = rawManifest.manifest_version === 1;

  if (parsed.success && isV1) {
    if ((manifest.host_permissions || []).includes('*://*/*')) {
      warnings.push('wildcard *://*/* triggers a High-risk consent warning on install');
    }
    for (const assetKey of ['icon', 'form']) {
      const val = manifest[assetKey];
      if (typeof val === 'string' && (val.includes('/') || val.endsWith('.png') || val.endsWith('.html'))) {
        const normalized = posix.normalize(val.split(sep).join('/'));
        if (normalized.startsWith('..') || normalized.startsWith('/')) {
          errors.push(`${assetKey} path "${val}" escapes plugin directory`);
        } else {
          const fullAsset = join(abs, normalized);
          if (!existsSync(fullAsset)) {
            errors.push(`${assetKey} file "${val}" is missing`);
          } else {
            const sz = statSync(fullAsset).size;
            if (assetKey === 'icon' && sz > MAX_ICON_BYTES) errors.push(`icon exceeds ${MAX_ICON_BYTES} bytes`);
            if (assetKey === 'form' && sz > MAX_PAGE_BYTES) errors.push(`form exceeds ${MAX_PAGE_BYTES} bytes`);
          }
        }
      }
    }
  }

function readVarUint(buf, state) {
  let result = 0;
  let shift = 0;
  while (state.pos < buf.length) {
    const byte = buf[state.pos++];
    result |= (byte & 0x7f) << shift;
    if ((byte & 0x80) === 0) return result >>> 0;
    shift += 7;
  }
  throw new Error('truncated LEB128 in plugin.wasm');
}

function readUtf8(buf, state) {
  const len = readVarUint(buf, state);
  const str = buf.subarray(state.pos, state.pos + len).toString('utf8');
  state.pos += len;
  return str;
}

function inspectWasmFuncSignatures(wasmBuf) {
  const state = { pos: 8 };
  const types = [];
  const funcTypeIndices = [];
  const funcExports = new Map();
  while (state.pos < wasmBuf.length) {
    const sectionId = wasmBuf[state.pos++];
    const sectionLen = readVarUint(wasmBuf, state);
    const end = state.pos + sectionLen;
    if (sectionId === 1) {
      const count = readVarUint(wasmBuf, state);
      for (let i = 0; i < count; i += 1) {
        const form = wasmBuf[state.pos++];
        if (form !== 0x60) { state.pos = end; break; }
        const pCount = readVarUint(wasmBuf, state);
        const params = [...wasmBuf.subarray(state.pos, state.pos + pCount)];
        state.pos += pCount;
        const rCount = readVarUint(wasmBuf, state);
        const results = [...wasmBuf.subarray(state.pos, state.pos + rCount)];
        state.pos += rCount;
        types.push(`${params.join(',')}->${results.join(',')}`);
      }
    } else if (sectionId === 2) {
      const count = readVarUint(wasmBuf, state);
      for (let i = 0; i < count; i += 1) {
        readUtf8(wasmBuf, state);
        readUtf8(wasmBuf, state);
        const kind = wasmBuf[state.pos++];
        if (kind === 0) funcTypeIndices.push(readVarUint(wasmBuf, state));
        else if (kind === 1) { state.pos += 1; const flags = readVarUint(wasmBuf, state); readVarUint(wasmBuf, state); if (flags & 1) readVarUint(wasmBuf, state); }
        else if (kind === 2) { const flags = readVarUint(wasmBuf, state); readVarUint(wasmBuf, state); if (flags & 1) readVarUint(wasmBuf, state); }
        else if (kind === 3) { state.pos += 2; }
        else { state.pos = end; break; }
      }
    } else if (sectionId === 3) {
      const count = readVarUint(wasmBuf, state);
      for (let i = 0; i < count; i += 1) funcTypeIndices.push(readVarUint(wasmBuf, state));
    } else if (sectionId === 7) {
      const count = readVarUint(wasmBuf, state);
      for (let i = 0; i < count; i += 1) {
        const name = readUtf8(wasmBuf, state);
        const kind = wasmBuf[state.pos++];
        const idx = readVarUint(wasmBuf, state);
        if (kind === 0 && idx < funcTypeIndices.length) {
          funcExports.set(name, types[funcTypeIndices[idx]] || '');
        }
      }
    }
    state.pos = end;
  }
  return funcExports;
}

function validateWasmContract(wasmBuf, manifest, isV1, needsWasm) {
  const issues = [];
  let mod;
  try {
    mod = new WebAssembly.Module(wasmBuf);
  } catch (err) {
    return [`invalid plugin.wasm bytecode: ${err.message}`];
  }
  const perms = new Set(manifest.permissions || []);
  const legacyPermMap = {
    changes: 'read:workspace',
    read_file: 'read:workspace',
    diff: 'read:workspace',
    selection: 'read:workspace',
    storage_get: 'storage',
    storage_set: 'storage',
    run_in_terminal: 'terminal',
    notify: isV1 ? 'ui' : 'notify',
  };
  for (const imp of WebAssembly.Module.imports(mod)) {
    if (imp.module !== 'tiny') {
      issues.push(`plugin.wasm imports "${imp.module}.${imp.name}"; only "tiny" host imports exist`);
    } else if (legacyPermMap[imp.name] && !perms.has(legacyPermMap[imp.name])) {
      issues.push(`plugin.wasm imports "tiny.${imp.name}" without "${legacyPermMap[imp.name]}" permission`);
    }
  }
  const exportsList = WebAssembly.Module.exports(mod);
  const hasMemory = exportsList.some((e) => e.name === 'memory' && e.kind === 'memory');
  if (!hasMemory) {
    issues.push('plugin.wasm must export linear "memory"');
  }
  if (!needsWasm) return issues;

  const sigs = inspectWasmFuncSignatures(wasmBuf);
  const I32 = 0x7f;
  const I64 = 0x7e;
  const sigAlloc = `${I32}->${I32}`;
  const sigView = `${I32},${I32}->${I64}`;
  const sigPair = `${I32},${I32},${I32},${I32}->${I64}`;

  if (sigs.get('tiny_alloc') !== sigAlloc) {
    issues.push('plugin.wasm must export `tiny_alloc: (i32) -> i32`');
  }
  const hasRun = sigs.get('tiny_run') === sigPair;
  const hasEvent = sigs.get('tiny_event') === sigPair;
  const hasOn = sigs.get('tiny_on') === sigPair;
  const hasView = sigs.get('tiny_view') === sigView;
  const hasAgentTool = sigs.get('tiny_agent_tool') === sigPair;

  if ((manifest.command && manifest.command.length) && !(hasRun || (isV1 && hasEvent))) {
    issues.push('plugin.wasm declares [[command]] without exporting `tiny_run` or `tiny_event` `(i32, i32, i32, i32) -> i64`');
  }
  if (((manifest.view && manifest.view.length) || (manifest.status && manifest.status.length)) && !hasView) {
    issues.push('plugin.wasm declares [[view]] or [[status]] without exporting `tiny_view: (i32, i32) -> i64`');
  }
  if ((manifest.on && manifest.on.length) && !(hasEvent || hasOn)) {
    issues.push('plugin.wasm declares [[on]] without exporting `tiny_event` or `tiny_on` `(i32, i32, i32, i32) -> i64`');
  }
  if ((manifest.agent?.tool && manifest.agent.tool.length) && !(hasAgentTool || (isV1 && hasEvent))) {
    issues.push('plugin.wasm declares [[agent.tool]] without exporting `tiny_agent_tool` or `tiny_event` `(i32, i32, i32, i32) -> i64`');
  }
  return issues;
}

  const wasmPath = join(abs, 'plugin.wasm');
  const needsWasm = Boolean(
    (manifest.command && manifest.command.length) ||
    (manifest.view && manifest.view.length) ||
    (manifest.status && manifest.status.length) ||
    (manifest.on && manifest.on.length) ||
    (manifest.agent?.tool && manifest.agent.tool.length),
  );
  if (existsSync(wasmPath)) {
    const sz = statSync(wasmPath).size;
    if (sz > MAX_WASM_BYTES) {
      errors.push(`plugin.wasm exceeds ${MAX_WASM_BYTES} bytes`);
    } else if (parsed.success) {
      errors.push(...validateWasmContract(readFileSync(wasmPath), manifest, isV1, needsWasm));
    }
  } else if (needsWasm) {
    const msg = 'plugin declares runtime contributions but plugin.wasm is not built yet';
    if (strict) errors.push(msg);
    else warnings.push(msg);
  }

  const { hex, entries, symlinks } = computePackageDigest(abs);
  if (symlinks.length > 0) {
    errors.push(`package contains symlinks (${symlinks.join(', ')}); copy files inside package instead`);
  }

  const sigPath = join(abs, 'plugin.sig');
  let signature = { present: false };
  if (existsSync(sigPath)) {
    const ver = verifySigFile(sigPath, hex);
    signature = { present: true, ...ver };
    if (!ver.ok) errors.push(ver.error);
  } else if (strict) {
    errors.push('missing plugin.sig (required under --strict)');
  }

  return {
    ok: errors.length === 0,
    validator: 'zod',
    id: manifest.id || manifest.name || basename(abs),
    manifest_version: isV1 ? 1 : `legacy-api-${rawManifest.api}`,
    package_sha256: hex,
    files: entries.map((e) => ({ path: e.rel, bytes: e.size })),
    signature,
    errors,
    warnings,
  };
}

function validateViewFile(flags) {
  const file = flags.file ? resolve(String(flags.file)) : null;
  if (!file || !existsSync(file)) out(2, { ok: false, error: 'validate-view requires existing --file <view.json>' });
  const json = JSON.parse(readFileSync(file, 'utf8'));
  const parsed = z.array(ViewNodeSchema).safeParse(json);
  if (!parsed.success) {
    out(2, { ok: false, validator: 'zod', errors: formatZodIssues(parsed.error.issues) });
  }
  out(0, { ok: true, validator: 'zod', count: parsed.data.length });
}

function validateIndexFile(flags) {
  const file = flags.file ? resolve(String(flags.file)) : null;
  if (!file || !existsSync(file)) out(2, { ok: false, error: 'validate-index requires existing --file <index.toml>' });
  const raw = parseToml(readFileSync(file, 'utf8'));
  const parsed = RegistryIndexSchema.safeParse(raw);
  if (!parsed.success) {
    out(2, { ok: false, validator: 'zod', errors: formatZodIssues(parsed.error.issues) });
  }
  out(0, { ok: true, validator: 'zod', plugins: parsed.data.plugin.length });
}

function emitSchema(flags) {
  const schema = manifestJsonSchema();
  if (flags.out) {
    const target = resolve(String(flags.out));
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, `${JSON.stringify(schema, null, 2)}\n`, 'utf8');
    out(0, { ok: true, out: target });
  }
  out(0, { ok: true, schema });
}

function scaffold(flags) {
  const dir = flags.dir ? resolve(String(flags.dir)) : null;
  const id = flags.id ? String(flags.id) : null;
  if (!dir || !id) out(2, { ok: false, error: 'init requires --dir <path> and --id <plugin-id>' });
  if (!ID_REGEX.test(id)) out(2, { ok: false, error: `invalid --id "${id}" (expected ^[a-z0-9][a-z0-9_-]{0,63}$)` });
  const template = String(flags.template || 'panel');
  if (!['full', 'panel', 'agent', 'net', 'data', 'legacy-v4'].includes(template)) {
    out(2, { ok: false, error: `unknown --template "${template}"` });
  }
  const title = flags.name ? String(flags.name) : id.split(/[-_]/).map((w) => w[0].toUpperCase() + w.slice(1)).join(' ');
  const crateName = `plugin_${id.replace(/-/g, '_')}`;
  mkdirSync(dir, { recursive: true });
  const created = [];
  const write = (rel, text) => {
    const full = join(dir, rel);
    mkdirSync(dirname(full), { recursive: true });
    writeFileSync(full, text, 'utf8');
    created.push(rel);
  };

  if (template === 'legacy-v4') {
    write(
      'plugin.toml',
      `name = "${id}"\napi = 4\npermissions = ["notify"]\n\n[[command]]\nid = "${id}.run"\ntitle = "${title}: Run"\n\n[[view]]\nid = "${id}.panel"\ntitle = "${title}"\nplacement = "right"\n\n[[on]]\nevent = "notification"\n`,
    );
    write(
      'Cargo.toml',
      `[package]\nname = "${crateName}"\nversion = "0.1.0"\nedition = "2024"\n\n[lib]\ncrate-type = ["cdylib"]\n\n[profile.release]\nopt-level = "s"\nlto = true\nstrip = true\npanic = "abort"\n`,
    );
    write(
      'src/lib.rs',
      `#[link(wasm_import_module = "tiny")]\nunsafe extern "C" {\n    fn notify(ptr: *const u8, len: usize) -> i64;\n}\n\nthread_local! {\n    /// The reply of the latest export call: valid until the next call, which replaces it.\n    static REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };\n}\n\n/// Packs \`text\` for the host as \`(ptr << 32) | len\`; the host copies it right after the call.\nfn give(text: String) -> i64 {\n    REPLY.with_borrow_mut(|reply| {\n        *reply = text.into_bytes();\n        ((reply.as_ptr() as i64) << 32) | reply.len() as i64\n    })\n}\n\n/// Takes back (and frees) a buffer the host filled through \`tiny_alloc\`.\nunsafe fn take(ptr: i32, len: i32) -> String {\n    let raw = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);\n    let bytes = unsafe { Box::from_raw(raw) }.into_vec();\n    String::from_utf8(bytes).unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())\n}\n\n/// A zeroed input buffer of exactly \`len\` bytes; the export that receives it frees it via \`take\`.\n#[unsafe(no_mangle)]\npub extern "C" fn tiny_alloc(len: i32) -> i32 {\n    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32\n}\n\n#[unsafe(no_mangle)]\npub unsafe extern "C" fn tiny_run(cmd: i32, cmd_len: i32, ctx: i32, ctx_len: i32) -> i64 {\n    let (_command, _context) = unsafe { (take(cmd, cmd_len), take(ctx, ctx_len)) };\n    let msg = r#"{"key":"status","title":"${title}","body":"Action executed.","level":"info"}"#;\n    let _ = unsafe { notify(msg.as_ptr(), msg.len()) };\n    give("${title} finished".to_owned())\n}\n\n#[unsafe(no_mangle)]\npub unsafe extern "C" fn tiny_view(id: i32, id_len: i32) -> i64 {\n    let _id = unsafe { take(id, id_len) };\n    give("row\\tRun ${title}\\tclick to trigger\\tcommand:${id}.run\\n".to_owned())\n}\n\n#[unsafe(no_mangle)]\npub unsafe extern "C" fn tiny_on(ev: i32, ev_len: i32, ctx: i32, ctx_len: i32) -> i64 {\n    let (_event, _context) = unsafe { (take(ev, ev_len), take(ctx, ctx_len)) };\n    give(String::new())\n}\n`,
    );
    out(0, { ok: true, id, template, dir, created });
  }

  const defaultPerms = {
    data: [],
    panel: ['read:workspace', 'storage', 'ui', 'events'],
    net: ['read:workspace', 'storage', 'ui', 'net:http'],
    agent: ['read:workspace', 'storage', 'ui', 'agent'],
    full: ['read:workspace', 'write:editor', 'diagnostics', 'storage', 'ui', 'events', 'agent', 'net:http'],
  }[template];

  const perms = flags.permissions
    ? String(flags.permissions).split(',').map((s) => s.trim()).filter(Boolean)
    : defaultPerms;
  const hosts = flags.hosts
    ? String(flags.hosts).split(',').map((s) => s.trim()).filter(Boolean)
    : perms.includes('net:http')
      ? ['https://api.github.com/*']
      : [];

  const hasForm = template === 'full' || template === 'panel' || template === 'net';
  const hasAgent = perms.includes('agent');
  const hasWasm = template !== 'data';

  let toml = `manifest_version = 1\nid = "${id}"\nname = "${title}"\nversion = "0.1.0"\ndescription = "${title} plugin for tinyeditor."\nauthor = "Publisher"\nhomepage = "https://github.com/bgauryy/tiny-editor"\nicon = "🔌"\n`;
  if (hasForm) toml += `form = "pages/settings.html"\n`;
  toml += `permissions = [${perms.map((p) => `"${p}"`).join(', ')}]\n`;
  if (hosts.length > 0) {
    toml += `host_permissions = [${hosts.map((h) => `"${h}"`).join(', ')}]\n`;
  }

  if (template === 'data') {
    toml += `\n[[language]]\nextensions = ["${id.slice(0, 8)}"]\nline_comments = ["#"]\nquotes = ['"']\nkeywords = ["rule", "let", "return"]\n`;
  } else {
    toml += `\n[[trigger]]\nkind = "startup"\n\n[[command]]\nid = "run"\ntitle = "${title}: Run"\n\n[[keybinding]]\ncommand = "run"\nkey = "Cmd/Ctrl+Alt+P"\nwhen = "editor"\n\n[[view]]\nid = "main"\ntitle = "${title}"\nicon = "🔌"\nplacement = "right"\n\n[[status]]\nid = "badge"\nalign = "right"\npriority = 20\ntooltip = "${title}"\nclick = { kind = "menu", menu = "footer" }\n\n[[menu]]\nwhere = "status"\ntarget = "footer"\ncommand = "run"\n`;
    if (perms.includes('events')) {
      toml += `\n[[on]]\nevent = "file:saved"\n`;
    }
    if (hasAgent) {
      toml += `\n[[agent.tool]]\nname = "inspect"\ndescription = "Inspect ${title} state for the active workspace."\nread_only = true\ninput_schema = { type = "object", additionalProperties = false }\n`;
    }
  }
  write('plugin.toml', toml);

  if (hasForm) {
    write(
      'pages/settings.html',
      `<!doctype html>\n<html lang="en">\n<meta charset="utf-8">\n<title>${title} Settings</title>\n<style>\n  body { font: 13px system-ui, sans-serif; margin: 20px; color: #e6edf3; background: #0d1117; }\n  label { display: block; margin-bottom: 12px; }\n  input { width: 100%; padding: 6px 8px; margin-top: 4px; background: #161b22; color: inherit; border: 1px solid #30363d; border-radius: 4px; }\n  button { padding: 6px 14px; background: #238636; color: #fff; border: 0; border-radius: 4px; cursor: pointer; }\n</style>\n<form action="tinyplugin://submit" method="get">\n  <h3>${title} Settings</h3>\n  <label>Endpoint or Token Label\n    <input name="label" value="default" required>\n  </label>\n  <button type="submit">Save</button>\n</form>\n</html>\n`,
    );
  }

  if (hasAgent) {
    write(
      'skills/SKILL.md',
      `---\nname: ${id}\ndescription: "Workspace helper exposed by the ${title} tinyeditor plugin."\n---\n\n# ${title}\n\nCall \`plugin__${id.replace(/-/g, '_')}__inspect\` via \`tinyeditor --mcp\` to query live plugin state.\n`,
    );
  }

  if (hasWasm) {
    write(
      'Cargo.toml',
      `[package]\nname = "${crateName}"\nversion = "0.1.0"\nedition = "2024"\n\n[lib]\ncrate-type = ["cdylib"]\n\n[profile.release]\nopt-level = "s"\nlto = true\nstrip = true\npanic = "abort"\n`,
    );
    write(
      'src/lib.rs',
      `#[link(wasm_import_module = "tiny")]\nunsafe extern "C" {\n    fn call(op_ptr: *const u8, op_len: usize, json_ptr: *const u8, json_len: usize) -> i64;\n}\n\nthread_local! {\n    /// The reply of the latest export call: valid until the next call, which replaces it.\n    static REPLY: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };\n}\n\n/// Packs \`text\` for the host as \`(ptr << 32) | len\`; the host copies it right after the call.\nfn give(text: String) -> i64 {\n    REPLY.with_borrow_mut(|reply| {\n        *reply = text.into_bytes();\n        ((reply.as_ptr() as i64) << 32) | reply.len() as i64\n    })\n}\n\n/// Takes back (and frees) a buffer the host filled through \`tiny_alloc\`.\nunsafe fn take(ptr: i32, len: i32) -> String {\n    let raw = std::ptr::slice_from_raw_parts_mut(ptr as usize as *mut u8, len.max(0) as usize);\n    let bytes = unsafe { Box::from_raw(raw) }.into_vec();\n    String::from_utf8(bytes).unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())\n}\n\npub fn host_call(op: &str, req_json: &str) -> String {\n    let packed = unsafe { call(op.as_ptr(), op.len(), req_json.as_ptr(), req_json.len()) };\n    if packed == -1 {\n        return String::from(r#"{"ok":false,"error":{"code":"host_error","message":"host call failed"}}"#);\n    }\n    if packed == 0 {\n        return String::new();\n    }\n    let ptr = (packed >> 32) as i32;\n    let len = (packed & 0xffff_ffff) as i32;\n    unsafe { take(ptr, len) }\n}\n\n/// A zeroed input buffer of exactly \`len\` bytes; the export that receives it frees it via \`take\`.\n#[unsafe(no_mangle)]\npub extern "C" fn tiny_alloc(len: i32) -> i32 {\n    Box::into_raw(vec![0u8; len.max(0) as usize].into_boxed_slice()).cast::<u8>() as i32\n}\n\n#[unsafe(no_mangle)]\npub unsafe extern "C" fn tiny_view(id_ptr: i32, id_len: i32) -> i64 {\n    let view_id = unsafe { take(id_ptr, id_len) };\n    if view_id == "badge" {\n        return give("🔌 Ready".to_owned());\n    }\n    give(r#"[{"kind":"heading","text":"${title}"},{"kind":"button","id":"run","label":"Run Action","primary":true}]"#.to_owned())\n}\n\n#[unsafe(no_mangle)]\npub unsafe extern "C" fn tiny_event(kind_ptr: i32, kind_len: i32, json_ptr: i32, json_len: i32) -> i64 {\n    let (kind, _payload) = unsafe { (take(kind_ptr, kind_len), take(json_ptr, json_len)) };\n    if kind == "agent:tool" {\n        return give(r#"{"ok":true,"plugin":"${id}","status":"ready"}"#.to_owned());\n    }\n    if kind == "command:run" || kind == "ui:view-action" {\n        let _ = host_call("ui.notify", r#"{"key":"run","title":"${title}","body":"Executed.","level":"info"}"#);\n    }\n    give(r#"{"ok":true}"#.to_owned())\n}\n`,
    );
  }

  const check = validateDir(dir, false);
  if (!check.ok) out(1, { ok: false, error: `scaffold failed Zod check: ${check.errors.join('; ')}` });
  out(0, { ok: true, validator: 'zod', id, template, dir, created });
}

function keygen(flags) {
  const outDir = flags['out-dir'] ? resolve(String(flags['out-dir'])) : null;
  if (!outDir) out(2, { ok: false, error: 'keygen requires --out-dir <path>' });
  const keyId = String(flags['key-id'] || 'publisher');
  if (!ID_REGEX.test(keyId)) out(2, { ok: false, error: `invalid --key-id "${keyId}"` });
  mkdirSync(outDir, { recursive: true });

  const keyFile = join(outDir, `${keyId}.key`);
  const pubFile = join(outDir, `${keyId}.pub`);
  if (!flags.force && (existsSync(keyFile) || existsSync(pubFile))) {
    out(2, {
      ok: false,
      error: `keypair "${keyId}" already exists in ${outDir} (pass --force to rotate and overwrite publisher identity)`,
    });
  }

  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const spki = publicKey.export({ format: 'der', type: 'spki' });
  const pkcs8 = privateKey.export({ format: 'der', type: 'pkcs8' });
  const pubRaw = spki.subarray(spki.length - 32);
  const seedRaw = pkcs8.subarray(pkcs8.length - 32);

  writeFileSync(keyFile, `${seedRaw.toString('base64')}\n`, { mode: 0o600 });
  chmodSync(keyFile, 0o600);
  writeFileSync(pubFile, `${pubRaw.toString('base64')}\n`, 'utf8');

  const fingerprint = createHash('sha256').update(pubRaw).digest('hex').slice(0, 16);
  out(0, {
    ok: true,
    key_id: keyId,
    public_key: pubRaw.toString('base64'),
    fingerprint,
    public_key_file: pubFile,
    private_key_file: keyFile,
  });
}

function signDir(flags) {
  const dir = flags.dir ? resolve(String(flags.dir)) : null;
  const keyPath = flags.key ? resolve(String(flags.key)) : null;
  if (!dir || !keyPath) out(2, { ok: false, error: 'sign requires --dir <path> and --key <private-key-file>' });
  if (!existsSync(keyPath)) out(2, { ok: false, error: `private key file not found: ${keyPath}` });

  const seedRaw = Buffer.from(readFileSync(keyPath, 'utf8').trim(), 'base64');
  if (seedRaw.length !== 32) out(2, { ok: false, error: 'private key must be 32-byte base64 Ed25519 seed' });

  const privKey = createPrivateKey({
    key: Buffer.concat([ED25519_PKCS8_PREFIX, seedRaw]),
    format: 'der',
    type: 'pkcs8',
  });
  const spki = createPublicKey(privKey).export({ format: 'der', type: 'spki' });
  const pubRaw = spki.subarray(spki.length - 32);
  const fingerprint = createHash('sha256').update(pubRaw).digest('hex').slice(0, 16);
  const keyId = String(flags['key-id'] || `author:${fingerprint}`);

  const { digest, hex, symlinks } = computePackageDigest(dir);
  if (symlinks.length > 0) {
    out(2, { ok: false, error: `refusing to sign directory with symlinks: ${symlinks.join(', ')}` });
  }
  const sig = cryptoSign(null, signingPayload(digest), privKey);
  const sigToml = `sig_version = 1\nkey_id = "${keyId}"\npublic_key = "${pubRaw.toString('base64')}"\npackage_sha256 = "${hex}"\nsignature = "${sig.toString('base64')}"\n`;
  const sigPath = join(dir, 'plugin.sig');
  writeFileSync(sigPath, sigToml, 'utf8');

  const check = verifySigFile(sigPath, hex);
  if (!check.ok) out(1, { ok: false, error: check.error });
  out(0, {
    ok: true,
    dir,
    sig_file: sigPath,
    key_id: keyId,
    public_key: pubRaw.toString('base64'),
    package_sha256: hex,
  });
}

function writeTarHeader(relPath, size) {
  const buf = Buffer.alloc(512, 0);
  const nameBytes = Buffer.from(relPath, 'utf8');
  if (nameBytes.length > 100) throw new Error(`archive path exceeds 100 bytes: ${relPath}`);
  nameBytes.copy(buf, 0);
  Buffer.from('0000644\0', 'ascii').copy(buf, 100);
  Buffer.from('0000000\0', 'ascii').copy(buf, 108);
  Buffer.from('0000000\0', 'ascii').copy(buf, 116);
  Buffer.from(`${size.toString(8).padStart(11, '0')}\0`, 'ascii').copy(buf, 124);
  Buffer.from('00000000000\0', 'ascii').copy(buf, 136);
  buf.fill(0x20, 148, 156);
  buf[156] = '0'.charCodeAt(0);
  Buffer.from('ustar\0', 'ascii').copy(buf, 257);
  Buffer.from('00', 'ascii').copy(buf, 263);
  let sum = 0;
  for (let i = 0; i < 512; i += 1) sum += buf[i];
  Buffer.from(`${sum.toString(8).padStart(6, '0')}\0 `, 'ascii').copy(buf, 148);
  return buf;
}

function packDir(flags) {
  const dir = flags.dir ? resolve(String(flags.dir)) : null;
  const outFile = flags.out ? resolve(String(flags.out)) : null;
  if (!dir || !outFile) out(2, { ok: false, error: 'pack requires --dir <path> and --out <file.tinyplugin>' });
  const allowUnsigned = Boolean(flags['allow-unsigned']);
  const report = validateDir(dir, false);
  if (!report.ok) out(2, report);
  if (!allowUnsigned && !report.signature.present) {
    out(2, { ok: false, error: 'plugin.sig is required for pack (run sign first or pass --allow-unsigned)' });
  }

  const { entries } = collectPackageFiles(dir);
  const sigPath = join(dir, 'plugin.sig');
  const packedEntries = [...entries];
  if (existsSync(sigPath)) {
    packedEntries.push({ rel: 'plugin.sig', full: sigPath, size: statSync(sigPath).size });
    packedEntries.sort((a, b) => Buffer.compare(Buffer.from(a.rel, 'utf8'), Buffer.from(b.rel, 'utf8')));
  }

  const chunks = [];
  for (const item of packedEntries) {
    const data = readFileSync(item.full);
    chunks.push(writeTarHeader(item.rel, data.length));
    chunks.push(data);
    const rem = data.length % 512;
    if (rem !== 0) chunks.push(Buffer.alloc(512 - rem, 0));
  }
  chunks.push(Buffer.alloc(1024, 0));
  const gz = gzipSync(Buffer.concat(chunks), { level: 9, mtime: 0 });
  mkdirSync(dirname(outFile), { recursive: true });
  writeFileSync(outFile, gz);
  const archiveSha256 = createHash('sha256').update(gz).digest('hex');

  out(0, {
    ok: true,
    validator: 'zod',
    id: report.id,
    archive: outFile,
    bytes: gz.length,
    archive_sha256: archiveSha256,
    package_sha256: report.package_sha256,
    signed: report.signature.present,
    registry_url_hint: `https://github.com/bgauryy/tiny-editor/plugins/${report.id}`,
  });
}

try {
  const { sub, flags } = parseArgs(process.argv.slice(2));
  if (!sub || flags.help) {
    const text = sub && SUB_HELP[sub] ? `${SUB_HELP[sub]}\n\n${ROOT_HELP}` : ROOT_HELP;
    process.stdout.write(text);
    process.exit(0);
  }
  if (sub === 'init') scaffold(flags);
  else if (sub === 'validate') {
    if (!flags.dir) out(2, { ok: false, error: 'validate requires --dir <path>' });
    const res = validateDir(String(flags.dir), Boolean(flags.strict));
    out(res.ok ? 0 : 2, res);
  } else if (sub === 'validate-view') validateViewFile(flags);
  else if (sub === 'validate-index') validateIndexFile(flags);
  else if (sub === 'schema') emitSchema(flags);
  else if (sub === 'keygen') keygen(flags);
  else if (sub === 'sign') signDir(flags);
  else if (sub === 'pack') packDir(flags);
  else out(2, { ok: false, error: `unknown subcommand "${sub}" (run with --help)` });
} catch (err) {
  out(1, { ok: false, error: err instanceof Error ? err.message : String(err) });
}
