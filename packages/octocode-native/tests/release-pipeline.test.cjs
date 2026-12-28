'use strict';

const assert = require('node:assert/strict');
const { test } = require('node:test');
const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = require('node:fs');
const path = require('node:path');
const { tmpdir } = require('node:os');
const { platformPackageName } = require('../bin/platform.cjs');
const { identityChecks, maxGlibc, readHeader } = require('../scripts/binary-identity.cjs');
const { DEBUG_BUILD_MARKER } = require('../scripts/stage-binary.cjs');

/** A minimal ELF64 executable: one PT_INTERP and one `.gnu.version_r` need on libc.so.6. */
function elf({ machine = 62, interpreter = '/lib64/ld-linux-x86-64.so.2', needs = [] } = {}) {
  const names = ['libc.so.6', ...needs];
  const strtab = Buffer.from(`\0${names.join('\0')}\0`, 'latin1');
  const nameOffset = name => strtab.indexOf(Buffer.from(`\0${name}\0`, 'latin1')) + 1;
  const interp = interpreter ? Buffer.from(`${interpreter}\0`, 'latin1') : Buffer.alloc(0);
  const verneed = Buffer.alloc(needs.length ? 16 * (1 + needs.length) : 0);
  if (needs.length) {
    verneed.writeUInt16LE(1, 0);
    verneed.writeUInt16LE(needs.length, 2);
    verneed.writeUInt32LE(nameOffset('libc.so.6'), 4);
    verneed.writeUInt32LE(16, 8);
    needs.forEach((need, i) => {
      verneed.writeUInt32LE(nameOffset(need), 16 + i * 16 + 8);
      verneed.writeUInt32LE(i + 1 < needs.length ? 16 : 0, 16 + i * 16 + 12);
    });
  }
  const interpAt = 64 + 56;
  const strtabAt = interpAt + interp.length;
  const verneedAt = strtabAt + strtab.length;
  const sectionsAt = verneedAt + verneed.length;
  const header = Buffer.alloc(64 + 56);
  header.write('\x7fELF', 0, 'latin1');
  header[4] = 2;
  header[5] = 1;
  header.writeUInt16LE(machine, 18);
  header.writeBigUInt64LE(64n, 32);
  header.writeBigUInt64LE(BigInt(sectionsAt), 40);
  header.writeUInt16LE(56, 54);
  header.writeUInt16LE(interpreter ? 1 : 0, 56);
  header.writeUInt16LE(64, 58);
  header.writeUInt16LE(3, 60);
  header.writeUInt32LE(3, 64);
  header.writeBigUInt64LE(BigInt(interpAt), 64 + 8);
  header.writeBigUInt64LE(BigInt(interp.length), 64 + 32);
  const sections = Buffer.alloc(3 * 64);
  sections.writeUInt32LE(3, 64 + 4);
  sections.writeBigUInt64LE(BigInt(strtabAt), 64 + 24);
  sections.writeUInt32LE(needs.length ? 0x6ffffffe : 0, 128 + 4);
  sections.writeBigUInt64LE(BigInt(verneedAt), 128 + 24);
  sections.writeUInt32LE(1, 128 + 40);
  sections.writeUInt32LE(needs.length ? 1 : 0, 128 + 44);
  return Buffer.concat([header, interp, strtab, verneed, sections]);
}

test('readHeader reads Mach-O, PE and ELF CPUs, the ELF interpreter and version needs', () => {
  const macho = Buffer.alloc(32);
  macho.writeUInt32LE(0xfeedfacf, 0);
  macho.writeUInt32LE(0x0100000c, 4);
  assert.deepEqual(readHeader(macho), { format: 'mach-o', arch: 'arm64' });
  const pe = Buffer.alloc(256);
  pe.write('MZ', 0, 'latin1');
  pe.writeUInt32LE(128, 0x3c);
  pe.write('PE\0\0', 128, 'latin1');
  pe.writeUInt16LE(0x8664, 132);
  assert.deepEqual(readHeader(pe), { format: 'pe', arch: 'x64' });
  assert.deepEqual(readHeader(elf({ machine: 183, interpreter: '/lib/ld-linux-aarch64.so.1', needs: ['GLIBC_2.17', 'GLIBC_2.28'] })), {
    format: 'elf', arch: 'arm64', interpreter: '/lib/ld-linux-aarch64.so.1', versionNeeds: ['GLIBC_2.17', 'GLIBC_2.28'],
  });
  assert.deepEqual(readHeader(elf({ interpreter: null })), { format: 'elf', arch: 'x64', interpreter: null, versionNeeds: [] });
  assert.equal(readHeader(Buffer.from('#!/bin/sh\n')).format, 'unknown');
});

