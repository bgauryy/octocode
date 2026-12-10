# Tiny Agent tool acceptance scenarios

Run in an isolated `TINYEDITOR_HOME` and explicit disposable `.code-workspace`, with the release binary built using `--features scripted`. Keep provider credentials in their existing credential store. Never configure a test MCP server in the user's normal profile.

Record binary SHA-256, platform, model, public prompts/tool arguments/results, elapsed time, usage when supplied, and screenshots. Do not export private thinking or credentials. Run each scenario through the real chat; component checks supplement rather than replace these outcomes.

| Scenario | Deciding result |
|---|---|
| Parent and research worker search | Same regex/case/whole-word result, appropriate live-vs-disk source; includes/excludes and files/count modes disclose incomplete coverage |
| Worker capability boundary | Context payload has no tools; research payload omits edits/bash/debug; forged denied call has no effect; research without editor fails explicitly |
| Granted MCP/skill read | Discover revision, grant one exact call, execute it; changed arguments/revision and parent denial refuse execution |
| Worktree evidence | A patch exceeding the former 256 KiB cap is complete and readable after sandbox cleanup; no parent checkout changes |
| Named codemod | Save a selected bundle with passing fixtures; list/inspect it; run pinned digest; stale digest and failed fixture rejected; workspace application remains separate |
| OCR | Recognize real fixture on a supported host; page with snapshot; change source between pages; old snapshot still returns exact old lines; invalid/missing snapshot fails clearly |
| Plans and tasks | Save three stable steps with a shared task reference, complete one shared dependency, leave one plan step pending; get/reopen retains plan and projects current shared status |
| Task integrity | Failed claims leave board unchanged; nonowner updates fail; stale whole-board replacement fails; completed dependency makes downstream task ready |
| Compaction | A generated summary claiming all work complete cannot replace the persisted pending plan or erase evidence references |
| Ask | Narrow and wide layout; choice, custom text and cancel; active-chat switching; delivery exactly once to originating request |
| Editor operations | Whole-file create, checked overwrite, stale revision conflict; LSP diagnostics/navigation/refactor preview; debugger start/stack/step/current generation/stop |

Focused Rust tests live beside their owning modules. Run through the monorepo build-slot wrapper, with `OCTOCODE_LANE` set, then build the affected interface and exercise actual calls. Windows OCR needs a Windows run; unsupported hosts must omit its callable schema.

The implementation evidence and remaining gaps belong in the RFC's validation section. Do not mark a scenario passed merely because the model says it succeeded: compare tool results, artifacts and UI state.

Replay the public tool-receipt gate with `python3 tinyvscode/benchmark/check-agent-tools-rfc.py <public-chat.json>`. It requires successful MCP and skill worker trail events as well as completion status; marker words in a worker’s answer alone are insufficient. Export only public messages, tool calls/results and plan/tool UI events, excluding thought/reasoning events. Preserve the binary hash and measured platform beside the transcript.
