// GitHub history tier, the history lane's operations: Actions runs (listing, a run read and a failed job's log walked
// to its start), code-scanning and Dependabot alerts (rows, or a refusal that never reads as "no alerts"), and the diff
// (pickaxe) search through a history clone. Each answer is checked against `gh api` at pinned targets.
import { tapedCommand } from '../providers/tape.mjs';
import { data, errorOf, warningsOf } from './harness.mjs';
import { ghApi, rowHead } from './github.mjs';
import { isDisplayNext } from '../walk.mjs';

const OWNER = 'BurntSushi';
const REPO = 'ripgrep';
/** A failed ci run of a pull request: its jobs and logs do not move (logs expire with GitHub's retention). */
const FAILED_RUN = 46568515238;
/** A closed window of failed runs: no new run lands in it. */
const RUN_WINDOW = { from: '2026-11-20T00:00:00Z', to: '2026-12-02T00:00:00Z' };
/** The commit a diff search is pinned at, and a string its history added and removed. */
const PIN = '3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f';
const NEEDLE = 'max_columns_preview';
/** A repository whose alerts the e2e token may read (the project's own), and one it may not. */
const ALERTS = { owner: 'bgauryy', repo: 'octocode' };
const text = value => JSON.stringify(value);
const repo = extra => ({ owner: OWNER, repo: REPO, ...extra });

/** `gh api -i <endpoint>`: status, headers and parsed body, whatever the status. */
function ghApiWithStatus(endpoint) {
  const ran = tapedCommand('gh', ['api', '-i', endpoint]);
  const [head, ...rest] = (ran.stdout ?? '').split(/\r?\n\r?\n/);
  const status = Number(head.match(/^HTTP\/\S+\s+(\d+)/)?.[1] ?? 0);
  let body;
  try {
    body = JSON.parse(rest.join('\n\n'));
  } catch {
    body = undefined;
  }
  return { status, head, body };
}

/** A job's whole log text, as GitHub serves it. */
function jobLog(jobId) {
  const ran = tapedCommand('gh', [
    'api',
    `repos/${OWNER}/${REPO}/actions/jobs/${jobId}/logs`,
  ]);
  if (ran.status !== 0)
    throw new Error(`gh api job ${jobId} logs: ${ran.stderr.slice(0, 300)}`);
  return ran.stdout;
}

/** Every row of `key` over a walk's pages (a row split across replies is joined by the walk). */
const rowsOf = (pages, key) => pages.flatMap(page => data(page)?.[key] ?? []);

/** The value of a `name=value` fact of a row head, or undefined. */
const factOf = (facts, name) =>
  facts.find(fact => fact.startsWith(`${name}=`))?.slice(name.length + 1);

/**
 * Every workflow run row of a walk as `{runId, createdAt, conclusion, headCommitSha, runNumber, workflow}`. A row
 * reads `<runId> <createdAt> <author> <conclusion> event= ref= sha= runNumber= … [workflow=<path>]: <title>`; a page
 * whose `workflows` map names one workflow leaves `workflow=` off its rows; a row that keeps its object form is read
 * as it stands. A value the row does not state reads undefined.
 */
const workflowRunsOf = pages =>
  pages.flatMap(page => {
    const named = Object.keys(data(page)?.workflows ?? {});
    return (data(page)?.workflowRuns ?? []).map(row => {
      const head = rowHead(row);
      if (!head) return row;
      const [id, createdAt, , conclusion] = head.facts;
      const number = factOf(head.facts, 'runNumber');
      return {
        runId: /^\d+$/.test(id ?? '') ? Number(id) : undefined,
        createdAt,
        conclusion,
        headCommitSha: factOf(head.facts, 'sha'),
        runNumber: /^\d+$/.test(number ?? '') ? Number(number) : undefined,
        workflow:
          factOf(head.facts, 'workflow') ??
          (named.length === 1 ? named[0] : undefined),
      };
    });
  });

/**
 * A diff search row as `{commitSha, files}`: `<sha> <date> <author> ±N=<path> …: <subject>`, each path after its
 * change in the string's count. A row that keeps its object form is read as it stands; a fact that is not a
 * `±N=<path>` change leaves `files` undefined.
 */
