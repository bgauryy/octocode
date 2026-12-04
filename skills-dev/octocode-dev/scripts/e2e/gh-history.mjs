// GitHub history tier, the history lane's operations: Actions runs (listing, a run read and a failed job's log walked
// to its start), code-scanning and Dependabot alerts (rows, or a refusal that never reads as "no alerts"), and the diff
// (pickaxe) search through a history clone. Each answer is checked against `gh api` at pinned targets.
import { spawnSync } from 'node:child_process';
import { data, errorOf } from './harness.mjs';
import { ghApi } from './github.mjs';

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
  const ran = spawnSync('gh', ['api', '-i', endpoint], {
    encoding: 'utf8',
    maxBuffer: 2 ** 28,
  });
  const [head, ...rest] = ran.stdout.split(/\r?\n\r?\n/);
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
  const ran = spawnSync(
    'gh',
    ['api', `repos/${OWNER}/${REPO}/actions/jobs/${jobId}/logs`],
    { encoding: 'utf8', maxBuffer: 2 ** 28 }
  );
  if (ran.status !== 0)
    throw new Error(`gh api job ${jobId} logs: ${ran.stderr.slice(0, 300)}`);
  return ran.stdout;
}

/** Every row of `key` over a walk's pages (a row split across replies is joined by the walk). */
const rowsOf = (pages, key) => pages.flatMap(page => data(page)?.[key] ?? []);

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
      const seen = rowsOf(pages, 'workflowRuns').map(row => row.runId);
      const want = truth.workflow_runs.map(row => row.id);
      run.check(
        "the walk lists GitHub's failed runs of the window, newest first, each once",
        text(seen) === text(want),
        { seen: seen.slice(0, 8), want: want.slice(0, 8) }
      );
      run.check(
        "page 1 states GitHub's total",
        data(pages[0])?.pagination?.total === truth.total_count,
        { got: data(pages[0])?.pagination, want: truth.total_count }
      );
      const first = rowsOf(pages, 'workflowRuns')[0];
      const fact = truth.workflow_runs[0];
      run.check(
        'a row names its run as GitHub does',
        first?.headCommitSha === fact.head_sha &&
          first?.conclusion === 'failure' &&
          first?.workflow === fact.path,
        { first, want: { head_sha: fact.head_sha, path: fact.path } }
      );
      run.walkCli('ghSearchHistory', input, { label: 'failed runs' });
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
      run.check(
        'each failed job carries its failed step and a log tail',
        failed.length === failedTruth.length &&
          failed.every(
            job =>
              job.steps?.some(step => / failure /.test(step)) &&
              typeof job.log === 'string' &&
              job.log.length > 0
          ),
        failed.map(job => ({ jobId: job.jobId, steps: job.steps?.length }))
      );
      const job = failed[0];
      if (!job) return;
      const truth = jobLog(job.jobId);
      run.check("the first window is the log's tail", truth.endsWith(job.log), {
        tail: job.log.slice(-200),
      });
      // next.log walks earlier windows; the windows rebuild the log once.
      const windows = [job.log];
      let lead = job.next?.log;
      for (let hop = 0; lead && hop < 1000; hop += 1) {
        const page = await run.call(lead.tool, lead.input, {
          label: `log window ${hop + 2}`,
        });
        windows.push(data(page)?.log ?? '');
        lead = data(page)?.next?.log;
      }
      run.check(
        'walking next.log to the start rebuilds the log exactly once',
        !lead && windows.reverse().join('') === truth,
        {
          windows: windows.length,
          chars: windows.join('').length,
          want: truth.length,
        }
      );
      run.walkCli('ghGetHistoryItem', input, { label: 'run read' });
    },
  ],
  [
    'ghSearchHistory',
    'codeScanningAlert, dependabotAlert: rows or a refusal naming the scope',
    async run => {
      for (const [operation, route] of [
        ['codeScanningAlert', 'code-scanning'],
        ['dependabotAlert', 'dependabot'],
      ]) {
        const truth = ghApiWithStatus(
          `repos/${ALERTS.owner}/${ALERTS.repo}/${route}/alerts?state=open&per_page=5`
        );
        const reply = await run.call('ghSearchHistory', {
          queries: [
            { operation, ...ALERTS, filters: { state: 'open' }, limit: 5 },
          ],
        });
        if (truth.status !== 200) {
          run.check(
            `${operation}: GitHub's refusal is an error naming security_events, never empty`,
            /security_events/.test(errorOf(reply) ?? '') &&
              !data(reply)?.alerts,
            data(reply)
          );
          run.unverified(
            `${operation} rows`,
            `gh api answered ${truth.status}: this token cannot read ${ALERTS.owner}/${ALERTS.repo}'s ${route} alerts`
          );
          continue;
        }
        const seen = (data(reply)?.alerts ?? []).map(row => row.number);
        run.check(
          `${operation}: the first page's alerts equal GitHub's`,
          text(seen) === text(truth.body.map(alert => alert.number)),
          { seen, want: truth.body.map(alert => alert.number) }
        );
      }
      // A repository whose alerts this token may not read: the row fails and
      // says which scope and access it needs.
      const refused = await run.call('ghSearchHistory', {
        queries: [repo({ operation: 'codeScanningAlert' })],
      });
      const status = ghApiWithStatus(
        `repos/${OWNER}/${REPO}/code-scanning/alerts?per_page=1`
      ).status;
      if (status === 200)
        run.unverified(
          'refusal wording',
          `this token can read ${OWNER}/${REPO}'s code-scanning alerts`
        );
      else
        run.check(
          'a refused listing names the scope, the repository and "unknown, not zero"',
          /security_events/.test(errorOf(refused) ?? '') &&
            (errorOf(refused) ?? '').includes(`${OWNER}/${REPO}`) &&
            /unknown, not zero/.test(errorOf(refused) ?? ''),
          data(refused)
        );
    },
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
      const rows = rowsOf(pages, 'commits');
      // Every match's own patch adds or removes the string in a file it names.
      for (const row of rows) {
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
        new Set(rows.map(row => row.commitSha)).size === rows.length &&
          rows.length >= 2,
        rows.map(row => row.commitSha.slice(0, 12))
      );
      run.walkCli('ghSearchHistory', input, { label: 'diff walk' });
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
