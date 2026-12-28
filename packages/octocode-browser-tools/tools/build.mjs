import { build } from 'esbuild';
import {
  readFileSync,
  writeFileSync,
  mkdirSync,
  existsSync,
  readdirSync,
  rmSync,
} from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { pathToFileURL } from 'node:url';
const root = join(import.meta.dirname, '..');
const config = join(root, '../octocode-config/dist/index.js');
if (!existsSync(config))
  throw Error('Build @octocodeai/config before the Chrome package');
const walk = dir =>
  readdirSync(dir, { withFileTypes: true }).flatMap(row =>
    row.isDirectory() ? walk(join(dir, row.name)) : [join(dir, row.name)]
  );
const engine = join(root, 'src/engine'),
  dist = join(root, 'dist'),
  contractFile = join(dist, 'contract.js');
mkdirSync(dist, { recursive: true });
await build({
  entryPoints: [join(root, 'src/contract/chrome.ts')],
  outfile: contractFile,
  bundle: true,
  external: ['zod'],
  platform: 'node',
  format: 'esm',
  target: 'node24',
  legalComments: 'eof',
});
const {
  chromeCommands,
  chromeHelperDescriptions,
  chromeHelperNames,
  chromeGuideTopics,
  chromeGuideAliases,
  resolveGuideTopic,
  chromeInstructions,
  chromeOutputLimits,
  chromePlanOperations,
  chromeHistoryDirections,
  chromeExtractionFields,
  chromePlanExamples,
  chromeInputExamples,
  chromeSessionStore,
  chromeDomActions,
  chromeRecipeOptionNames,
  chromeFlagDenylist,
  chromeLaunchGuide,
  chromeEmulationGuide,
  chromeWaitGuide,
  chromePlanOperationGuides,
  chromeRecipeGuides,
  chromeDomainFamilies,
} = await import(pathToFileURL(contractFile).href);
const compiled = await build({
  entryPoints: walk(engine).filter(
    file => file.endsWith('.mts') && !file.endsWith('.d.mts')
  ),
  outbase: engine,
  outdir: join(dist, 'engine'),
  outExtension: { '.js': '.mjs' },
  write: false,
  bundle: false,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  legalComments: 'eof',
});
const runtime = await build({
  entryPoints: [join(root, 'src/adapter.ts')],
  outfile: join(dist, 'runtime.js'),
  write: false,
  bundle: true,
  platform: 'node',
  format: 'esm',
  target: 'node24',
  minify: true,
  legalComments: 'eof',
  alias: { '@octocodeai/mcp-to-cli': join(root, '../mcp-to-cli/src/index.ts') },
  banner: {
    js: "import { createRequire as bundleRequire } from 'node:module'; const require = bundleRequire(import.meta.url);",
  },
});
const files = new Map(
  [...compiled.outputFiles, ...runtime.outputFiles].map(file => [
    file.path,
    file.contents,
  ])
);
// Engines need the authored discovery/limit data, not the complete schema runtime.
files.set(
  join(dist, 'engine/chrome-contract.mjs'),
  Buffer.from(
    `${Object.entries({
      chromeCommands,
      chromeHelperDescriptions,
      chromeHelperNames,
      chromeGuideTopics,
      chromeGuideAliases,
      chromeInstructions,
      chromeOutputLimits,
      chromePlanOperations,
      chromeHistoryDirections,
      chromeExtractionFields,
      chromePlanExamples,
      chromeInputExamples,
      chromeSessionStore,
      chromeDomActions,
      chromeRecipeOptionNames,
      chromeFlagDenylist,
      chromeLaunchGuide,
      chromeEmulationGuide,
      chromeWaitGuide,
      chromePlanOperationGuides,
      chromeRecipeGuides,
      chromeDomainFamilies,
    })
      .map(
        ([name, value]) => `export const ${name} = ${JSON.stringify(value)};`
      )
      .join('\n')}\nexport ${resolveGuideTopic.toString()}\n`
  )
);
files.set(join(dist, 'engine/octocode-config.mjs'), readFileSync(config));
for (const name of ['cli', 'mcp'])
  files.set(
    join(dist, `${name}.js`),
    Buffer.from(
      name === 'cli'
        ? "import { main } from './runtime.js';\nexport { spec } from './runtime.js';\nexport const runChromeCli = (args = process.argv.slice(2)) => main(args);\n"
        : "import { main } from './runtime.js';\nexport { spec } from './runtime.js';\nexport const runChromeMcp = (args = []) => main(['--mcp', ...args]);\n"
    )
  );
const commandUnion = Object.keys(chromeCommands)
  .map(name => JSON.stringify(name))
  .join(' | ');
const specType = `{
  readonly name: string;
  readonly version: string;
  readonly instructions: string;
  readonly commands: readonly {
    readonly name: string;
    readonly description: string;
  }[];
}`;
files.set(
  join(dist, 'runtime.d.ts'),
  Buffer.from(
    `export type ChromeCommandName = ${commandUnion};
export type CallOptions = { signal?: AbortSignal };
export type CommandPolicy = {
  readonly kind: 'readOnly' | 'destructive' | 'other';
  readonly openWorld: boolean;
};
export declare const annotationRules: Readonly<Record<ChromeCommandName, CommandPolicy>>;
export declare const spec: ${specType};
export declare function call(
  name: ChromeCommandName,
  input: unknown,
  options?: CallOptions
): Promise<Record<string, unknown>>;
export declare const chrome: Readonly<
  Record<
    ChromeCommandName,
    (input: unknown, options?: CallOptions) => Promise<Record<string, unknown>>
  >
>;
export declare function closeChrome(): void;
export declare function main(argv?: string[]): Promise<number>;
`
  )
);
files.set(
  join(dist, 'cli.d.ts'),
  Buffer.from(
    `export declare const spec: ${specType};
export declare function runChromeCli(args?: string[]): Promise<number>;
`
  )
);
files.set(
  join(dist, 'mcp.d.ts'),
  Buffer.from(
    `export declare const spec: ${specType};
export declare function runChromeMcp(args?: string[]): Promise<number>;
`
  )
);
for (const file of walk(engine).filter(file => !file.endsWith('.mts')))
  files.set(join(dist, 'engine', relative(engine, file)), readFileSync(file));
for (const [file, bytes] of files) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, bytes);
}
if (existsSync(dist))
  for (const file of walk(dist)) if (!files.has(file)) rmSync(file);
console.log('Chrome TypeScript runtime, CLI and MCP built');
