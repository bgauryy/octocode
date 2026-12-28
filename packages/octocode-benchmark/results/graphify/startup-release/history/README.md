# FastAPI refresh and retention

**V3 correctness passed. The speed result is inconclusive.** The two package arms matched clean evidence on all 84 operations, including 78 refreshes. The 42 before/after pairs also had identical evidence and call digests. All 126 processes exited successfully. Both tools passed the Python insertion, removal and reversion controls. Octocode switched the alias to the new definition and retained the preceding definition in the diff. A separate [post-fix replay](final.csv) matched both packages and its own clean references on all 14 operations.

## Measured results

Each timing cell gives median / p95 milliseconds. Differences are candidate minus baseline with paired 95% intervals. The first row pools the nine edit steps over three rounds. Other rows have three paired observations, so p95 is the largest sample. The host's one-minute load ranged from 28.6 to 234.5. All three cold pairs and all three final repeats took longer after the changes. The median over edits fell by 462.7 ms, but both the baseline interval below and the corresponding Graphify interval of −5,422.6 to +491.5 ms include zero.

| Step | Before | After | Graphify | Median difference | p95 difference |
|---|---:|---:|---:|---:|---:|
| edits | 2,706.3 / 23,786.2 | 2,243.6 / 23,143.3 | 2,501.2 / 28,059.6 | -462.7 [-2,132.6, +112.6] | -642.9 [-991.5, +1,422.9] |
| cold | 15,207.4 / 27,090.9 | 25,907.0 / 31,302.2 | 3,563.8 / 26,342.9 | +10,699.6 [+1,349.8, +10,699.6] | +4,211.4 [+1,349.8, +10,699.6] |
| noop | 746.9 / 1,819.5 | 448.2 / 2,188.6 | 744.5 / 1,945.1 | -298.7 [-330.3, +369.1] | +369.1 [-330.3, +369.1] |
| add | 2,706.3 / 11,954.3 | 2,083.5 / 3,356.6 | 4,829.2 / 22,270.4 | -622.8 [-9,870.8, +947.4] | -8,597.6 [-9,870.8, +947.4] |
| edit | 4,348.2 / 4,710.6 | 3,618.8 / 6,380.0 | 1,673.7 / 17,171.5 | -729.3 [-1,091.8, +2,031.8] | +1,669.4 [-1,091.8, +2,031.8] |
| revert | 2,247.7 / 20,330.1 | 2,068.8 / 23,143.3 | 2,501.2 / 23,840.7 | -178.9 [-178.9, +2,813.2] | +2,813.2 [-178.9, +2,813.2] |
| delete | 2,744.9 / 23,786.2 | 2,521.8 / 25,692.3 | 1,742.9 / 11,722.8 | -223.1 [-223.1, +1,906.1] | +1,906.1 [-223.1, +1,906.1] |
| restore | 1,538.4 / 25,838.2 | 1,579.4 / 20,084.3 | 3,645.6 / 77,626.5 | +40.9 [-5,754.0, +148.9] | -5,754.0 [-5,754.0, +148.9] |
| noop2 | 345.0 / 5,646.7 | 341.0 / 15,019.3 | 511.8 / 11,642.3 | -4.0 [-5.7, +9,372.6] | +9,372.6 [-5.7, +9,372.6] |
| move | 2,177.7 / 8,605.0 | 2,243.6 / 11,749.0 | 2,688.8 / 28,059.6 | +66.0 [-100.5, +3,144.0] | +3,144.0 [-100.5, +3,144.0] |
| export | 2,941.4 / 13,924.0 | 2,277.6 / 12,191.3 | 2,293.1 / 5,841.3 | -663.8 [-1,732.7, -211.7] | -1,732.7 [-1,732.7, -211.7] |
| reexport | 2,160.5 / 5,751.4 | 2,538.5 / 6,423.2 | 1,276.8 / 3,177.8 | +378.0 [-5.0, +671.8] | +671.8 [-5.0, +671.8] |
| config | 4,957.0 / 5,139.5 | 2,235.1 / 2,771.1 | 1,758.8 / 4,167.6 | -2,721.9 [-2,904.4, -91.2] | -2,368.4 [-2,904.4, -91.2] |
| settled | 449.6 / 495.7 | 452.6 / 557.7 | 472.1 / 583.1 | +3.0 [-43.1, +108.1] | +62.0 [-43.1, +108.1] |
| repeat | 421.0 / 453.6 | 445.6 / 509.3 | 479.1 / 561.3 | +24.6 [+24.6, +55.7] | +55.7 [+24.6, +55.7] |

