// Stable package releases. The release tag is an independent fixture fact,
// never a ref chosen from the resolver's own answer.
import { spawnSync } from 'node:child_process';
import { tapedCommand } from '../providers/tape.mjs';
import { data } from './harness.mjs';

const releases = [
  ['pypi', 'requests', '2.31.0', 'psf/requests', 'v2.31.0'],
  ['crates', 'serde', '1.0.228', 'serde-rs/serde', 'v1.0.228', 'serde'],
  [
    'go',
    'github.com/gin-gonic/gin',
    'v1.9.1',
    'gin-gonic/gin',
    'v1.9.1',
    'gin',
  ],
  [
    'maven',
    'com.google.guava:guava',
    '31.1-jre',
    'google/guava',
    'v31.1',
    'com.google.guava:guava',
  ],
  [
    'nuget',
    'Newtonsoft.Json',
    '13.0.3',
    'JamesNK/Newtonsoft.Json',
    '13.0.3',
    'Newtonsoft.Json',
  ],
  [
    'packagist',
    'monolog/monolog',
    '3.8.1',
    'Seldaek/monolog',
    '3.8.1',
    'monolog',
  ],
  ['rubygems', 'rack', '3.1.8', 'rack/rack', 'v3.1.8', 'rack'],
];

// Compare with Git's advertised refs, independent of registry metadata and
// the GitHub API used by the tool. For annotated tags the first ID names a
// tag object; only the peeled ref names the commit.
function upstreamCommit(repository, tag) {
  const ref = `refs/tags/${tag}`;
  const peeled = ref + '^{}';
  const result = tapedCommand(
    'git',
    [
      '-c',
      'credential.helper=',
      'ls-remote',
      '--tags',
      `https://github.com/${repository}.git`,
      ref,
      peeled,
    ],
    {
      run: (command, args, opts) =>
        spawnSync(command, args, {
          ...opts,
          env: { ...process.env, GIT_TERMINAL_PROMPT: '0' },
          timeout: 60_000,
        }),
    }
  );
  if (result.status !== 0)
    throw new Error(
      `Cannot read ${repository} ${ref}: ${result.stderr?.slice(0, 200) || 'no Git response'}`
    );
  return tagCommit(result.stdout, ref);
}

export function tagCommit(output, ref) {
  const refs = new Map(
    output
      .trim()
      .split('\n')
      .map(line => {
        const [oid, name] = line.split('\t');
        return [name, oid];
      })
  );
  const sha = refs.get(ref + '^{}') ?? refs.get(ref);
  if (!/^[a-f0-9]{40}$/.test(sha)) throw new Error(`Missing Git ref ${ref}`);
  return sha;
}

function names(row, name) {
  if (typeof row !== 'string') return row.packageName === name;
  // Maven names include a colon, description separators include a space.
  return (
    row === name ||
    row.startsWith(name + '@') ||
    row.startsWith(name + ': ') ||
    row.startsWith(name + ' ')
  );
}

export const releaseCases = releases.map(
  ([ecosystem, packageName, version, repository, tag, keyword]) => [
    'releases',
    `${ecosystem} ${packageName} at ${version} matches upstream Git`,
    async run => {
      // PyPI has exact resolution only. A ranked search is a lead, not
      // authorization to replace the requested version with the latest one.
      if (keyword) {
        const limit = ecosystem === 'maven' ? 10 : 5;
        const result = await run.call('artifactSearch', {
          queries: [
            { operation: 'search', ecosystem, keywords: [keyword], limit },
          ],
        });
        const hits = data(result).artifacts ?? [];
        run.check(
          'search returns the target coordinate among bounded leads',
          hits.length <= limit && hits.some(row => names(row, packageName)),
          hits
        );
      }
      const query = {
        operation: 'resolve',
        ecosystem,
        packageName,
        version,
        view: 'details',
      };
      const result = await run.call('artifactSearch', { queries: [query] });
      const artifacts = data(result).artifacts ?? [];
      const row = artifacts[0];
      run.check(
        'one exact coordinate identifies the expected repository',
        artifacts.length === 1 &&
          row &&
          (row.packageName ?? packageName) === packageName &&
          (row.version ?? version) === version &&
          `${row.owner}/${row.repo}`.toLowerCase() === repository.toLowerCase(),
        data(result)
      );
      const expected = upstreamCommit(repository, tag);
      run.check(
        'the verified tag resolves to the independently peeled commit',
        row?.releaseTag === tag &&
          row.verification === 'tag' &&
          row.commitSha === expected,
        { tag, expected, got: row?.commitSha, verification: row?.verification }
      );
    },
  ]
);
