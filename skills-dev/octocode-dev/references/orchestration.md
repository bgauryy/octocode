# Orchestration

Beyond `<repo>/AGENTS.md` ("Many agents, one tree"):
- **Lanes**: disjoint tool dirs (`crates/tool-<family>/src/<tool>/`), not defects (2/dir->1 agent). Peer leads agree split first, free files via msg (1 crate/time). Cross-cutting breaks run alone until `"green"`+gates.
- **1 build/round**: fixers run `OCTOCODE_LANE=<lane> dev test:dev --crate <name> -- <filter>`. Owner regens, builds once, pins (`dev pin`: path+sha256), runs `dev gates`. Retests use pin (always security). Gate fails return w/ failing line.
- **Briefs**: owned+neighbor dirs, repro+baseline, return (`file:line`, change, before->after, tests, leftovers); evidence, not conclusions.
- **Load**: lower `CARGO_BUILD_JOBS` on RAM pressure. Rising `deps: N entries` ([cargo](../docs/RUST_BUILDS.md#cargo-builds))->owner runs `dev prune:rust` idle.
- **Procs**: wait PID (`while kill -0 "$pid" 2>/dev/null; do sleep 30; done`), not `pgrep -f`. Stop own PIDs; report rest:
```bash
ps axeww -o pid=,command= | grep -E 'OCTOCODE_LANE=<lane>( |$)' | cut -c1-160
ps -axo pid,ppid,etime,command | awk '$2 == 1' | grep -E 'octocode|node|tmux|cargo'
```
- **Peer break**: name only; don't fix.
