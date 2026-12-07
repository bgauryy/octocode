Load when running heavy builds/tests/benchmarks, handling compile errors in another peer's files, changing shared contracts, or coordinating structural waves.

# Slots and build protocols

## Resource slots (`## Slots`)

Unthrottled parallel builds thrash CPU cores, swap memory, and invalidate startup/latency benchmarks.

1. **Repository wrapper first**: If the workspace ships its own machine-wide slot wrapper (such as `build-slot.cjs` with `OCTOCODE_LANE`), use it for every compiler/test run and mirror non-build gates in `## Slots`.
2. **Built-in FIFO slot runner**: Otherwise wrap heavy commands in `workboard.mjs slot`, which queues tickets fairly, reaps crashed PIDs, updates `## Slots` in the board, and splits core thread counts (`CARGO_BUILD_JOBS`, `NEXTEST_TEST_THREADS`, `RUST_TEST_THREADS`, `RAYON_NUM_THREADS`) across `--max`:
   ```bash
   node <skill-folder>/scripts/workboard.mjs slot --file <board.md> --peer <host/lane> --kind build --max 2 -- cargo test -p my-crate
   node <skill-folder>/scripts/workboard.mjs slot --file <board.md> --peer <host/lane> --kind bench --max 1 --quiet -- cargo bench
   node <skill-folder>/scripts/workboard.mjs slot --file <board.md> --peer <host/lane> --kind regen --max 1 -- yarn codegen
   ```
   Pass `--quiet` for timing, profiling, or UI smoke runs so execution waits until `build` has `0` active holders.

## Overlapping paths and broken builds

- **Claim by module or directory** (`crates/tiny-lsp/`, `src/terminal/{mod,view}.rs`). For shared glue files (`app.rs`, `Cargo.toml`), wait for `free` or name exact symbols in `Intent` after checking with the holder in `## Inbox`.
- **Broken build outside your claimed paths**:
  1. Check `## Claims` to identify the holder; **do not edit or repair unclaimed files**.
  2. Wait `3` minutes and retry your focused check.
  3. After `10` minutes, post an inbox `blocker`:
     ```bash
     node <skill-folder>/scripts/workboard.mjs msg --file <board.md> --from <me> --to <holder> --kind blocker --msg "<file:line> fails (<code/symbol>); holding <crate> check"
     ```
  4. Touch an abandoned file only when the human owner explicitly authorizes a minimal unblock, then log exact `file:line` edits.

## Contracts, structural waves, and final gates

- **Changing `## Contracts`**: Post callers in `## Inbox` (`handoff` or `question`), claim provider + all callers together, compile in one step, and update the `## Contracts` row before releasing.
- **In-place waves**: One coordinator claims the wave modules, peers release and hold edits until `"wave done"`, and module paths stay re-exported so callers need zero edits.
- **Final gates**: Workers run focused crate tests while claims exist; one lead runs full gates under `--kind bench --quiet` once `## Claims` and `blocker` rows in `## Inbox` are empty.