test('maxGlibc compares versions numerically and ignores other names', () => {
  assert.equal(maxGlibc(['GLIBC_2.9', 'GLIBC_2.28', 'GLIBC_2.3.4', 'GLIBC_PRIVATE', 'GCC_3.0']), '2.28');
  assert.equal(maxGlibc(['GCC_3.0']), null);
});

// Both generated JSON documents carry the contract fingerprint. The version
// command can also embed the raw digest, which is not another document.
function embedded(version, fingerprint) {
  return Buffer.from(`${version} ${fingerprint} ${JSON.stringify({ fingerprint, instructions: {} })} ${JSON.stringify({ tools: [], fingerprint })}`);
}

test('identityChecks hold a gnu binary to the glibc floor and the embedded identity', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'octocode-identity-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name: platformPackageName('linux-x64-gnu'), version: '9.8.7' }));
  const stamp = embedded('9.8.7', 'fingerprint-abc');
  const failing = () => identityChecks(dir, 'fingerprint-abc').filter(check => !check.ok).map(check => check.name);

  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ needs: ['GLIBC_2.17', 'GLIBC_2.28'] }), stamp]), { mode: 0o755 });
  assert.deepEqual(failing(), []);
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ needs: ['GLIBC_2.28'] }), stamp, stamp]));
  assert.deepEqual(failing(), ['embeddedFingerprint']);
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ needs: ['GLIBC_2.28', 'GLIBC_2.34'] }), stamp]));
  assert.deepEqual(failing(), ['libc']);
  writeFileSync(path.join(dir, 'octocode-mcp'), elf({ machine: 183, needs: ['GLIBC_2.17'] }));
  assert.deepEqual(failing(), ['arch', 'embeddedVersion', 'embeddedFingerprint']);
  rmSync(path.join(dir, 'octocode-mcp'));
  assert.deepEqual(failing(), ['binary']);
});

test('identityChecks accept a static musl binary and reject a glibc one', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'octocode-identity-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name: platformPackageName('linux-x64-musl'), version: '1.0.0' }));
  const stamp = embedded('1.0.0', 'fp');
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ interpreter: null }), stamp]), { mode: 0o755 });
  assert.ok(identityChecks(dir, 'fp').every(check => check.ok));
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ needs: ['GLIBC_2.17'] }), stamp]));
  assert.equal(identityChecks(dir, 'fp').find(check => check.name === 'libc').ok, false);
});

test('identityChecks refuse a debug build that carries the right version and fingerprint', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'octocode-identity-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name: platformPackageName('linux-x64-musl'), version: '1.0.0' }));
  const failing = () => identityChecks(dir, 'fp').filter(check => !check.ok).map(check => check.name);
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ interpreter: null }), embedded('1.0.0', 'fp'), Buffer.from(DEBUG_BUILD_MARKER)]), { mode: 0o755 });
  assert.deepEqual(failing(), ['releaseProfile']);
  writeFileSync(path.join(dir, 'octocode-mcp'), Buffer.concat([elf({ interpreter: null }), embedded('1.0.0', 'fp')]), { mode: 0o755 });
  assert.deepEqual(failing(), []);
});

test('a launcher packs only when its bin is the Node stub and out/ holds no half-written bin', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'pack-launcher-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, 'out'));
  const bin = 'out/octocode-mcp';
  const file = path.join(dir, bin);
  const { launcherBinProblems } = require('../scripts/pack-release.cjs');

  writeFileSync(file, '#!/usr/bin/env node\nvoid import("../dist/index.js");\n');
  assert.deepEqual(launcherBinProblems(dir, [bin]), []);

  // A native binary is not valid UTF-8 text; the check reads its first bytes only.
  writeFileSync(file, Buffer.concat([Buffer.from([0xcf, 0xfa, 0xed, 0xfe, 0xff]), Buffer.alloc(1 << 20)]));
  assert.deepEqual(launcherBinProblems(dir, [bin]), [`${bin} is not the Node bin; rebuild it`]);

  // A crash between link and rename of the install step leaves `.octocode.<pid>.tmp` beside the bin.
  writeFileSync(file, '#!/usr/bin/env node\n');
  writeFileSync(path.join(dir, 'out', '.octocode.4242.tmp'), 'x');
  assert.deepEqual(launcherBinProblems(dir, [bin]), ['out/.octocode.4242.tmp is a leftover of an interrupted install; remove it']);
});
