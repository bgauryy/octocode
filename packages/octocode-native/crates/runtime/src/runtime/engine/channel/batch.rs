use octocode_io::cancellation::Cancellation;
use octocode_runtime_base::execution::{ExecutionContext, ExecutionError};
use octocode_runtime_base::id::{ToolFamily, ToolId};
use octocode_runtime_base::response::outcome::DomainResult;
use octocode_runtime_base::response::read_share;
use octocode_runtime_base::security::CheckedQuery;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Batch-scoped child cancellation linked to the parent request's
/// [`Cancellation`]. Fatal row failures (`Err(ExecutionError)` or worker panics)
/// cancel this child token so sibling rows and `run_warm` abort immediately
/// without mutating the parent request token on ordinary completion.
pub(super) struct BatchCancel {
    cancellation: Cancellation,
    stopped: Arc<AtomicBool>,
    relay: Option<tokio::task::JoinHandle<()>>,
}

impl BatchCancel {
    pub(super) fn new(parent: &Cancellation, handle: Option<&tokio::runtime::Handle>) -> Self {
        let cancellation = Cancellation::new();
        let stopped = Arc::new(AtomicBool::new(
            octocode_engine::deep_stack::caller_stopped(),
        ));
        if parent.is_cancelled() {
            stopped.store(true, Ordering::Release);
            cancellation.cancel();
            return Self {
                cancellation,
                stopped,
                relay: None,
            };
        }
        let relay = handle.map(|handle| {
            let parent = parent.clone();
            let child = cancellation.clone();
            let child_stopped = Arc::clone(&stopped);
            handle.spawn(async move {
                tokio::select! {
                    biased;
                    () = parent.cancelled() => {
                        child_stopped.store(true, Ordering::Release);
                        child.cancel();
                    }
                    () = child.cancelled() => {
                        child_stopped.store(true, Ordering::Release);
                    }
                }
            })
        });
        Self {
            cancellation,
            stopped,
            relay,
        }
    }

    #[cfg(test)]
    pub(super) fn detached() -> Self {
        Self {
            cancellation: Cancellation::new(),
            stopped: Arc::new(AtomicBool::new(
                octocode_engine::deep_stack::caller_stopped(),
            )),
            relay: None,
        }
    }

    pub(super) fn cancellation(&self) -> &Cancellation {
        &self.cancellation
    }

    pub(super) fn cancel(&self) {
        self.stopped.store(true, Ordering::Release);
        self.cancellation.cancel();
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
}

impl Drop for BatchCancel {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.cancellation.cancel();
        if let Some(relay) = self.relay.take() {
            relay.abort();
        }
    }
}

/// How many queries of one batch run at once: read-only rows fan out per
/// query (capped at `host_cores()` for local tools); mutating and
/// self-scheduled tools stay ordered. Each row's own parallel work (its walk,
/// its reads) sizes itself from the process CPU budget
/// ([`octocode_engine::cpu`]), which every local
/// row counts toward while it runs, so concurrent rows and concurrent calls
/// split the cores instead of stacking full pools. Measured on a 5-query
/// localSearch batch over the native crates (12 cores, optimized build): one
/// thread per query with full pools 114 ms and 86 peak threads, three workers
/// 116 ms / 58, two 118 ms / 44, one walk at a time 130 ms / 29, so the rows
/// stay concurrent and only the per-walk pools shrink. Splitting the cores
/// (2 walkers each) against the same build with full pools: 708 vs 710 ms
/// median, 22 vs 72 peak threads; rounding the share up changed nothing.
pub(super) fn batch_width(id: ToolId, queries: usize) -> usize {
    if !id.supports_concurrent_queries() {
        1
    } else if id.family() == ToolFamily::Local {
        queries.clamp(1, octocode_engine::cpu::host_cores())
    } else {
        queries.max(1)
    }
}

/// The page one call's rows fill.
#[derive(Clone, Copy, Debug)]
pub(super) struct RowsPage {
    /// Response chars the rows share: the call's page less what the
    /// envelope publishes beside them; `None` or 0 when nothing pages.
    pub(super) page: Option<usize>,
    /// The response's first page drops the fields that repeat its queries
    /// ([`octocode_runtime_base::response::pages::drop_echoes`]), so rows
    /// that fill the page together share that room too.
    pub(super) echoes_dropped: bool,
}

