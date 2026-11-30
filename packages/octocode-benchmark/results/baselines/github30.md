# GitHub 30: per-question baselines

Stored per-question numbers for every arm that answered the [30 GitHub questions](../../questions/github/README.md). A new Octocode version is compared against these rows, question by question ([METHOD.md](../../METHOD.md#compare-a-new-version)). Do not rerun these arms.

| Column | Source | Run | Judge |
|---|---|---|---|
| v20 | `results/github30-v20-2026-10-29/metrics.json` | 2026-10-29, Octocode 20.2.0 CLI (binary SHA-256 `30c301e0…a073`, commit `cb94ad744` plus uncommitted tree), 1 pass, Sonnet 5.5 runner | Opus 5.5, blind beside gh-lean |
| gh-lean | same folder, `baseline-gh-lean/` and `gh-lean-p1-Q*.jsonl` | answers 2026-10-09 (campaign `lean-vs-mcp-114934-2026-10-09`), 1 pass, Sonnet 5.5 runner | same Opus 5.5 judge, blind beside v20 |
| v18, gh | `results/overview/per_question_summary.json` | 2026-08-07, Octocode v18.1.1 local build, 3 passes (values are 3-pass means) | gpt-5.5; each baseline judged in its own pair with v18, so v18's score is its mean across the pairs |

Characters are model-in plus model-out per question. Correctness is 0–10. Raw answers are kept for v20 and gh-lean only.

| Q | v20 chars | v20 correct | gh-lean chars | gh-lean correct | v18 chars | v18 correct | gh chars | gh correct |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Q1 | 4,160 | 10 | 2,759 | 10 | 14,697 | 9.78 | 19,773 | 10 |
| Q2 | 8,710 | 10 | 1,607 | 9 | 19,159 | 10 | 731 | 9.67 |
| Q3 | 9,465 | 9 | 6,775 | 10 | 9,586 | 10 | 7,921 | 10 |
| Q4 | 29,302 | 9 | 6,775 | 7 | 26,201 | 9.22 | 131,764 | 8 |
| Q5 | 26,241 | 9 | 23,548 | 8 | 48,933 | 9.56 | 151,486 | 9.33 |
| Q6 | 14,005 | 10 | 2,117 | 9 | 14,593 | 8.67 | 42,905 | 10 |
| Q7 | 11,338 | 10 | 4,298 | 9 | 8,761 | 9.89 | 9,072 | 10 |
| Q8 | 4,525 | 10 | 2,502 | 10 | 14,574 | 10 | 23,947 | 10 |
| Q9 | 13,738 | 10 | 4,180 | 10 | 16,399 | 9.67 | 55,362 | 9 |
| Q10 | 16,713 | 10 | 5,263 | 7 | 12,246 | 9.89 | 13,200 | 9 |
| Q11 | 15,675 | 9 | 7,859 | 9 | 25,508 | 9.89 | 93,021 | 10 |
| Q12 | 4,047 | 10 | 5,671 | 10 | 17,036 | 9.56 | 82,360 | 9.33 |
| Q13 | 18,705 | 10 | 8,572 | 10 | 19,547 | 10 | 10,644 | 7.33 |
| Q14 | 9,091 | 10 | 3,167 | 10 | 7,596 | 9.89 | 10,390 | 10 |
| Q15 | 10,311 | 10 | 5,467 | 10 | 7,378 | 9.89 | 4,893 | 10 |
| Q16 | 4,152 | 10 | 3,527 | 10 | 10,731 | 9.78 | 23,578 | 9.67 |
| Q17 | 9,700 | 10 | 9,242 | 5 | 15,109 | 8.22 | 232,760 | 7 |
| Q18 | 8,895 | 10 | 2,923 | 10 | 12,772 | 9.56 | 12,178 | 10 |
| Q19 | 17,361 | 10 | 7,236 | 10 | 16,525 | 9.33 | 179,627 | 10 |
| Q20 | 14,780 | 10 | 7,634 | 7 | 15,816 | 10 | 48,996 | 10 |
| Q21 | 44,166 | 9 | 17,939 | 8 | 65,468 | 6.25 | 297,100 | 10 |
| Q22 | 27,576 | 7 | 4,615 | 10 | 53,622 | 8.22 | 12,611 | 10 |
| Q23 | 10,723 | 10 | 9,429 | 10 | 17,085 | 7.78 | 212,408 | 7.33 |
| Q24 | 14,482 | 10 | 6,465 | 10 | 16,067 | 9.78 | 70,767 | 7.33 |
| Q25 | 18,143 | 9 | 13,919 | 9 | 15,775 | 8.67 | 17,807 | 8.33 |
| Q26 | 6,632 | 9 | 3,823 | 9 | 16,594 | 8.33 | 66,256 | 9 |
| Q27 | 6,662 | 9 | 4,416 | 6 | 7,930 | 9.22 | 8,780 | 9.67 |
| Q28 | 46,834 | 8 | 11,801 | 6 | 62,423 | 7.22 | 1,472,374 | 9.33 |
| Q29 | 25,221 | 10 | 25,567 | 8 | 41,495 | 9.56 | 100,557 | 9.33 |
| Q30 | 16,343 | 10 | 8,243 | 9 | 33,689 | 9.89 | 32,215 | 9.67 |