### Retained bytes after the final unchanged check

| Median bytes | Before | After | Graphify |
|---|---:|---:|---:|
| Stitched data | 745,353 | 745,350 | 1,200,634 |
| Repository, logical | 14,457,871 | 14,454,635 | 4,156,912 |
| Native snapshots, allocated | 12,689,408 | 9,293,824 | 0 |
| Executable image cache, logical | 322,571,587 | 322,613,752 | 0 |
| All outputs, logical | 338,352,614 | 338,391,501 | 4,156,912 |
| All outputs, allocated | 338,714,624 | 335,368,192 | 4,354,048 |

Native allocated bytes fell by 3,395,584 with a paired interval of −6,393,856 to −3,391,488. Including the executable image, median allocated bytes fell by 3,346,432, but p95 rose by 7,241,728. In round zero the candidate's executable directory used 13,635,584 more allocated bytes. Logical image bytes grew 42,165. The image under the override is a private executable copy. Installed dependencies outside the measured directories, including the Python environment, are excluded from all arms. On each last repeat only the event log grew in either Octocode arm, by 714–719 bytes. No more snapshots or export copies accumulated in those checks. This does not establish a bound on long-term event logs.

The [increase ledger](inventory-increases.csv) lists every positive before/after difference in the measured costs and inventory counters, including per-bucket created and removed file counts. A removal can be cleanup. The ledger flags observations independently of uncertainty. Across edits, p95 RSS increased 19,185,664 bytes. Sampled extra allocation grew by 24,576 at the median and 159,744 at p95. User and system CPU medians held at 0.32 and 0.08 seconds. Changes to retained copies cannot establish device write savings.

### Follow-up verification and decision

The paired run used the [two original study pins](../language-review.md). A wider Rust run then exposed an intermittent missed sharing opportunity. As files settle, the optional stamp section changes size or disappears, which can move the directory offsets. Comparing physical offsets prevented sharing despite identical evidence. The follow-up compares each section by tag, size, digest and bytes at its own offset and records the actual retained file length under the size limit. The deterministic test settles the initial files and leaves the reverted file unsettled. The graph and engine replay passed 1,112 tests.

The [single follow-up run](final.csv) used native SHA-256 `3cb6f58d61a8880a33e1f55a7848422c81a5c8acad7f36a74085b4882f090d10` with the same graph launcher. Native allocated bytes progressed from 4,657,152 after edit to 4,669,440 on revert, 4,677,632 on delete and 4,694,016 on restore. The last repeat used 9,297,920. Keep it separate from timing comparisons. Retain the correctness fixes and verified block reuse. Withhold speed and total-footprint claims. Disable payload sharing if verification, leases, diff preservation or corruption recovery regress. A full fresh publish remains available.

## Design

The exploratory [baseline](pilot/before.csv) and [Graphify](pilot/graphify.csv) used separate runs of three rounds each. The median over 27 edits was 3,103.61 ms for the original package and 3,030.51 ms for Graphify. The largest recurring retained write in the baseline was native snapshot data, about 1.14 MB per edit. The stitched export contributed about 743 KB and its compressed section about 182 KB. The first unchanged check made a hard link to the original export and preserved the document link scan. Allocated export bytes stayed flat. A fresh executable image dominated the first build only.

