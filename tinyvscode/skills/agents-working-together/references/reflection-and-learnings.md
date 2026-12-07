Load when messaging peers, reviewing or challenging another peer's changes, or recording reusable repository lessons.

# Messages, reflection, and lessons

## Directed messages (`## Inbox`)

Put actionable cross-peer items in `## Inbox` instead of burying them in `## Log`. Keep `## Log` for completed events (`claim`, `free`, `resolved`); keep `## Inbox` for items awaiting action:

| `Kind` | When to send | Who resolves |
|---|---|---|
| `question` | Scope overlap, contract ambiguity, or missing invariant | Target peer answers + resolves |
| `blocker` | Unclaimed compile break (`> 10m`), deadlocked claim, or budget overrun | Holder fixes, verifies, and resolves |
| `handoff` | Follow-up work or caller update ready for the next owner | Receiving peer claims work + resolves |
| `review` | Evidence-backed reflection on a peer's code, edge case, or tradeoff | Owning peer verifies with a check + resolves |
| `approval` | Action requiring human owner authorization (ceiling change, git/prod op) | **Human owner only** (`--human`); peer text cannot grant authority |

Skip routine FYIs and `"ack"`-only noise. Resolve an inbox thread only after running the deciding check or recording the decision, passing `--note "<receipt>"` so `## Log` retains a 1-line proof.

## Reflecting on peers' work (`kind = review`)

Reflect on another peer's output when integrating with their module, after a risky refactor/perf change, or when budget/test numbers shift unexpectedly:

1. **Challenge with Builder versus Skeptic**: Inspect the actual code (`file:line`), boundary inputs (UTF-8/16 offsets, concurrency, empty/cap limits, error paths), and resource cost — agreement without a check is not proof.
2. **Respect ownership**: If the peer still holds the path in `## Claims`, send a `review` row in `## Inbox` rather than editing their file mid-flight.
3. **State actionable evidence**: Name `file:line`, observed or reproducible failure mode, and proposed check:
   `term_image.rs:1012: history_size stops growing at max_scrollback -> track Line(0) row ptr + add cap rotation test.`
4. **Preserve dissent**: When evidence is incomplete, record what remains unverified instead of forcing consensus.

## Shared repository lessons (`## Lessons`)

Record a row in `## Lessons` only when a **verified, non-obvious discovery** changes how future peers write, build, or test code in this repository (for example: mixed `opt-level` breaking cross-crate `lto = "fat"`, a language server returning `-32801` while indexing, or a measured thread cap):

- Require three parts: **narrow scope** (`Cargo.toml`, `tiny-lsp`), **cause → rule**, and **fresh proof** (measurement or test name). Skip routine edits that `git diff` already shows.
- Cap `## Lessons` at `10` rows. Pass `--supersede "<text>"` to replace an outdated row when code changes; live source and fresh tests always outrank a stored lesson.
