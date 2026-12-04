use octocode_io::cancellation::Cancellation;
use octocode_runtime_base::execution::{ExecutionContext, ExecutionError};
use octocode_runtime_base::id::{ToolFamily, ToolId};
use octocode_runtime_base::response::outcome::DomainResult;
use octocode_runtime_base::response::{pages, read_share};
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
    /// The page an automatic reply bounded by its own requests fills whole
    /// instead of paging ([`octocode_runtime_base::response::page_model::bounded_page`]),
    /// less the same beside the rows; `None` when the caller sized the page
    /// or the call continues saved work.
    pub(super) bounded: Option<usize>,
}

/// The rows one call read, and the page they fill.
pub(super) struct ReadRows {
    pub(super) rows: Vec<DomainResult>,
    pub(super) fills: Fills,
}

/// The page a call's rows were read for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fills {
    /// One page: the caller's or the automatic one.
    OnePage,
    /// Every row is bounded by its own request and holds what it has left
    /// ([`pages::bounded`], none reads on): the reply is whole on the
    /// bounded page when it fits it.
    Bounded,
    /// The rows were read again to fill the bounded page, and every one
    /// finished: the reply is whole on that page.
    BoundedPage,
}

pub(super) fn execute_ordinary_queries(
    tool: ToolId,
    queries: &[CheckedQuery],
    plan: RowsPage,
    dispatcher: &crate::runtime::domain_dispatch::DomainDispatcher,
    context: &ExecutionContext,
) -> Result<ReadRows, ExecutionError> {
    if queries.is_empty() {
        return Ok(ReadRows {
            rows: Vec::new(),
            fills: Fills::OnePage,
        });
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
    // Each local row running at once computes on this host: it counts toward
    // the process budget before any fan-out (here or in the row) is sized.
    let width = batch_width(tool, queries.len());
    let computing = if tool.family() == ToolFamily::Local {
        width
    } else {
        0
    };
    let _rows = (0..computing)
        .map(|_| octocode_engine::cpu::host().enter())
        .collect::<Vec<_>>();
    // The rows' shared GitHub reads are warmed beside them: a row waits for
    // the warm-up only where it reads what it warms.
    let warm = dispatcher.plan_warm(tool, queries);
    std::thread::scope(|scope| {
        if let Some(warm) = &warm {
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
        let rows = match run_batch_cancelled(width, queries, &batch_cancel, |query| {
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
                let echoes = if plan.echoes_dropped {
                    rows.iter()
                        .zip(queries)
                        .map(|(row, query)| read_share::echo_chars(tool, &row.data, query))
                        .fold(0usize, usize::saturating_add)
                } else {
                    0
                };
                let room = |page: usize| {
                    read_share::rows_room(tool, page, queries.len()).saturating_add(echoes)
                };
                let read_again = |open: &[&CheckedQuery], share: usize| {
                    let open_context = &within(Some(share));
                    run_batch_cancelled(
                        batch_width(tool, open.len()),
                        open,
                        &batch_cancel,
                        |query| execute(query, open_context),
                    )
                };
                fill_page(rows, queries, (room(page), share), &read_again).and_then(|mut rows| {
                    // Rows still reading that their requests bound read on
                    // into the bounded page when every one finishes there.
                    let fills = match plan.bounded {
                        Some(bounded)
                            if rows.iter().any(|row| read_share::reads_on(&row.data))
                                && rows
                                    .iter()
                                    .filter(|row| read_share::reads_on(&row.data))
                                    .all(|row| pages::bounded(&row.data)) =>
                        {
                            if fill_bounded(
                                &mut rows,
                                queries,
                                (room(bounded), share),
                                &read_again,
                            )? {
                                Fills::BoundedPage
                            } else {
                                Fills::OnePage
                            }
                        }
                        _ => Fills::OnePage,
                    };
                    Ok(ReadRows { rows, fills })
                })
            }
            _ => Ok(ReadRows {
                fills: bounded_rows(plan.bounded, &rows),
                rows,
            }),
        };
        batch_cancel.cancel();
        filled
    })
}

/// [`Fills::Bounded`] when the automatic reply has a `bounded` page and
/// every row is bounded by its own request and holds what it has left
/// ([`pages::bounded`]; it reads on through no page walk of its own), or
/// holds nothing more (an error or an empty row).
fn bounded_rows(bounded: Option<usize>, rows: &[DomainResult]) -> Fills {
    let holds = |row: &DomainResult| {
        matches!(row.status, Some("error" | "empty"))
            || (!read_share::reads_on(&row.data) && pages::bounded(&row.data))
    };
    if bounded.is_some() && rows.iter().all(holds) {
        Fills::Bounded
    } else {
        Fills::OnePage
    }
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
    (room, share): (usize, usize),
    read: R,
) -> Result<Vec<DomainResult>, ExecutionError>
where
    R: Fn(&[&CheckedQuery], usize) -> Result<Vec<DomainResult>, ExecutionError>,
{
    fill(&mut rows, queries, (room, share), &read, None)?;
    Ok(rows)
}

/// `rows`, as filled for one page, filled again over the wider bounded
/// `room` ([`fill_page`]): kept when every row finishes there, else the rows
/// as filled for one page stand (a row cut wider than its page would split
/// across pages). Whether they were kept.
fn fill_bounded<R>(
    rows: &mut [DomainResult],
    queries: &[CheckedQuery],
    (room, share): (usize, usize),
    read: &R,
) -> Result<bool, ExecutionError>
where
    R: Fn(&[&CheckedQuery], usize) -> Result<Vec<DomainResult>, ExecutionError>,
{
    let mut replaced = Vec::new();
    fill(rows, queries, (room, share), read, Some(&mut replaced))?;
    if rows.iter().any(|row| read_share::reads_on(&row.data)) {
        // Each row's first replacement, restored last, is its one-page read.
        for (at, row) in replaced.into_iter().rev() {
            rows[at] = row;
        }
        return Ok(false);
    }
    Ok(true)
}

/// The water fill of [`fill_page`] in place; each row a read replaces goes
/// to `replaced`, in order, when given.
fn fill<R>(
    rows: &mut [DomainResult],
    queries: &[CheckedQuery],
    (room, mut share): (usize, usize),
    read: &R,
    mut replaced: Option<&mut Vec<(usize, DomainResult)>>,
) -> Result<(), ExecutionError>
where
    R: Fn(&[&CheckedQuery], usize) -> Result<Vec<DomainResult>, ExecutionError>,
{
    loop {
        let filled = rows
            .iter()
            .map(|row| read_share::Filled {
                chars: read_share::published_chars(&row.data).row,
                open: read_share::reads_on(&row.data),
            })
            .collect::<Vec<_>>();
        let Some(wider) = read_share::widened(room, share, &filled) else {
            return Ok(());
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
            finished |= !read_share::reads_on(&row.data);
            let read_before = std::mem::replace(&mut rows[at], row);
            if let Some(replaced) = replaced.as_deref_mut() {
                replaced.push((at, read_before));
            }
        }
        if !finished {
            return Ok(());
        }
        share = wider;
    }
}

/// Runs every query of a batch, at most `width` (`1..=queries.len()`) active
/// workers at once via atomic work stealing. Rows come back in query order;
/// only a fatal `Err(ExecutionError)` or worker panic cancels `cancel` and
/// short-circuits sibling rows, while `Ok(R)` results (including per-query
/// domain errors) let every sibling row finish normally.
pub(super) fn run_batch_cancelled<Q: Sync, R: Send>(
    width: usize,
    queries: &[Q],
    cancel: &BatchCancel,
    execute: impl Fn(&Q) -> Result<R, ExecutionError> + Sync,
) -> Result<Vec<R>, ExecutionError> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let workers = width.clamp(1, queries.len());
    if workers == 1 {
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
    let contain_scope = octocode_engine::contain::current();
    let stop = &cancel.stopped;
    let run_worker = || {
        octocode_engine::contain::adopt(contain_scope.clone(), || {
            octocode_engine::deep_stack::while_stoppable(stop, worker);
        });
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(octocode_io::notice::carried(run_worker));
        }
        run_worker();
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
fn run_batch<Q: Sync, R: Send>(
    width: usize,
    queries: &[Q],
    execute: impl Fn(&Q) -> Result<R, ExecutionError> + Sync,
) -> Result<Vec<R>, ExecutionError> {
    let cancel = BatchCancel::detached();
    run_batch_cancelled(width, queries, &cancel, execute)
}

#[cfg(test)]
mod fill_tests;
#[cfg(test)]
mod order_tests;
