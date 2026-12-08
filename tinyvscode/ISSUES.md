VS Code’s core frustration boils down to a growing structural mismatch: it was architected as a single-user, single-threaded-extension Electron text editor, and it is now being forced to operate as a distributed operating system for parallel AI agents.

Across GitHub issue trackers, developer forums, and engineering post-mortems from AI-native forks (like Cursor and Windsurf), user complaints fall into two tightly linked categories: foundational editor pain points and next-generation agentic bottlenecks.
   
VibeStack - AI Productivity Lab
1. The Most Common General Issues in VS Code

Even before factoring in autonomous agents, everyday developers consistently push for improvements in five core areas:

    Shared Extension Host & Unbounded Memory Leaks: All extensions share a single Node.js Extension Host process per window. One misbehaving extension—or language servers like tsserver, Pylance, or Rust-Analyzer on a large monorepo—can starve every other extension and consume 8–15+ GB of RAM with no native per-extension memory caps or automatic garbage-collection pressure relief.
     (Even experimental native ports like the Go-based TypeScript 7.0 preview have hit severe memory leak bugs where disabling the extension fails to reclaim leaked background processes until a hard restart.)
       
    GitHub+ 1

    Remote-SSH & Container Fragility: Remote development remains one of VS Code’s highest-friction areas. Connecting to resource-constrained VMs via Remote-SSH regularly triggers MainThread 100% CPU spikes and Out-Of-Memory (OOM) crashes (code: -536870904), particularly since background AI indexing and Agent Host processes began spinning up automatically on remote servers.
     Zombie .vscode-server processes, glibc/musl binary misdetection, and recursive installation loops frequently force developers to manually kill -9 server processes over raw SSH.
       
    GitHub+ 1

    Electron Multi-Window Footprint & Terminal Lag: Opening multiple workspaces spawns duplicate Electron renderer trees, file watchers, and language servers, quickly saturating RAM on mid-range hardware. Additionally, high-throughput terminal output and heavy themes frequently trigger DOM/GPU renderer stutters.
       
    DEV Community

    UI & Configuration Bloat: Over a decade of feature additions has resulted in thousands of overlapping settings.json keys, cluttered context menus, keybinding collisions across extensions, and intrusive notifications/walkthroughs that degrade out-of-the-box ergonomics.

    Marketplace Fragmentation & Extension Supply-Chain Security: Microsoft restricts its official Marketplace (and proprietary extensions like Pylance or Remote-SSH) from being used by third-party forks, forcing the ecosystem onto Open VSX. Worse, VS Code extensions run with virtually unrestricted user-level OS permissions—lacking granular sandboxing for filesystem, network, or environment variables—leading to repeated supply-chain attacks ("evil twin" extensions and worms exfiltrating AWS keys, .env secrets, and browser data).
       
    The Hacker News

2. Where VS Code Struggles with Agentic Development & Sub-Agents

Microsoft has rapidly re-architected VS Code—most notably decoupling agents from the UI via the standalone Agent Host Protocol (AHP) (introduced around v1.145–1.148), adding native sub-agent delegation, and deprecating the legacy Extension-Host "Local harness".
 However, pushing true multi-agent workflows exposes deep architectural bottlenecks that explain why competitors still maintain full forks of VS Code's core:   
Windows Forum
Agentic Requirement	Current Bottleneck in VS Code	What Needs to Improve
Speculative Code Validation (LSP Isolation)	Language servers read from open TextModel buffers in a single workspace. If a sub-agent tests a multi-file edit in memory, it pollutes the user's active LSP (causing duplicate symbol errors in Go/Rust or broken references). Forks like Cursor had to hack hidden Electron "Shadow Workspaces" just to let background agents lint code—often pegging CPUs at 100%.	Headless, Copy-on-Write LSP Multiplexing: Native APIs allowing sub-agents to query diagnostics, ASTs, and type-checkers against virtual branches in-memory without spinning up duplicate gigabyte-heavy language servers or interrupting the human's cursor.
Parallel Sub-Agent Filesystem & Runtime Isolation	VS Code relies on Git worktrees to isolate parallel agents. However, worktrees don't isolate uncommitted files, heavy ignored folders (node_modules, build caches), localhost ports, lockfiles, or local databases. Running 4–5 agents concurrently causes massive disk duplication, build-cache thrashing, and false-positive test failures from port collisions.	Ephemeral Micro-Sandboxes: Native integration with lightweight OS/container primitives (copy-on-write filesystems like APFS/OverlayFS + isolated network namespaces) so 10 sub-agents can build and run tests simultaneously on the same port without disk bloat or state collision.
Resource Governance & Process Quotas	Spawning 5 sub-agents can trigger 5 parallel cargo test, tsc, or pytest runs alongside multiple MCP servers and headless browser instances. VS Code has no native resource scheduler to throttle agent-spawned child processes, quickly locking up the host OS.	IDE-Level cgroups / QoS Scheduling: Built-in CPU, RAM, and disk I/O budgets specifically for the Agent Host and its child processes, prioritizing human UI responsiveness and automatically queuing heavy compilation tasks across sub-agents.
Sub-Agent Orchestration & Observability	Sub-agent chats in VS Code are largely read-only inspection views tethered to a parent coordinator. Furthermore, sub-agent configurations aren't cleanly portable across harnesses (Copilot vs. Claude vs. Codex), and parallel bursts frequently trip API rate limits (HTTP 429s) or suffer silent context-compaction amnesia.	Interactive DAG Orchestration & Shared Memory: Steerable sub-agent trees (pause, inject feedback mid-flight, or roll back a single sub-agent's tool call), unified cross-provider agent definitions, centralized rate-limit/token governors, and structured shared memory instead of lossy prompt compaction.
Deterministic Terminal & Shell Execution	Agents rely on VS Code's terminal shell integration to detect when a command finishes and read exit codes. Custom prompts (zsh, Powerlevel10k, oh-my-zsh), interactive pagers (less, git diff), or prompts waiting for [y/N] input routinely cause agents to hang indefinitely on "Running command in terminal...".	Headless Structured Execution Environments: Moving agents off fragile interactive pseudo-terminals (PTYs) onto clean, non-interactive execution runners with structured stdout/stderr streaming, automatic pager suppression, timeout enforcement, and native interactive prompt interception.
Multi-Agent Merge & Verification UX	Generating code with 5 parallel agents takes seconds; verifying and merging 5 diverging worktree branches back into your main workspace shifts a massive cognitive and conflict-resolution bottleneck onto the human developer.	Semantic Multi-Branch Reconciliation: Three-way+ semantic diffing tools designed for agent changesets, paired with automated runtime verification gates (requiring sub-agents to prove passing integration checks and zero regressions before surfacing a review).
The Core Takeaway

Microsoft’s shift to the Agent Host architecture solves session persistence—letting agents survive window closes or run across SSH tunnels.
 What VS Code still lacks is kernel-like resource virtualization: giving multiple sub-agents isolated, zero-overhead views of the filesystem, language servers, network ports, and hardware budgets so they can compile, test, and fail safely in parallel without melting the developer's machine or corrupting their active editor state.   
DevOps.com