# GitHub research: per-question baselines (`20.3.2`)

Recorded per-question metrics and simultaneous 3-way blind `claude-opus-5-5` quality scores (`first` + `swap`) for the [30 GitHub research questions](../../questions/github/README.md) on **Claude Code `2.1.339`** (`claude-sonnet-5-5` 1-by-1 isolated runners, `jobs: 1`, `warmup: true`, `2026-12-08`). Full analysis and cached-MCP breakdown: **[COMPARISON.md](../rounds/20.3.2-2026-12-08/COMPARISON.md)**.

| Question | `v20.3.2` (12) score | `v20.3.2` (12) wall | `v20.3.2` (12) chars | `v20.3.2` (12) cost | `v19.1.0` (8) score | `v19.1.0` (8) wall | `v19.1.0` (8) chars | `v19.1.0` (8) cost | `gh` CLI score | `gh` CLI wall | `gh` CLI chars | `gh` CLI cost | `v20` (`github` 6) score / cost |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| [Next.js route-regex result](../../questions/github/Q1.md) | `10` | `10.9s` | `4,168` | `$0.0300` | `9` | `14.2s` | `6,478` | `$0.0404` | `10` | `12.9s` | `2,411` | `$0.0263` | `9` / `$0.0341` |
| [Repository discovery and bounded absence](../../questions/github/Q2.md) | `8` | `18.0s` | `2,252` | `$0.0388` | `8` | `23.9s` | `8,866` | `$0.0640` | `8` | `22.9s` | `499` | `$0.0350` | `5.5` / `$0.0276` |
| [Flask route history](../../questions/github/Q3.md) | `8` | `14.5s` | `4,138` | `$0.0380` | `9` | `15.3s` | `7,529` | `$0.0450` | `8` | `15.7s` | `3,992` | `$0.0280` | `9` / `$0.0361` |
| [Axios redirect implementation across repositories](../../questions/github/Q4.md) | `8` | `25.2s` | `12,839` | `$0.0706` | `6` | `24.6s` | `15,929` | `$0.0742` | `8` | `19.7s` | `5,929` | `$0.0339` | `6` / `$0.0722` |
| [Vue hydration diff review](../../questions/github/Q5.md) | `9` | `27.7s` | `17,815` | `$0.0790` | `10` | `28.7s` | `45,694` | `$0.1221` | `10` | `32.2s` | `22,120` | `$0.0790` | `9` / `$0.0793` |
| [Express router cross-repository trace](../../questions/github/Q6.md) | `9.5` | `20.4s` | `6,010` | `$0.0477` | `9` | `20.7s` | `10,911` | `$0.0606` | `7.5` | `17.6s` | `1,838` | `$0.0240` | `9` / `$0.0495` |
| [Zustand's Next.js integration contract](../../questions/github/Q7.md) | `9` | `12.7s` | `4,617` | `$0.0334` | `8` | `15.3s` | `12,235` | `$0.0521` | `8` | `13.7s` | `2,440` | `$0.0244` | `9` / `$0.0328` |
| [VS Code keybinding dispatch](../../questions/github/Q8.md) | `8` | `19.3s` | `1,198` | `$0.0293` | `8.5` | `17.6s` | `6,460` | `$0.0415` | `9.5` | `16.9s` | `1,788` | `$0.0260` | `8` / `$0.0450` |
| [Fastify lifecycle contract](../../questions/github/Q9.md) | `9` | `10.2s` | `3,621` | `$0.0298` | `9` | `16.3s` | `9,344` | `$0.0439` | `9` | `8.9s` | `3,272` | `$0.0186` | `9` / `$0.0312` |
| [Axios repository and Node entry chain](../../questions/github/Q10.md) | `9` | `15.4s` | `5,100` | `$0.0443` | `9` | `20.6s` | `11,488` | `$0.0629` | `8` | `22.6s` | `3,652` | `$0.0347` | `10` / `$0.0526` |
| [Esbuild JavaScript-to-Go service boundary](../../questions/github/Q11.md) | `7` | `21.1s` | `5,040` | `$0.0449` | `8` | `29.7s` | `19,170` | `$0.0938` | `10` | `16.4s` | `3,697` | `$0.0298` | `8.5` / `$0.0695` |
| [Stream and EventEmitter wiring](../../questions/github/Q12.md) | `8` | `12.1s` | `2,091` | `$0.0316` | `8` | `22.2s` | `10,739` | `$0.0601` | `9` | `15.3s` | `2,538` | `$0.0278` | `7` / `$0.0249` |
| [Redis security issue and fix PR](../../questions/github/Q13.md) | `10` | `16.3s` | `14,065` | `$0.0585` | `10` | `22.4s` | `19,757` | `$0.0701` | `10` | `29.9s` | `12,163` | `$0.0567` | `10` / `$0.0491` |
| [Vitest’s dependency on Vite](../../questions/github/Q14.md) | `9` | `12.9s` | `4,888` | `$0.0381` | `2` | `15.2s` | `6,703` | `$0.0402` | `8.5` | `11.0s` | `726` | `$0.0173` | `2` / `$0.0204` |
| [Hono JSX array component PR](../../questions/github/Q15.md) | `8` | `19.7s` | `8,946` | `$0.0517` | `9` | `19.1s` | `18,221` | `$0.0650` | `9` | `23.1s` | `11,356` | `$0.0488` | `8` / `$0.0389` |
| [ESLint parser dependency chain](../../questions/github/Q16.md) | `9` | `12.0s` | `1,126` | `$0.0276` | `8` | `21.2s` | `10,063` | `$0.0549` | `8` | `15.7s` | `2,776` | `$0.0261` | `8` / `$0.0253` |
| [Next.js fetch request memoization](../../questions/github/Q17.md) | `10` | `24.3s` | `8,940` | `$0.0541` | `9` | `30.3s` | `12,010` | `$0.0723` | `10` | `20.1s` | `7,275` | `$0.0395` | `10` / `$0.0633` |
| [Vite dependency-section membership](../../questions/github/Q18.md) | `10` | `15.7s` | `2,155` | `$0.0377` | `10` | `22.1s` | `7,172` | `$0.0538` | `10` | `16.3s` | `2,033` | `$0.0295` | `10` / `$0.0328` |
| [Node child-process async and sync paths](../../questions/github/Q19.md) | `9` | `29.1s` | `17,269` | `$0.0841` | `7` | `29.1s` | `14,106` | `$0.0787` | `9` | `26.6s` | `5,196` | `$0.0486` | `7` / `$0.0547` |
| [Actions toolkit exec output path](../../questions/github/Q20.md) | `10` | `21.3s` | `7,541` | `$0.0537` | `10` | `25.9s` | `13,536` | `$0.0733` | `10` | `16.2s` | `5,625` | `$0.0333` | `10` / `$0.0512` |
| [LangChain createAgent flow and graph](../../questions/github/Q21.md) | `8` | `32.9s` | `22,681` | `$0.1040` | `8` | `41.6s` | `66,878` | `$0.2103` | `8` | `35.4s` | `17,815` | `$0.0851` | `9` / `$0.1416` |
| [Axios release-range compare](../../questions/github/Q22.md) | `10` | `17.1s` | `13,640` | `$0.0604` | `7` | `16.6s` | `9,394` | `$0.0490` | `9` | `17.4s` | `7,354` | `$0.0383` | `9` / `$0.0573` |
| [Linux write() syscall to VFS dispatch flow](../../questions/github/Q23.md) | `7.5` | `24.0s` | `8,518` | `$0.0676` | `9` | `20.2s` | `11,677` | `$0.0684` | `10` | `17.5s` | `5,739` | `$0.0402` | `8.5` / `$0.0590` |
| [Axios buildFullPath blast radius](../../questions/github/Q24.md) | `9` | `17.9s` | `4,412` | `$0.0432` | `10` | `19.6s` | `7,789` | `$0.0519` | `9` | `24.8s` | `4,394` | `$0.0438` | `6` / `$0.0476` |
| [Axios PR selected-patch and review thread](../../questions/github/Q25.md) | `8` | `17.1s` | `12,275` | `$0.0562` | `9` | `21.9s` | `13,596` | `$0.0662` | `8` | `25.7s` | `12,519` | `$0.0537` | `8` / `$0.0544` |
| [Zustand documentation surface](../../questions/github/Q26.md) | `9.5` | `24.1s` | `3,619` | `$0.0556` | `2.5` | `24.9s` | `5,013` | `$0.0535` | `9.5` | `20.1s` | `3,611` | `$0.0336` | `9` / `$0.0457` |
| [React Query public API surface](../../questions/github/Q27.md) | `8` | `15.7s` | `4,251` | `$0.0418` | `6.5` | `20.0s` | `4,821` | `$0.0410` | `8` | `19.5s` | `4,456` | `$0.0388` | `9.5` / `$0.0426` |
| [Hermes agent memory management](../../questions/github/Q28.md) | `9` | `33.4s` | `35,933` | `$0.1157` | `7` | `34.2s` | `47,724` | `$0.1380` | `5` | `29.2s` | `11,286` | `$0.0561` | `9` / `$0.0877` |
| [MCP HTTP transport authorization flow](../../questions/github/Q29.md) | `8` | `26.9s` | `21,072` | `$0.0741` | `7` | `22.7s` | `17,135` | `$0.0719` | `9` | `32.4s` | `14,413` | `$0.0774` | `9` / `$0.0669` |
| [Chromium inter-process communication](../../questions/github/Q30.md) | `7.5` | `20.2s` | `6,081` | `$0.0432` | `6` | `29.8s` | `13,363` | `$0.0616` | `8` | `18.0s` | `4,648` | `$0.0317` | `6` / `$0.0522` |