pub(super) fn execute_ordinary_queries(
    tool: ToolId,
    queries: &[CheckedQuery],
    plan: RowsPage,
    dispatcher: &crate::runtime::domain_dispatch::DomainDispatcher,
    context: &ExecutionContext,
) -> Result<Vec<DomainResult>, ExecutionError> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let page = plan.page.filter(|page| *page > 0);
    // Each row's share of the response page its output must fit.
    let share = page.map(|page| read_share::row_window(tool, page, queries.len()));
    let batch_cancel = BatchCancel::new(&context.cancellation, Some(&dispatcher.handle));
    let within = |share: Option<usize>| ExecutionContext {
        cancellation: batch_cancel.cancellation().clone(),
        response_window: share,
        ..context.clone()
    };
    let batch_context = &within(share);
    let width = batch_width(tool, queries.len());
    // Dispatch `lspSearch` batches directly on the Tokio runtime inside one
    // `block_on` with bounded async concurrency (`buffered(width)`), avoiding
    // per-query OS thread spawns and outer `local_cpu::Computing` guards across
    // LSP IPC waits while preserving exact ordering, cancellation, and notices.
    if tool == ToolId::LspSearch {
        let rows = execute_lsp_batch(queries, width, dispatcher, batch_context, &batch_cancel);
        batch_cancel.cancel();
        return rows;
    }
    // Each active local worker holds a `Computing` guard only while it is
    // still running rows, dropping it immediately when it finishes so straggler
    // rows and `fill_page` rounds reclaim freed CPU share.
    let local_cpu = tool.family() == ToolFamily::Local;
    // The rows' shared GitHub reads are warmed beside them: a row waits for
    // the warm-up only where it reads what it warms.
    let warm = dispatcher.plan_warm(tool, queries);
    std::thread::scope(|scope| {
        if let Some(warm) = warm.as_ref() {
            let stop = Arc::clone(&batch_cancel.stopped);
            scope.spawn(octocode_io::notice::carried(move || {
                octocode_engine::deep_stack::while_stoppable(&stop, || {
                    dispatcher.run_warm(warm, batch_context);
                });
            }));
        }
        let execute = |query: &CheckedQuery, row_context: &ExecutionContext| {
            dispatcher.execute(tool, query, row_context, warm.as_ref())
        };
        let rows =
            match run_batch_cancelled_with_cpu(width, queries, &batch_cancel, local_cpu, |query| {
                execute(query, batch_context)
            }) {
                Ok(rows) => rows,
                Err(error) => {
                    batch_cancel.cancel();
                    return Err(error);
                }
            };
        let filled = match (page, share) {
            (Some(page), Some(share))
                if read_share::fill_together(tool)
                    && (queries.len() > 1 || plan.echoes_dropped) =>
            {
                // The rows are measured with the members that repeat their
                // queries, which the page they fill drops: a reply that fits
                // its page as published is read whole.
                let room = |rows: &[DomainResult]| {
                    let echoes = if plan.echoes_dropped {
                        rows.iter()
                            .zip(queries)
                            .map(|(row, query)| read_share::echo_chars(tool, &row.data, query))
                            .fold(0usize, usize::saturating_add)
                    } else {
                        0
                    };
                    read_share::rows_room(tool, page, queries.len()).saturating_add(echoes)
                };
                let read_again = |open: &[&CheckedQuery], share: usize| {
                    let open_context = &within(Some(share));
                    run_batch_cancelled_with_cpu(
                        batch_width(tool, open.len()),
                        open,
                        &batch_cancel,
                        local_cpu,
                        |query| execute(query, open_context),
                    )
                };
                fill_page(
                    rows,
                    queries,
                    share,
                    room,
                    |row| read_share::published_chars(&row.data).row,
                    read_again,
                )
            }
            _ => Ok(rows),
        };
        batch_cancel.cancel();
        filled
    })
}

