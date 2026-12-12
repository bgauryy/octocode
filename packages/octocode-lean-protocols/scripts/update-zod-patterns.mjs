// Run with Node >=24 after upgrading the Zod dev dependency. Rust has no Zod runtime.
import { writeFileSync } from 'node:fs';
import { zodBuiltinPatterns } from '../src/zod4.ts';

writeFileSync(
  new URL('../rust/src/zod-patterns.json', import.meta.url),
  `${JSON.stringify(Object.fromEntries(zodBuiltinPatterns()), null, 2)}\n`,
);