With that variability, the integrated comparison uses three fresh FastAPI roots and homes per arm. Each of the three arms leads once at each step, rotating on both step and round. That gives 27 edits, 12 unchanged checks and three initial builds per arm. Treat the results as a small experiment on a busy shared host. For times and memory see [before](before.csv), [after](after.csv) and [Graphify](graphify.csv). The paired intervals resample whole rounds using the [study method](../README.md#measurement-design). The regressions include increases even if the interval crosses zero. Each operation launches a new process. Home state and graph outputs persist through the sequence.

- The [runner](../../history.py) hashes every source state. Each package gets a clean reference for each distinct state including changed import resolution. The cold build is its own clean reference. Other states use a fresh root, home and graph. Revisited states reuse their clean comparator. Each clean comparison includes declaration rows, symbols, imports, calls and line witnesses, uses, unresolved rows and reasons, coverage, file status, document links, diagnostics and verification. It excludes run ids, paths to snapshots and performance counters. The reference checks run outside the refresh clock.
- Each package must route a re-export through the selected path alias. The only configuration edit redirects that alias to a same-name decoy. Two subsequent unchanged runs must retain both the corrected destination and the prior destination in the diff. Graphify gets the identical edits. Both tools must add and remove the Python control links and reproduce their directed pairs and cited lines when returning to an earlier state. The clean comparison and previous-export checks apply to Octocode.
- The [inventory](../../inventory.py) distinguishes logical bytes for every path from allocated file blocks charged once per device and inode within each operation. Summing the logical sizes over time double-counts retained data. New retained bytes and growth are a lower bound on writes. Same-length rewrites and discarded temporary data can be invisible. Peak allocated space samples the repo output, home and temporary directory every 100 ms plus both endpoints. Extra space counts only the excess above both endpoints. File system clones can share blocks across inodes. Repository input files and the harness's own logs are excluded.

## Change and limits

The engine still extracts, binds and encodes a fresh snapshot. A source digest filters candidates, then the publication lock protects comparison of the complete retained and staged graph payloads and their input and build identities. The optional file stamp section may differ. Its checksum must verify, and a stamp mismatch requires checking the identical file digest. Only a verified match can replace the staged payload with a hard link. A missing or corrupt candidate or unavailable hard link leaves the full new copy in place. The optimization saves retained blocks on reverts. It still writes the complete staged payload. Each snapshot preserves its own chronological identifier, manifest, reader lease and pruning rules. Damage to a shared file can affect multiple retained snapshots.

Refresh reuses the event log read under the output lock, keeps an unchanged listing on content-only edits and retains rollback copies until publication succeeds. The [refresh regression](../../../../../octocode-graph/tests/refresh.test.mjs) interrupts publication after export replacement and retries against the restored graph and diff. The [native regression](../../../../../octocode-native/crates/tool-graph/src/ast_graph/store/tests/incremental.rs) verifies independent ids, shared immutable bytes, re-export binding and recovery from a damaged retained file. These controls exercise thrown failures and cancellation. A hard process kill or storage failure during a sequence of filesystem renames is outside the test.

## Reproduction

Use the [study environment](../README.md#reproduction) with separate scratch directories. The first invocation writes one history CSV per arm. The loop writes one extension screen per arm.

```sh
"$P" -B "$B/history.py" "$W/paired" before --pin "$W/before.json" --cli "$OLD" --candidate "$W/after.json" "$NEW" --history-only --rounds 3
for arm in before after graphify; do
  pin="$W/before.json"
  cli="$OLD"
  if [ "$arm" = after ]; then
    pin="$W/after.json"
    cli="$NEW"
  fi
  "$P" -B "$B/history.py" "$W/languages" "$arm" --pin "$pin" --cli "$cli" --rounds 0
done
"$P" -B "$B/paired.py" "$W/history-pairs" --history "$W"/paired/*/history.csv
```