/// Runs a `ToolId::LspSearch` batch directly on `dispatcher.handle` using
/// bounded async concurrency (`futures_util::stream::iter(...).buffered(width)`)
/// inside a single `block_on`, avoiding per-query OS thread spawns and outer
/// `local_cpu::Computing` guards across LSP IPC waits while preserving exact
/// query order, cancellation, panic containment, and notice/progress scopes.
fn execute_lsp_batch(
    queries: &[CheckedQuery],
    width: usize,
    dispatcher: &crate::runtime::domain_dispatch::DomainDispatcher,
    context: &ExecutionContext,
    cancel: &BatchCancel,
) -> Result<Vec<DomainResult>, ExecutionError> {
    use futures_util::StreamExt;
    let concurrency = width.clamp(1, queries.len());
    let contain_scope = octocode_engine::contain::current();
    octocode_engine::contain::adopt(contain_scope, || {
        octocode_engine::deep_stack::while_stoppable(&cancel.stopped, || {
            dispatcher.handle.block_on(async {
                if queries.len() == 1 {
                    if cancel.is_cancelled() {
                        return Err(ExecutionError::Cancelled);
                    }
                    let row = dispatcher.execute_lsp_row_async(&queries[0], context).await;
                    if row.is_err() {
                        cancel.cancel();
                    }
                    return row.map(|row| vec![row]);
                }
                let first_error = std::cell::Cell::<Option<ExecutionError>>::new(None);
                let mut stream = futures_util::stream::iter(queries.iter().map(|query| {
                    let first_error = &first_error;
                    async move {
                        if cancel.is_cancelled() {
                            return Err(ExecutionError::Cancelled);
                        }
                        let result = dispatcher.execute_lsp_row_async(query, context).await;
                        if let Err(error) = result {
                            if !matches!(error, ExecutionError::Cancelled)
                                && first_error.get().is_none()
                            {
                                first_error.set(Some(error));
                            }
                            cancel.cancel();
                        }
                        result
                    }
                }))
                .buffered(concurrency);
                let mut rows = Vec::with_capacity(queries.len());
                while let Some(result) = stream.next().await {
                    match result {
                        Ok(row) => rows.push(row),
                        Err(error) => {
                            if !matches!(error, ExecutionError::Cancelled)
                                && first_error.get().is_none()
                            {
                                first_error.set(Some(error));
                            }
                            cancel.cancel();
                            return Err(first_error.take().unwrap_or(error));
                        }
                    }
                }
                if let Some(error) = first_error.take() {
                    return Err(error);
                }
                if cancel.is_cancelled() {
                    return Err(ExecutionError::Cancelled);
                }
                Ok(rows)
            })
        })
    })
}

/// Fills the `room` the rows of one call share like water, from `rows` read
/// with an equal `share` each: while the rows that finished leave room
/// ([`read_share::widened`]), the rows still reading are read again with the
/// wider share (`read`, which cuts each again from its kept view). Each round
/// either finishes a row or ends the fill, so it reads each row at most once
/// per row of the batch.
fn fill_page<R>(
    mut rows: Vec<DomainResult>,
    queries: &[CheckedQuery],
    mut share: usize,
    room: impl FnOnce(&[DomainResult]) -> usize,
    mut measure: impl FnMut(&DomainResult) -> usize,
    read: R,
) -> Result<Vec<DomainResult>, ExecutionError>
where
    R: Fn(&[&CheckedQuery], usize) -> Result<Vec<DomainResult>, ExecutionError>,
{
    // Counting room can publish each row twice to measure query echoes.
    // A complete page has nothing to widen, even if it drops echoes.
    if !rows.iter().any(|row| read_share::reads_on(&row.data)) {
        return Ok(rows);
    }
    let room = room(&rows);
    // Only settled rows spend room in `widened`. They never change again.
    let mut price = |row: &DomainResult| {
        let open = read_share::reads_on(&row.data);
        read_share::Filled {
            chars: if open { 0 } else { measure(row) },
            open,
        }
    };
    let mut filled = rows.iter().map(&mut price).collect::<Vec<_>>();
    loop {
        let Some(wider) = read_share::widened(room, share, &filled) else {
            return Ok(rows);
        };
        let open = filled
            .iter()
            .enumerate()
            .filter_map(|(at, row)| row.open.then_some(at))
            .collect::<Vec<_>>();
        let again = read(
            &open.iter().map(|at| &queries[*at]).collect::<Vec<_>>(),
            wider,
        )?;
        let mut finished = false;
        for (at, row) in open.into_iter().zip(again) {
            filled[at] = price(&row);
            finished |= !filled[at].open;
            rows[at] = row;
        }
        if !finished {
            return Ok(rows);
        }
        share = wider;
    }
}

