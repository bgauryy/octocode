// GitHub tier, OpenSSF Scorecard: securityCheck's `scorecard` against deps.dev's own JSON for the same project
// (GET https://api.deps.dev/v3/projects/{projectKey}), fetched in the case, so a rescan moves both sides together.
import { tapedFetch } from '../providers/tape.mjs';
import { data, differences, rows } from './harness.mjs';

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
  const response = await tapedFetch(`${DEPS_DEV}${key}`);
  return {
    status: response.status,
    project: response.status === 200 ? await response.json() : undefined,
  };
}

/** The row's `sources[]` entry for deps.dev. */
const depsDevEntry = row =>
  (row?.sources ?? []).find(entry => entry.source === 'depsDev');

/**
 * A row's `scorecard` block as `{score, scoredAt, commit, version, leftOut, checks}`, `checks` a list of `{name,
 * score[, reason, details, docs]}` in the order stated: the block's `checks` map (`name → score`, or `name → {score,
 * reason, details, docs}`) or an older build's list; `commitSha` (older: `commit`) as `commit`. A check states only
 * the fields the row states; a details check without its own `docs` is documented at the block's `docs` page (`page`,
 * which a split row's first part states) plus `#` and its name in lower case.
 */
function scorecardOf(block, page = block?.docs) {
  if (!block || typeof block !== 'object') return { checks: [] };
  const stated = (name, value) =>
    typeof value === 'number'
      ? { name, score: value }
      : {
          name,
          ...(value ?? {}),
          ...(value?.docs === undefined &&
            page && { docs: `${page}#${name.toLowerCase()}` }),
        };
  const checks = Array.isArray(block.checks)
    ? block.checks.map(check => ({ ...check }))
    : Object.entries(block.checks ?? {}).map(([name, value]) =>
        stated(name, value)
      );
  return {
    score: block.score,
    scoredAt: block.scoredAt,
    commit: block.commitSha ?? block.commit,
    version: block.version,
    leftOut: block.leftOut,
    checks,
  };
}

const repository = (target, extra) => ({
  queries: [{ operation: 'repository', ...target, ...extra }],
});

/**
 * The Scorecards of a batch's rows as each row reads alone. A batch states a Scorecard fact once per `scoredAt`
 * (`batchStatedOnce`): a later row whose `scoredAt` an earlier row stated omits each fact equal to the one last stated,
 * and `scoredAt` stays on every row. Row order matters; a row with no Scorecard takes none.
 */
export function rebuiltScorecards(batch) {
  const facts = ['score', 'checks', 'leftOut', 'version', 'docs', 'metadata'];
  const stated = new Map();
  return batch.map(row => {
    const card = row?.scorecard;
    if (!card?.scoredAt) return card;
    const last = stated.get(card.scoredAt) ?? {};
    const whole = { ...card };
    for (const fact of facts) {
      if (card[fact] === undefined) {
        if (last[fact] !== undefined) whole[fact] = last[fact];
      } else {
        last[fact] = card[fact];
      }
    }
    stated.set(card.scoredAt, last);
    return whole;
  });
}

export const scorecardCases = [
  [
    'securityCheck',
    'a batch states an equal Scorecard once and each row rebuilds whole',
    async run => {
      const alone = data(
        await run.call('securityCheck', repository(SCORED), {
          label: 'repository alone',
        })
      );
      if (!alone.scorecard) {
        run.unverified(
          'batched Scorecard',
          `deps.dev holds no Scorecard for github.com/${SCORED.owner}/${SCORED.repo}`
        );
        return;
      }
      const batch = rows(
        await run.call(
          'securityCheck',
          {
            queries: [
              { operation: 'repository', ...SCORED },
              { operation: 'repository', ...SCORED, view: 'summary' },
            ],
          },
          { label: 'the same repository twice' }
        )
      );
      const rebuilt = rebuiltScorecards(batch);
      run.check(
        'every row of the batch rebuilds to the Scorecard stated alone',
        rebuilt.length === 2 &&
          rebuilt.every(
            card => differences(card, alone.scorecard).length === 0
          ),
        { alone: alone.scorecard, rebuilt }
      );
      run.check(
        'the batch states the Scorecard facts once, scoredAt on every row',
        batch.every(row => row.scorecard?.scoredAt) &&
          text(batch).split('"Code-Review"').length <= 2,
        batch.map(row => row.scorecard)
      );
    },
  ],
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
      // The details row can outgrow one page: it comes in `rowPart`s, each later one read with the reply's
      // `next`. Part 1 states the Scorecard's facts and its checks' documentation page; every part adds its
      // checks in order. A later part restates `score` and `scoredAt` only so it reads alone: its facts are part 1's.
      const parts = await run.pages(
        'securityCheck',
        repository(SCORED, { view: 'details' }),
        { label: 'repository details' }
      );
      const details = data(parts[0]);
      const of = parts[0]?.results?.[0]?.rowPart?.of ?? 1;
      run.check(
        'the details walk reads every part of the row, in order',
        parts.length === of &&
          parts.every(
            (part, at) =>
              (part.results?.[0]?.rowPart?.part ?? 1) === at + 1 &&
              (at === parts.length - 1) === !part.next
          ),
        parts.map(part => part.results?.[0]?.rowPart)
      );
      const got = {
        ...scorecardOf(details.scorecard),
        checks: parts.flatMap(
          part =>
            scorecardOf(data(part).scorecard, details.scorecard?.docs).checks
        ),
      };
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
        (card.checks ?? []).length > 0 &&
          (got.checks ?? []).length === card.checks.length &&
          card.checks.every((check, at) => {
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
      const brief = scorecardOf(summary.scorecard);
      // The summary lists each check that scored 0 to 9, by name and score; an inconclusive check (-1), reasons
      // and documentation are the details view's.
      const under = (card.checks ?? [])
        .filter(check => check.score >= 0 && check.score < BEST)
        .map(check => ({ name: check.name, score: check.score }));
      run.check(
        'summary lists each check scoring 0 to 9, by name and score only',
        text(brief.checks ?? []) === text(under),
        { listed: brief.checks, under }
      );
      // The scan's day and score stay in the summary; the commit and Scorecard version that produced it are the
      // details view's (checked against deps.dev above).
      run.check(
        'summary keeps score and day; commit and version are the details view',
        typeof got.score === 'number' &&
          typeof got.scoredAt === 'string' &&
          typeof got.commit === 'string' &&
          typeof got.version === 'string' &&
          brief.score === got.score &&
          brief.scoredAt === got.scoredAt &&
          brief.commit === undefined &&
          brief.version === undefined,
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
            scorecardOf(row.scorecard).score ===
              truth.project.scorecard.overallScore &&
            truth.project.scorecard.date.startsWith(
              scorecardOf(row.scorecard).scoredAt ?? '-'
            ),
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
