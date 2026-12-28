// SHA-256 over UTF-8, shared by Node and the offline browser worker. On Node >=22.3, uses native OpenSSL crypto via
// `process.getBuiltinModule('node:crypto')` with zero static `node:crypto` imports (so browser bundles have zero
// externals and fall back seamlessly to the pure-JS implementation).
const K = [
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
  0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
  0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
  0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
  0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
  0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
  0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
  0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
  0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
const rotate = (n: number, count: number) =>
  (n >>> count) | (n << (32 - count));

export function sha256Js(text: string): string {
  const input = new TextEncoder().encode(text);
  const bytes = new Uint8Array(Math.ceil((input.length + 9) / 64) * 64);
  bytes.set(input);
  bytes[input.length] = 0x80;
  const view = new DataView(bytes.buffer);
  view.setUint32(bytes.length - 8, Math.floor(input.length / 0x20000000));
  view.setUint32(bytes.length - 4, (input.length * 8) >>> 0);
  const state = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
    0x1f83d9ab, 0x5be0cd19,
  ]);
  const words = new Uint32Array(64);
  for (let block = 0; block < bytes.length; block += 64) {
    for (let i = 0; i < 16; i++) words[i] = view.getUint32(block + i * 4);
    for (let i = 16; i < 64; i++) {
      const a = words[i - 15],
        b = words[i - 2];
      const s0 = rotate(a, 7) ^ rotate(a, 18) ^ (a >>> 3);
      const s1 = rotate(b, 17) ^ rotate(b, 19) ^ (b >>> 10);
      words[i] = (words[i - 16] + s0 + words[i - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, h] = state;
    for (let i = 0; i < 64; i++) {
      const s1 = rotate(e, 6) ^ rotate(e, 11) ^ rotate(e, 25);
      const t1 = (h + s1 + ((e & f) ^ (~e & g)) + K[i] + words[i]) >>> 0;
      const s0 = rotate(a, 2) ^ rotate(a, 13) ^ rotate(a, 22);
      const t2 = (s0 + ((a & b) ^ (a & c) ^ (b & c))) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + t1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (t1 + t2) >>> 0;
    }
    [a, b, c, d, e, f, g, h].forEach((n, i) => {
      state[i] = (state[i] + n) >>> 0;
    });
  }
  return [...state].map(n => n.toString(16).padStart(8, '0')).join('');
}

interface NodeHashLike {
  update(data: string, encoding: 'utf8'): { digest(encoding: 'hex'): string };
}

interface NodeProcessLike {
  versions?: { node?: string };
  getBuiltinModule?: (id: string) =>
    | {
        createHash?: (algorithm: string) => NodeHashLike;
      }
    | undefined;
}

let cachedCreateHash: ((algorithm: string) => NodeHashLike) | null | undefined;

function getNodeCreateHash(): ((algorithm: string) => NodeHashLike) | null {
  if (cachedCreateHash !== undefined) return cachedCreateHash;
  const proc = (globalThis as { process?: NodeProcessLike }).process;
  if (proc && Boolean(proc.versions?.node)) {
    const createHash = proc.getBuiltinModule?.('node:crypto')?.createHash;
    if (typeof createHash === 'function') {
      cachedCreateHash = createHash;
      return cachedCreateHash;
    }
  }
  cachedCreateHash = null;
  return null;
}

export function sha256(text: string): string {
  const createHash = getNodeCreateHash();
  if (createHash)
    return createHash('sha256').update(text, 'utf8').digest('hex');
  return sha256Js(text);
}

interface MemoizedGraphEntry {
  keys: string;
  values: unknown[];
  lengths: number[];
  firsts: unknown[];
  lasts: unknown[];
  digest: string;
}

const graphDigests = new WeakMap<object, MemoizedGraphEntry>();

function snapshotMatches(graph: object, entry: MemoizedGraphEntry): boolean {
  const keys = Object.keys(graph);
  if (keys.join('\0') !== entry.keys) return false;
  const rec = graph as Record<string, unknown>;
  for (let i = 0; i < keys.length; i++) {
    const val = rec[keys[i]];
    if (!Object.is(val, entry.values[i])) return false;
    if (Array.isArray(val)) {
      if (val.length !== entry.lengths[i]) return false;
      if (!Object.is(val[0], entry.firsts[i])) return false;
      if (!Object.is(val[val.length - 1], entry.lasts[i])) return false;
    }
  }
  return true;
}

function captureSnapshot(graph: object, digest: string): MemoizedGraphEntry {
  const keys = Object.keys(graph);
  const rec = graph as Record<string, unknown>;
  const values: unknown[] = [];
  const lengths: number[] = [];
  const firsts: unknown[] = [];
  const lasts: unknown[] = [];
  for (let i = 0; i < keys.length; i++) {
    const val = rec[keys[i]];
    values.push(val);
    if (Array.isArray(val)) {
      lengths.push(val.length);
      firsts.push(val[0]);
      lasts.push(val[val.length - 1]);
    } else {
      lengths.push(-1);
      firsts.push(undefined);
      lasts.push(undefined);
    }
  }
  return { keys: keys.join('\0'), values, lengths, firsts, lasts, digest };
}

/**
 * Computes and caches the SHA-256 digest of a `QueryData` / `GraphDiff` object in a `WeakMap` so repeated
 * continuations over the same graph object run in O(1), while invalidating on top-level property or array mutations.
 */
export function memoizedGraphDigest(
  graph: object,
  serialize: () => string = () => JSON.stringify(graph)
): string {
  const hit = graphDigests.get(graph);
  if (hit && snapshotMatches(graph, hit)) return hit.digest;
  const digest = sha256(serialize());
  graphDigests.set(graph, captureSnapshot(graph, digest));
  return digest;
}
