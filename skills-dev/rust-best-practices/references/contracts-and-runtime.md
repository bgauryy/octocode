# Contracts, TCB and runtime efficiency

Load when designing or reviewing trust boundaries, protocol parsing, locks, persistence or hot-path allocations. These rules generalize Rattle's explicit TCB/contract discipline and runtime audits without changing workspace-specific build gates.

## Contracts and TCB boundaries

- **Parse at the boundary:** Convert `serde_json::Value` and wire frames into typed structs/enums on entry. Never index provider-specific JSON deep in business logic or branch on English error substrings (`err.to_string().contains(...)`); return a typed error enum for every failure callers distinguish.
- **Make invalid states unrepresentable:** Wrap validated invariants in opaque newtypes with private fields (`ConfinedPath`, `FileRevision`, `RpcId`) rather than passing raw `PathBuf`/`String` or Unicode sentinel strings.
- **Minimize and harden the TCB:** Treat path confinement, crypto/signatures, permission evaluation, secret redaction and sandboxes as an explicit Trusted Computing Base:
  - Inspect `symlink_metadata` directly (`NotFound` = absent); never call `Path::exists()` before stat (a dangling symlink returns `false` and can downgrade verification).
  - Prefer `openat` with `O_NOFOLLOW`/`O_DIRECTORY` over userspace path walks followed by path-based opens.
  - Serialize structured security files (`TOML`/`JSON`) with typed encoders (`toml::to_string`), never Rust `{:?}` formatting.
  - Wrap every secret buffer, auth token and signing scalar in `Zeroizing`/`Zeroize`; never enforce security invariants with `debug_assert!` alone (stripped in release).
- **Verify contracts, never weaken them:** Pair example tests with deterministic seeded property tests (zero extra crates) for TCB invariants (streaming chunk-invariance, permission monotonicity, canonical/small-order crypto checks, path-confinement fuzzing). Fix failures by strengthening the code or caller contract, never by relaxing assertions or adding bypass flags.

## Locks, I/O and persistence

- **Never hold locks across blocking I/O or waits:** Drop `Mutex`/`RwLock` guards before subprocess `spawn()`/`wait()`, network reads or DB `fsync` commits. Holding shared turn state across `child.wait()` deadlocks cancellation; when writers must still serialize commits, use a dedicated write mutex separate from the reader-visible state lock. Prefer `Condvar` wakeups over fixed `20–50 ms` `thread::sleep` polling loops, and deny `clippy::mem_forget` so `Drop`/`Zeroizing` guards cannot be leaked.
- **One snapshot per compound step:** Acquire `Arc<T>` state once per operation (e.g., streaming tail-check + redaction) instead of re-acquiring locks or issuing per-chunk `stat(2)` syscalls; two lookups can observe different snapshots.
- **Avoid write-lock amplification:** In embedded stores (`redb`), run a read transaction first (`begin_read`) and open `begin_write` only when mutations are needed. Keep full-table JSON deserialization out of exclusive write transactions.
- **Bound incremental crash logs:** Use append-only framed logs or batched persistence for multi-step runs rather than rewriting and double-`fsync`ing the full growing turn suffix on every step ($O(K^2)$ disk I/O).

## Hot-path allocations and caches

- **Zero-alloc no-match fast paths:** Check `text.contains(key)` / `automaton.is_match(text)` before `replace`/`replace_all`, and return `Cow<'_, str>` or mutate in place only on match.
- **Count without allocating:** Measure encoded wire sizes with a zero-alloc counting `io::Write` or recursive byte counter, not `serde_json::to_string(v).len()` or `to_vec(v)?.len()`.
- **Avoid per-call hashing and recompilation:** Key in-memory policy maps by canonical typed keys instead of serializing + hashing on every check; batch-compile `GlobSet`/regex sets once on restore rather than per item ($O(N^2)$).
- **Preserve prefix and size caches:** Reuse cached size stamps across checks, cache serialized request payloads across unchanged retries, and ensure worker/subagent tool lists register the same prompt-cache breakpoints as the parent.
- **Watch `opt-level = "z"` hot crates:** When release builds optimize globally for size, benchmark selective `[profile.release.package.<hot>] opt-level = 2` on tight CPU loops (rasterizers, shapers, Wasm interpreters) against the binary size budget.
- **Remember `panic = "abort"`:** Do not rely on `std::panic::catch_unwind` for fault isolation in release builds that set `panic = "abort"`.
