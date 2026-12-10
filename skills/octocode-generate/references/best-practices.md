Load when an unresolved product, architecture or quality decision needs external guidance. This is a targeted lookup, not a mandatory survey for every project.

# Find practices that fit the product

1. Name the decision and affected journey: who needs which outcome, on which runtime/device, under what failure or workload? Separate requirements from assumptions. Search for a deciding fact, not an unbounded list of “best practices.”
2. Start with the selected framework/platform's official docs at the intended release. Use web search for current guidance; use [Octocode research](research.md) for the actual template, implementation, dependencies and consumers. A recommendation in docs and a feature present in the starter are different claims.
3. Compare only when the choice remains open. Use `octocode-brainstorming` when installed for competing approaches, their strongest objection and deciding evidence; use its light path for a small decision. A single flag or documented default needs one lookup, not a research campaign.
4. Check applicability: supported release versus main/preview, runtime/host limits, prerequisites, accessibility, license, service cost and removal cost. “Modern,” stars and recent commits do not establish product fit or maintenance quality. Search relevant migration/deprecation notes and unresolved issues that could overturn the choice.
5. Record the adopted decision, source/ref and a feature-linked observable check in the PRD. Note a rejected alternative only when it explains a real tradeoff. Reuse this evidence until its inputs change. Do not create another document for a few source links.
6. Verify implementation through [build quality](build-quality.md). A source can establish an API or documented behavior; performance, responsiveness, compatibility and working user journeys need measurements or execution on the intended artifact. Keep unsupported claims and unavailable targets explicit.

## Search the relevant surface

| Decision | Primary starting points | Turn the finding into |
|---|---|---|
| User navigation, forms and recovery | [W3C form notifications](https://www.w3.org/WAI/tutorials/forms/notifications/), platform interaction guidance and the chosen router | A complete entry → action → feedback → recovery journey; [design](design.md) for visual UI |
| Public search discovery or loading/interaction delay | Google Search Central and web.dev through [web quality](web-quality.md) | Delivered HTML/link checks, a measured critical path and realistic device/network budgets |
| Reactive data, caches and concurrent changes | Framework data docs and HTTP semantics through [state/caching](state-and-caching.md) | Ownership, invalidation, identity isolation, race and retry checks |
| API/service correctness and lifecycle | Runtime/framework release docs, [OWASP REST guidance](https://cheatsheetseries.owasp.org/cheatsheets/REST_Security_Cheat_Sheet.html), [backend quality](backend-quality.md) | Contract, access, state-change, dependency-failure and shutdown checks |
| Rust architecture or crate choice | Release-matched crate docs/examples through [Rust starters](stacks-rust.md) | Small justified dependencies/features, async/blocking boundaries and executable service/library contracts |
| CLI or interactive terminal UX | Library docs and [terminal quality](terminal-quality.md) | Pipe-compatible output or interactive recovery, with actual terminal/PTY evidence |
| Native/mobile/desktop behavior | Official platform and framework guides through [app starters](stacks-apps.md) | Target-specific permissions, lifecycle, packaging and device/host checks |

Read external skills as design/reference material only. Loading or installing their tooling, telemetry, paid services or deployment steps still requires the existing task's authorization. If a source is inaccessible, use another primary surface or record the unresolved fact; never replace missing evidence with a claim of verification.
