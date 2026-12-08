# GitHub research: per-question baselines (`20.3.2`)

Recorded per-question metrics for the [30 GitHub research questions](../../questions/github/README.md) on **Claude Code `2.1.339`** (`claude-sonnet-5-5` 1-by-1 isolated runners, `jobs: 1`, `warmup: true`, `2026-12-08`). Full analysis and cached-MCP breakdown: **[COMPARISON.md](../rounds/20.3.2-2026-12-08/COMPARISON.md)**.

| Question | `v20.3.2` (12) wall | `v20.3.2` (12) chars | `v20.3.2` (12) cost | `v19.1.0` (8) wall | `v19.1.0` (8) chars | `v19.1.0` (8) cost | `gh` CLI wall | `gh` CLI chars | `gh` CLI cost | `gh` / `v20 (6)` blind score |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Next.js route-regex result](../../questions/github/Q1.md) | `10.9s` | `4,168` | `$0.0300` | `14.2s` | `6,478` | `$0.0404` | `12.9s` | `2,411` | `$0.0263` | `9` / `9` |
| [Repository discovery and bounded absence](../../questions/github/Q2.md) | `18.0s` | `2,252` | `$0.0388` | `23.9s` | `8,866` | `$0.0640` | `22.9s` | `499` | `$0.0350` | `7` / `5.5` |
| [Flask route history](../../questions/github/Q3.md) | `14.5s` | `4,138` | `$0.0380` | `15.3s` | `7,529` | `$0.0450` | `15.7s` | `3,992` | `$0.0280` | `9` / `9` |
| [Axios redirect implementation across repositories](../../questions/github/Q4.md) | `25.2s` | `12,839` | `$0.0706` | `24.6s` | `15,929` | `$0.0742` | `19.7s` | `5,929` | `$0.0339` | `8` / `6` |
| [Vue hydration diff review](../../questions/github/Q5.md) | `27.7s` | `17,815` | `$0.0790` | `28.7s` | `45,694` | `$0.1221` | `32.2s` | `22,120` | `$0.0790` | `10` / `9` |
| [Express router cross-repository trace](../../questions/github/Q6.md) | `20.4s` | `6,010` | `$0.0477` | `20.7s` | `10,911` | `$0.0606` | `17.6s` | `1,838` | `$0.0240` | `8` / `9` |
| [Zustand's Next.js integration contract](../../questions/github/Q7.md) | `12.7s` | `4,617` | `$0.0334` | `15.3s` | `12,235` | `$0.0521` | `13.7s` | `2,440` | `$0.0244` | `8` / `9` |
| [VS Code keybinding dispatch](../../questions/github/Q8.md) | `19.3s` | `1,198` | `$0.0293` | `17.6s` | `6,460` | `$0.0415` | `16.9s` | `1,788` | `$0.0260` | `8` / `8` |
| [Fastify lifecycle contract](../../questions/github/Q9.md) | `10.2s` | `3,621` | `$0.0298` | `16.3s` | `9,344` | `$0.0439` | `8.9s` | `3,272` | `$0.0186` | `9` / `9` |
| [Axios repository and Node entry chain](../../questions/github/Q10.md) | `15.4s` | `5,100` | `$0.0443` | `20.6s` | `11,488` | `$0.0629` | `22.6s` | `3,652` | `$0.0347` | `8` / `10` |
| [Esbuild JavaScript-to-Go service boundary](../../questions/github/Q11.md) | `21.1s` | `5,040` | `$0.0449` | `29.7s` | `19,170` | `$0.0938` | `16.4s` | `3,697` | `$0.0298` | `10` / `8.5` |
| [Stream and EventEmitter wiring](../../questions/github/Q12.md) | `12.1s` | `2,091` | `$0.0316` | `22.2s` | `10,739` | `$0.0601` | `15.3s` | `2,538` | `$0.0278` | `9` / `7` |
| [Redis security issue and fix PR](../../questions/github/Q13.md) | `16.3s` | `14,065` | `$0.0585` | `22.4s` | `19,757` | `$0.0701` | `29.9s` | `12,163` | `$0.0567` | `10` / `10` |
| [Vitest's dependency on Vite](../../questions/github/Q14.md) | `12.9s` | `4,888` | `$0.0381` | `15.2s` | `6,703` | `$0.0402` | `11.0s` | `726` | `$0.0173` | `9` / `2` |
| [Hono JSX array component PR](../../questions/github/Q15.md) | `19.7s` | `8,946` | `$0.0517` | `19.1s` | `18,221` | `$0.0650` | `23.1s` | `11,356` | `$0.0488` | `9` / `8` |
| [ESLint parser dependency chain](../../questions/github/Q16.md) | `12.0s` | `1,126` | `$0.0276` | `21.2s` | `10,063` | `$0.0549` | `15.7s` | `2,776` | `$0.0261` | `7` / `8` |
| [Next.js fetch request memoization](../../questions/github/Q17.md) | `24.3s` | `8,940` | `$0.0541` | `30.3s` | `12,010` | `$0.0723` | `20.1s` | `7,275` | `$0.0395` | `9` / `10` |
| [Vite dependency-section membership](../../questions/github/Q18.md) | `15.7s` | `2,155` | `$0.0377` | `22.1s` | `7,172` | `$0.0538` | `16.3s` | `2,033` | `$0.0295` | `10` / `10` |
| [Node child-process async and sync paths](../../questions/github/Q19.md) | `29.1s` | `17,269` | `$0.0841` | `29.1s` | `14,106` | `$0.0787` | `26.6s` | `5,196` | `$0.0486` | `9` / `7` |
| [Actions toolkit exec output path](../../questions/github/Q20.md) | `21.3s` | `7,541` | `$0.0537` | `25.9s` | `13,536` | `$0.0733` | `16.2s` | `5,625` | `$0.0333` | `10` / `10` |
| [LangChain createAgent flow and graph](../../questions/github/Q21.md) | `32.9s` | `22,681` | `$0.1040` | `41.6s` | `66,878` | `$0.2103` | `35.4s` | `17,815` | `$0.0851` | `9` / `9` |
| [Axios release-range compare](../../questions/github/Q22.md) | `17.1s` | `13,640` | `$0.0604` | `16.6s` | `9,394` | `$0.0490` | `17.4s` | `7,354` | `$0.0383` | `9` / `9` |
| [Linux write() syscall to VFS dispatch flow](../../questions/github/Q23.md) | `24.0s` | `8,518` | `$0.0676` | `20.2s` | `11,677` | `$0.0684` | `17.5s` | `5,739` | `$0.0402` | `10` / `8.5` |
| [Axios buildFullPath blast radius](../../questions/github/Q24.md) | `17.9s` | `4,412` | `$0.0432` | `19.6s` | `7,789` | `$0.0519` | `24.8s` | `4,394` | `$0.0438` | `8.5` / `6` |
| [Axios PR selected-patch and review thread](../../questions/github/Q25.md) | `17.1s` | `12,275` | `$0.0562` | `21.9s` | `13,596` | `$0.0662` | `25.7s` | `12,519` | `$0.0537` | `8` / `8` |
| [Zustand documentation surface](../../questions/github/Q26.md) | `24.1s` | `3,619` | `$0.0556` | `24.9s` | `5,013` | `$0.0535` | `20.1s` | `3,611` | `$0.0336` | `10` / `9` |
| [React Query public API surface](../../questions/github/Q27.md) | `15.7s` | `4,251` | `$0.0418` | `20.0s` | `4,821` | `$0.0410` | `19.5s` | `4,456` | `$0.0388` | `7.5` / `9.5` |
| [Hermes agent memory management](../../questions/github/Q28.md) | `33.4s` | `35,933` | `$0.1157` | `34.2s` | `47,724` | `$0.1380` | `29.2s` | `11,286` | `$0.0561` | `4.5` / `9` |
| [MCP HTTP transport authorization flow](../../questions/github/Q29.md) | `26.9s` | `21,072` | `$0.0741` | `22.7s` | `17,135` | `$0.0719` | `32.4s` | `14,413` | `$0.0774` | `9` / `9` |
| [Chromium inter-process communication](../../questions/github/Q30.md) | `20.2s` | `6,081` | `$0.0432` | `29.8s` | `13,363` | `$0.0616` | `18.0s` | `4,648` | `$0.0317` | `8` / `6` |