const diffRowOf = row => {
  const head = rowHead(row);
  if (!head) return row;
  const [sha, , , ...changes] = head.facts;
  const files = changes.map(
    change =>
      /^(?:[+-]\d+|\d+:[+-]\d+(?:,\d+:[+-]\d+)*)=(.+)$/.exec(change)?.[1]
  );
  return {
    commitSha: /^[0-9a-f]{40}$/.test(sha ?? '') ? sha : undefined,
    files: files.length > 0 && files.every(Boolean) ? files : undefined,
  };
};

/**
 * A job's log as ghGetHistoryItem shows it: GitHub's text less a leading byte-order mark, the timestamp each line
 * starts with (`2026-12-04T04:40:01.1234567Z `) and every ANSI escape (CSI, OSC to BEL or ESC \ within its line,
 * any other two-byte escape).
 */
export function shownLog(raw) {
  const text = raw.startsWith('\uFEFF') ? raw.slice(1) : raw;
  return (text.match(/[^\n]*\n|[^\n]+$/g) ?? [])
    .map(line =>
      line
        .replace(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d*)?Z ?/, '')
        .replace(
          /\x1b(?:\[[\x20-\x3f]*[\x40-\x7e]?|\][^\x07\n]*?(?:\x07|\x1b\\|(?=\n)|$)|[\x20-\x7e]?)/g,
          ''
        )
    )
    .join('');
}

