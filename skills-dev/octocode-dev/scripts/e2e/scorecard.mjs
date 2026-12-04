// GitHub tier, OpenSSF Scorecard: securityCheck's `scorecard` against deps.dev's own JSON for the same project
// (GET https://api.deps.dev/v3/projects/{projectKey}), fetched in the case, so a rescan moves both sides together.
import { data } from './harness.mjs';

const SCORED = { owner: 'BurntSushi', repo: 'ripgrep' };
/**
 * A public repository whatever deps.dev holds for it: the row must say what deps.dev says, Scorecard or none. Named as
 * GitHub names it now: the row asks deps.dev about GitHub's current name, not a redirected one.
 */
const EITHER = { owner: 'bgauryy', repo: 'octocode' };
const DEPS_DEV = 'https://api.deps.dev/v3/projects/';
/** Scorecard's best check score: the summary lists each check under it. */
const BEST = 10;
const text = value => JSON.stringify(value);

/** deps.dev's answer for github.com/<owner>/<repo>: its HTTP status and, on 200, the project. */
export async function depsDevProject({ owner, repo }) {
  const key = encodeURIComponent(`github.com/${owner}/${repo}`);
  const response = await fetch(`${DEPS_DEV}${key}`);
  return {
    status: response.status,
    project: response.status === 200 ? await response.json() : undefined,
  };
}

/** The row's `sources[]` entry for deps.dev. */
const depsDevEntry = row =>
  (row?.sources ?? []).find(entry => entry.source === 'depsDev');

const repository = (target, extra) => ({
  queries: [{ operation: 'repository', ...target, ...extra }],
});

export const scorecardCases = [
  [
    'securityCheck',
    'repository Scorecard equals deps.dev',
    async run => {
      const truth = await depsDevProject(SCORED);
      const card = truth.project?.scorecard;
      if (!card) {
        run.unverified(
          'Scorecard against deps.dev',
          `deps.dev answered HTTP ${truth.status} with no Scorecard for github.com/${SCORED.owner}/${SCORED.repo}`
        );
        return;
      }
      const details = data(
        await run.call(
          'securityCheck',
          repository(SCORED, { view: 'details' }),
          {
            label: 'repository details',
          }
        )
      );
      const got = details.scorecard ?? {};
      run.check(
        'overall score equals deps.dev',
        got.score === card.overallScore,
        {
          got: got.score,
          depsDev: card.overallScore,
        }
      );
      run.check(
        'scored commit equals deps.dev',
        got.commit === card.repository?.commit,
        {
          got: got.commit,
          depsDev: card.repository?.commit,
        }
      );
      run.check(
        'Scorecard version equals deps.dev',
        got.version === card.scorecard?.version,
        {
          got: got.version,
          depsDev: card.scorecard?.version,
        }
      );
      run.check(
        'scan day is deps.dev date',
        typeof got.scoredAt === 'string' && card.date.startsWith(got.scoredAt),
        {
          got: got.scoredAt,
          depsDev: card.date,
        }
      );
      const published = (card.checks ?? []).map(check => check.name);
      const listed = (got.checks ?? []).map(check => check.name);
      run.check(
        'details list every deps.dev check, in order',
        text(listed) === text(published),
        {
          listed,
          published,
        }
      );
      run.check(
        'each check keeps its score, reason and documentation',
        (card.checks ?? []).every((check, at) => {
          const stated = got.checks?.[at] ?? {};
          return (
            stated.score === check.score &&
            (stated.reason ?? '') === (check.reason ?? '') &&
            (stated.docs ?? '') === (check.documentation?.url ?? '')
          );
        }),
        got.checks
      );
      run.check(
        'leftOut names no published check',
        (got.leftOut ?? []).every(name => !published.includes(name)),
        got.leftOut
      );
      run.check(
        'deps.dev entry is found',
        depsDevEntry(details)?.status === 'found',
        details.sources
      );
      const summary = data(
        await run.call('securityCheck', repository(SCORED), {
          label: 'repository summary',
        })
      );
      const brief = summary.scorecard ?? {};
      const under = (card.checks ?? [])
        .filter(check => check.score < BEST)
        .map(check => check.name);
      run.check(
        'summary lists each check under 10, without documentation',
        text((brief.checks ?? []).map(check => check.name)) === text(under) &&
          (brief.checks ?? []).every(check => check.docs === undefined),
        { listed: brief.checks, under }
      );
      run.check(
        'summary keeps score, day, commit and version',
        brief.score === got.score &&
          brief.scoredAt === got.scoredAt &&
          brief.commit === got.commit &&
          brief.version === got.version,
        brief
      );
      const preview = data(
        await run.call('securityCheck', repository(SCORED, { preview: true }), {
          label: 'repository preview',
        })
      );
      const destination = (preview.preview?.destinations ?? []).find(
        entry => entry.provider === 'depsDev'
      );
      run.check(
        'preview names api.deps.dev, what it receives and when',
        destination?.origin === 'https://api.deps.dev' &&
          typeof destination.when === 'string' &&
          text(destination.sends).includes(
            `github.com/${SCORED.owner}/${SCORED.repo}`
          ),
        preview.preview
      );
    },
  ],
  [
    'securityCheck',
    'no Scorecard reads as unscored, never clean',
    async run => {
      const truth = await depsDevProject(EITHER);
      const row = data(
        await run.call('securityCheck', repository(EITHER), {
          label: 'repository summary',
        })
      );
      const entry = depsDevEntry(row);
      if (truth.project?.scorecard) {
        run.check(
          'a Scorecard deps.dev holds is stated',
          entry?.status === 'found' &&
            row.scorecard?.commit ===
              truth.project.scorecard.repository?.commit,
          { entry, scorecard: row.scorecard }
        );
        return;
      }
      if (truth.status !== 200 && truth.status !== 404) {
        run.unverified(
          'unscored project',
          `deps.dev answered HTTP ${truth.status}`
        );
        return;
      }
      run.check(
        'deps.dev holding none is noneKnown, said in the summary',
        entry?.status === 'noneKnown' &&
          /not clean/.test(entry?.why ?? '') &&
          row.scorecard === undefined,
        { entry, depsDev: truth.status }
      );
      run.check(
        'an unscored repository is not partial',
        row.isPartial !== true,
        row
      );
    },
  ],
];