/// Runs every query of a batch, at most `width` (`1..=queries.len()`) active
/// workers at once via atomic work stealing. Rows come back in query order;
/// only a fatal `Err(ExecutionError)` or worker panic cancels `cancel` and
/// short-circuits sibling rows, while `Ok(R)` results (including per-query
/// domain errors) let every sibling row finish normally. When `local_cpu` is
/// true, each worker holds its own [`octocode_engine::cpu::Computing`] guard
/// and drops it immediately upon completion so fast workers free CPU share
/// for stragglers.
fn run_batch_cancelled_with_cpu<Q: Sync, R: Send>(
    width: usize,
    queries: &[Q],
    cancel: &BatchCancel,
    local_cpu: bool,
    execute: impl Fn(&Q) -> Result<R, ExecutionError> + Sync,
) -> Result<Vec<R>, ExecutionError> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let workers = width.clamp(1, queries.len());
    if workers == 1 {
        let _computing = local_cpu.then(|| octocode_engine::cpu::host().enter());
        let stop = &cancel.stopped;
        let contain_scope = octocode_engine::contain::current();
        return octocode_engine::contain::adopt(contain_scope, || {
            octocode_engine::deep_stack::while_stoppable(stop, || {
                let mut rows = Vec::with_capacity(queries.len());
                for query in queries {
                    if cancel.is_cancelled() {
                        return Err(ExecutionError::Cancelled);
                    }
                    match catch_unwind(AssertUnwindSafe(|| execute(query))) {
                        Ok(Ok(row)) => rows.push(row),
                        Ok(Err(error)) => {
                            cancel.cancel();
                            return Err(error);
                        }
                        Err(_) => {
                            cancel.cancel();
                            return Err(ExecutionError::WorkerFailed);
                        }
                    }
                }
                Ok(rows)
            })
        });
    }

    let execute = &execute;
    let next_index = AtomicUsize::new(0);
    let first_error: OnceLock<ExecutionError> = OnceLock::new();
    let slots = (0..queries.len())
        .map(|_| Mutex::new(None))
        .collect::<Vec<Mutex<Option<R>>>>();
    let record_error = |error: ExecutionError| {
        let _: &ExecutionError = first_error.get_or_init(|| error);
        cancel.cancel();
    };
    let worker = || {
        loop {
            if first_error.get().is_some() || cancel.is_cancelled() {
                break;
            }
            let index = next_index.fetch_add(1, Ordering::Relaxed);
            if index >= queries.len() {
                break;
            }
            match catch_unwind(AssertUnwindSafe(|| execute(&queries[index]))) {
                Ok(Ok(row)) => {
                    *slots[index].lock().unwrap_or_else(PoisonError::into_inner) = Some(row);
                }
                Ok(Err(error)) => {
                    record_error(error);
                    break;
                }
                Err(_) => {
                    record_error(ExecutionError::WorkerFailed);
                    break;
                }
            }
        }
    };

    // Outer query workers may block on singleflight condvars (`WHOLE_FILES`)
    // or disk locks while inner file-search steps dispatch data-parallel work
    // onto `octocode_engine::cpu::POOL`. Running outer query fan-out on
    // dedicated scoped OS threads keeps `cpu::POOL` strictly non-blocking so
    // outer condvar waits can never starve inner `cpu::run_parallel` tasks.
    // Acquire one `Computing` guard per worker up front (no startup race) and
    // move each into its worker so fast workers drop their guard immediately on
    // exit, returning CPU share to stragglers.
    let contain_scope = octocode_engine::contain::current();
    let stop = &cancel.stopped;
    let mut guards: Vec<Option<octocode_engine::cpu::Computing<'static>>> = (0..workers)
        .map(|_| local_cpu.then(|| octocode_engine::cpu::host().enter()))
        .collect();
    let run_worker = |computing: Option<octocode_engine::cpu::Computing<'static>>| {
        let _computing = computing;
        octocode_engine::contain::adopt(contain_scope.clone(), || {
            octocode_engine::deep_stack::while_stoppable(stop, worker);
        });
    };
    std::thread::scope(|scope| {
        let inline = guards.pop().flatten();
        for guard in guards {
            scope.spawn(octocode_io::notice::carried(move || run_worker(guard)));
        }
        run_worker(inline);
    });

    if let Some(&error) = first_error.get() {
        cancel.cancel();
        return Err(error);
    }
    if cancel.is_cancelled() {
        return Err(ExecutionError::Cancelled);
    }
    let mut rows = Vec::with_capacity(queries.len());
    for slot in slots {
        match slot.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Some(row) => rows.push(row),
            None => return Err(ExecutionError::WorkerFailed),
        }
    }
    Ok(rows)
}

#[cfg(test)]
pub(super) fn run_batch_cancelled<Q: Sync, R: Send>(
    width: usize,
    queries: &[Q],
    cancel: &BatchCancel,
    execute: impl Fn(&Q) -> Result<R, ExecutionError> + Sync,
) -> Result<Vec<R>, ExecutionError> {
    run_batch_cancelled_with_cpu(width, queries, cancel, false, execute)
}

#[cfg(test)]
fn run_batch<Q: Sync, R: Send>(
    width: usize,
    queries: &[Q],
    execute: impl Fn(&Q) -> Result<R, ExecutionError> + Sync,
) -> Result<Vec<R>, ExecutionError> {
    let cancel = BatchCancel::detached();
    run_batch_cancelled_with_cpu(width, queries, &cancel, true, execute)
}

#[cfg(test)]
mod fill_tests;
#[cfg(test)]
mod order_tests;