/** Where a shown log's failure ends: after its last `##[error]` line, else at its end. */
function failureEnd(shown) {
  let end = shown.length;
  for (const mark of shown.matchAll(/^##\[error\].*(?:\n|$)/gm))
    end = mark.index + mark[0].length;
  return end;
}

/** Compare the full walk against gh's own traversal of GitHub's Link
 * headers. Older tapes have only the first page and its continuation. */
async function checkAlerts(
  run,
  { inspect = ghApiWithStatus, read = ghApi } = {}
) {
  const limit = 5;
  for (const [operation, route, target] of [
    ['codeScanningAlert', 'code-scanning', ALERTS],
    ['dependabotAlert', 'dependabot', ALERTS],
    ['codeScanningAlert', 'code-scanning', { owner: OWNER, repo: REPO }],
  ]) {
    const listing = target === ALERTS;
    const repository = `${target.owner}/${target.repo}`;
    const label = `${operation} ${repository}`;
    const params = listing ? `state=open&per_page=${limit}` : 'per_page=1';
    const endpoint = `repos/${repository}/${route}/alerts?${params}`;
    const { status, head = '', body } = inspect(endpoint);
    const message = body?.message ?? '';
    const throttled =
      status === 403 &&
      (/^(?:x-ratelimit-remaining:\s*0\s*$|retry-after:)/im.test(head) ||
        /rate limit|abuse detection/i.test(message));
    if (
      throttled ||
      ![200, 401, 403, 404].includes(status) ||
      (status === 200 && !Array.isArray(body))
    ) {
      run.check(
        `${label}: GitHub supplied an alert listing or access refusal`,
        false,
        { status, throttled, message }
      );
      continue;
    }
    const query = { operation, ...target };
    if (listing) Object.assign(query, { filters: { state: 'open' }, limit });
    const input = { queries: [query] };
    if (status !== 200) {
      const reply = await run.call('ghSearchHistory', input);
      const error = errorOf(reply) ?? '';
      const disabled =
        status === 403 &&
        /code scanning|dependabot/i.test(message) &&
        /disabled|not enabled|must be enabled/i.test(message);
      run.check(
        `${label}: refusal explains why the alert count is unknown`,
        error.includes(repository) &&
          error.includes('unknown, not zero') &&
          (disabled
            ? error.includes(message) && !error.includes('security_events')
            : error.includes('security_events')) &&
          !data(reply)?.alerts &&
          !reply.next,
        data(reply)
      );
      if (listing)
        run.unverified(
          `${label} rows`,
          `gh api answered ${status}: ${message}`
        );
      continue;
    }
    if (!listing) {
      run.unverified(
        'refusal wording',
        `this token can read ${repository}'s code-scanning alerts`
      );
      continue;
    }
    const more = /;\s*rel="next"/i.test(head);
    let all;
    if (more) {
      try {
        all = read(endpoint, { paginate: true });
      } catch (error) {
        // Only tapedCommand's offline miss can fall back to page one.
        if (!error.message.includes('failed: not on the tape: gh api '))
          throw error;
      }
    }
    const walk = all !== undefined;
    const want = (all ?? body).map(alert => alert.number);
    const pages = walk
      ? await run.pages('ghSearchHistory', input, { label })
      : [await run.call('ghSearchHistory', input)];
    const seen = rowsOf(pages, 'alerts').map(row => row.number);
    const next = pages.at(-1)?.next;
    run.check(
      `${label}: ${walk ? 'all pages' : 'first page'} in GitHub order, each alert once`,
      pages.length > 0 &&
        pages.every(page => !errorOf(page)) &&
        want.every(Number.isSafeInteger) &&
        text(seen) === text(want) &&
        new Set(seen).size === seen.length &&
        (more && !walk ? isDisplayNext('ghSearchHistory', next) : !next),
      { seen, want, more, hasNext: Boolean(next) }
    );
  }
}

export const ghHistoryCases = [
  [
    'ghSearchHistory',
    'workflowRun: failed runs in a closed window, every page',
    async run => {
      const created = `${RUN_WINDOW.from}..${RUN_WINDOW.to}`;
      const truth = ghApi(
        `repos/${OWNER}/${REPO}/actions/runs?status=failure&created=${encodeURIComponent(created)}&per_page=100`
      );
      const input = {
        queries: [
          repo({
            operation: 'workflowRun',
            filters: { status: 'failure', createdAt: RUN_WINDOW },
            limit: 5,
          }),
        ],
      };
      const pages = await run.pages('ghSearchHistory', input, {
        label: 'failed runs',
      });
      const listed = workflowRunsOf(pages);
      const seen = listed.map(row => row.runId);
      const want = truth.workflow_runs.map(row => row.id);
      run.check(
        "the walk lists GitHub's failed runs of the window, newest first, each once",
        want.length > 0 && text(seen) === text(want),
        { seen: seen.slice(0, 8), want: want.slice(0, 8) }
      );
      run.check(
        "page 1 states GitHub's total",
        data(pages[0])?.pagination?.total === truth.total_count,
        { got: data(pages[0])?.pagination, want: truth.total_count }
      );
      // Every row, not only the first: its commit, conclusion, run number, start and workflow file are GitHub's.
      const misnamed = truth.workflow_runs.flatMap((fact, at) => {
        const row = listed[at];
        return row?.headCommitSha === fact.head_sha &&
          row?.conclusion === fact.conclusion &&
          row?.runNumber === fact.run_number &&
          row?.createdAt === fact.created_at &&
          row?.workflow === fact.path
          ? []
          : [
              {
                row,
                want: { id: fact.id, head_sha: fact.head_sha, path: fact.path },
              },
            ];
      });
      run.check(
        'a row names its run as GitHub does',
        listed.length === want.length && misnamed.length === 0,
        misnamed.slice(0, 3)
      );
      // `ref` is the branch or the commit a run ran on, whole or shortened: GitHub takes each as another parameter.
      const { head_sha: sha, head_branch: branch } = truth.workflow_runs[0];
      for (const [ref, asked] of [
        [branch, `branch=${encodeURIComponent(branch)}`],
        [sha, `head_sha=${sha}`],
        [sha.slice(0, 9), `head_sha=${sha}`],
      ]) {
        const ran = ghApi(
          `repos/${OWNER}/${REPO}/actions/runs?status=failure&${asked}&per_page=5`
        ).workflow_runs.map(row => row.id);
        const reply = await run.call('ghSearchHistory', {
          queries: [
            repo({
              operation: 'workflowRun',
              ref,
              filters: { status: 'failure' },
              limit: 5,
            }),
          ],
        });
        const got = workflowRunsOf([reply]).map(row => row.runId);
        run.check(
          `ref ${ref} lists the failed runs GitHub lists for it`,
          ran.length > 0 && text(got) === text(ran),
          { got, want: ran }
        );
      }
      // Four hex characters name a branch or a tag, never whichever commit starts so; a filter of another operation refuses the call.
      const short = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'workflowRun', ref: sha.slice(0, 4) })],
      });
      run.check(
        'a ref of four hex characters is not read as a commit',
        workflowRunsOf([short]).length === 0 &&
          warningsOf(short).some(line => /branch or tag/.test(line)),
        data(short)
      );
      const unfiltered = await run.call('ghSearchHistory', {
        queries: [
          repo({ operation: 'workflowRun', filters: { state: 'open' } }),
        ],
      });
      run.check(
        'a filter of another operation is refused, naming one that takes it',
        /state/.test(errorOf(unfiltered) ?? '') &&
          /pullRequest/.test(errorOf(unfiltered) ?? ''),
        data(unfiltered)
      );
      const missing = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'workflowRun', workflow: 'no-such.yml' })],
      });
      run.check(
        'a missing workflow is an error naming it, not an empty listing',
        /no-such\.yml/.test(errorOf(missing) ?? '') &&
          !data(missing)?.workflowRuns,
        data(missing)
      );
    },
  ],
  [
    'ghGetHistoryItem',
    "workflowRun: jobs, steps and the failed job's log to its start",
    async run => {
      const jobs = ghApi(
        `repos/${OWNER}/${REPO}/actions/runs/${FAILED_RUN}/jobs?per_page=100`
      );
      const input = {
        queries: [repo({ operation: 'workflowRun', runId: FAILED_RUN })],
      };
      const pages = await run.pages('ghGetHistoryItem', input, {
        label: 'run read',
      });
      const read = rowsOf(pages, 'jobs');
      run.check(
        "the read lists the run's jobs as GitHub does",
        text(read.map(job => job.jobId).sort()) ===
          text(jobs.jobs.map(job => job.id).sort()),
        { got: read.length, want: jobs.total_count }
      );
      const failedTruth = jobs.jobs.filter(job => job.conclusion === 'failure');
      const failed = read.filter(job => job.conclusion === 'failure');
      // A failed job states each step GitHub failed (`<number> failure …`) and leads to its log with next.log; the
      // read itself carries no log.
      run.check(
        'each failed job carries its failed step and a log lead',
        failedTruth.length > 0 &&
          text(failed.map(job => job.jobId).sort()) ===
            text(failedTruth.map(job => job.id).sort()) &&
          failed.every(job => {
            const steps = failedTruth
              .find(fact => fact.id === job.jobId)
              .steps.filter(step => step.conclusion === 'failure');
            return (
              steps.length > 0 &&
              steps.every(step =>
                job.steps?.some(row =>
                  String(row).startsWith(`${step.number} failure `)
                )
              ) &&
              job.log === undefined &&
              job.next?.log?.tool === 'ghGetHistoryItem'
            );
          }),
        failed.map(job => ({
          jobId: job.jobId,
          steps: job.steps?.length,
          lead: job.next?.log?.tool,
        }))
      );
      const job = failed[0];
      if (!job?.next?.log) return;
      const truth = shownLog(jobLog(job.jobId));
      // next.log reads the window that ends at the failure; each top-level next reads another window. Windows sit
      // at their `sectionPagination.log` offsets and together hold every character of the shown log once.
      const windows = [];
      const logPages = await run.pages(job.next.log.tool, job.next.log.input, {
        label: 'log window',
      });
      for (const page of logPages) {
        const at = data(page)?.sectionPagination?.log;
        windows.push({
          text: data(page)?.log,
          offset: at?.offset,
          length: at?.length,
          total: at?.total,
        });
      }
      const first = windows[0];
      run.check(
        'the first window ends at the failure',
        typeof first?.text === 'string' &&
          first.text.length > 0 &&
          truth.slice(0, failureEnd(truth)).endsWith(first.text),
        { tail: first?.text?.slice(-200), offset: first?.offset }
      );
      const placed = [...windows].sort((a, b) => a.offset - b.offset);
      const tiled = placed.every(
        (window, at) =>
          typeof window.text === 'string' &&
          Number.isInteger(window.offset) &&
          Number.isInteger(window.length) &&
          window.total === first.total &&
          window.offset ===
            (at === 0 ? 0 : placed[at - 1].offset + placed[at - 1].length)
      );
      const end = placed.at(-1);
      run.check(
        'walking next.log and next rebuilds the shown log, each character once',
        !logPages.at(-1)?.next &&
          tiled &&
          end.offset + end.length === first.total &&
          placed.map(window => window.text).join('') === truth,
        {
          windows: windows.map(({ offset, length }) => [offset, length]),
          total: first?.total,
          chars: placed.map(window => window.text ?? '').join('').length,
          want: truth.length,
        }
      );
    },
  ],
  [
    'ghSearchHistory',
    'codeScanningAlert, dependabotAlert: alert rows and access refusals',
    checkAlerts,
  ],
  [
    'ghSearchHistory',
    'diff: commits that added or removed a string, whole history',
    async run => {
      const input = {
        queries: [
          repo({
            operation: 'diff',
            matchString: [NEEDLE],
            ref: PIN,
            limit: 2,
          }),
        ],
      };
      const pages = await run.pages('ghSearchHistory', input, {
        label: 'diff walk',
      });
      const rows = rowsOf(pages, 'commits').map(diffRowOf);
      run.check(
        'each row names its commit and changed files',
        rows.every(
          row =>
            typeof row?.commitSha === 'string' &&
            Array.isArray(row.files) &&
            row.files.length > 0
        ),
        rowsOf(pages, 'commits').filter((_, at) => !rows[at]?.commitSha)
      );
      // Every match's own patch adds or removes the string in a file it names.
      for (const row of rows.filter(row => row?.commitSha && row.files)) {
        const commit = ghApi(`repos/${OWNER}/${REPO}/commits/${row.commitSha}`);
        const touched = commit.files.filter(
          file =>
            row.files.includes(file.filename) &&
            (file.patch ?? '')
              .split('\n')
              .some(line => /^[+-]/.test(line) && line.includes(NEEDLE))
        );
        run.check(
          `${row.commitSha.slice(0, 12)} changes ${NEEDLE} in a file it names`,
          touched.length > 0 ||
            commit.files.some(file => file.patch === undefined),
          { files: row.files }
        );
      }
      const last = data(pages.at(-1));
      // GitHub's count of the commits behind the pin: the last page of a
      // one-row-a-page listing.
      const listed = ghApiWithStatus(
        `repos/${OWNER}/${REPO}/commits?sha=${PIN}&per_page=1`
      ).head.match(/[?&]page=(\d+)>; rel="last"/);
      run.check(
        'the last page walked every commit behind the pin',
        !pages.at(-1)?.next &&
          last?.commitSha === PIN &&
          (!listed || last?.searched?.commits === Number(listed[1])),
        { searched: last?.searched, want: listed?.[1] }
      );
      run.check(
        'matches are newest first and each once',
        rows.every(row => row?.commitSha) &&
          new Set(rows.map(row => row.commitSha)).size === rows.length &&
          rows.length >= 2,
        rows.map(row => row?.commitSha?.slice(0, 12))
      );
      // Replacing a term with another used to erase three paths when
      // their totals tied. The third term overlaps the new spelling.
      const renamed = {
        queries: [
          {
            ...input.queries[0],
            matchString: [
              'max_column_preview',
              NEEDLE,
              'f1078_max_columns_preview',
            ],
          },
        ],
      };
      const joined = await run.pages('ghSearchHistory', renamed, {
        label: 'diff rename',
      });
      const rename = rowsOf(joined, 'commits')
        .map(diffRowOf)
        .find(
          row => row?.commitSha === 'ef1611b5f5877a111b8f09fc2bd4cb0438347a5a'
        );
      run.check(
        'each changed spelling counts even when the total is unchanged',
        rename?.files?.length === 4 &&
          [
            'grep-printer/src/standard.rs',
            'src/app.rs',
            'src/args.rs',
            'tests/feature.rs',
          ].every(file => rename.files.includes(file)),
        rename
      );
      const memory = run.cli('ghSearchHistory', input, {
        env: { ...run.env, OCTOCODE_STORAGE_MODE: 'memory' },
      });
      run.check(
        'without clone storage the diff search is refused naming the setting',
        /storage\.mode/.test(errorOf(memory.reply) ?? text(memory.reply)),
        memory.reply
      );
    },
  ],
];
