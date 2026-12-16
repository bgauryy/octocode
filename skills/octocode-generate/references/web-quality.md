Load for web interfaces during design and verification. Public discovery, private applications and static sites have different needs; apply relevant rows only. Record decisions and checks in the PRD or their split design/plan sections. Sources checked 2026-12-04; verify guidance for the chosen stack when it decides an unresolved issue.

# Web journeys, discovery and performance

## Navigation and forms

Map entry URLs, navigation hierarchy, the current location, primary action, success destination and recovery. Define route parameters and which filters, sort or pagination belong in the URL so links, refresh and Back/Forward preserve meaning. Keep transient UI state local. Use real anchors with meaningful destinations for navigation and buttons for actions; preserve new-tab behavior. Do not ship placeholder `#` links or controls that only look functional.

Specify direct deep-link entry, access checks, return after sign-in, not-found behavior and focus/scroll after navigation. Test those paths on the built server, including narrow navigation. Prefetch based on likely navigation and connection cost; eager loading of every route or row is not a universal optimization.

Forms need labels, suitable input types/autocomplete, visible constraints, preserved input on failure and a clear success result. Validate on the server as well as the client. Exercise keyboard/touch, invalid input, slow submission, repeat clicks and network failure; define safe retry or duplicate prevention for mutations. Connect these cases to [state and caching](state-and-caching.md).

## Search and linking

Classify routes as public/indexable, public/non-indexable or authenticated. For indexable routes, choose server rendering, prerendering or client rendering deliberately; inspect delivered HTML and rendered content. Google's renderer can execute JavaScript, but an empty shell can delay discovery and does not work for every crawler.

Define meaningful page titles/descriptions, canonical URLs where needed, crawlable internal links and real HTTP status/redirect behavior. Review robots/noindex rules and sitemap needs for the actual content; structured data is conditional on a supported content type and must match visible facts. Do not invent reviews, ratings or other claims for markup. `robots.txt` controls crawling, not access or reliable exclusion from indexing; protect private content with authentication.

Check internal destinations, broken assets, canonicals and environment-specific base URLs in the production artifact. Keep preview/test indexing policy distinct from intended public production policy. Local checks establish technical readiness; they do not prove indexing or ranking, and do not authorize deployment or Search Console submission.

## Two critical paths

The **critical user journey** reaches the intended outcome; the **critical rendering path** gets useful content onto the screen. Trace initial HTML → blocking styles/scripts → main content/media → usable controls, then trace the interaction's handler, data wait and next paint. Use a network waterfall and performance trace to locate the delay before choosing an optimization.

Keep the main content discoverable early, reduce unnecessary JavaScript and sequential fetches, and defer nonessential widgets/media. Do not lazy-load the likely LCP image; size responsive images and reserve media space to avoid shifts. Load only needed fonts/weights and use fallbacks. Split heavy optional code and avoid blocking input with long tasks; add workers, virtualization or memoization when the workload or measurements justify them.

Plan realistic device/network conditions, initial and repeat visits, and interaction traces. Google's current good Core Web Vitals thresholds are LCP ≤2.5 s, INP ≤200 ms and CLS ≤0.1 at the 75th percentile, evaluated separately for mobile and desktop. Record project budgets and the measurements behind them. A navigation-only Lighthouse run cannot measure INP; TBT is a diagnostic proxy, not a field result. No production traffic means field performance remains unverified; do not add telemetry without authorization.

## Prove the build

After the normal gates, use the framework's documented production build and local preview/start command. A dev server can hide production routing, asset paths, hydration and caching problems. Exercise the critical journey through that artifact, open deep routes directly, refresh and use history; check console/network failures, missing assets and unexpected redirects.

Verify applicable SEO outputs, real interaction states, cache behavior and visual checks against the same build. Run critical-path end-to-end tests per [the test rule](toolchain-lint-test.md#test); do not add tests for every decorative detail. For HTTP APIs verify the contract; for packages verify documented imports/exports in a consumer; for mobile/desktop use the target build and available simulator/device.

Record tool commands, build identity, device/viewport, data/cache conditions and results. An unavailable production preview, browser or hosted service remains a named unchecked scope. Re-run affected checks after a fix; preserve the evidence distinction between local measurements and deployed behavior.

## Primary sources

| Decision | Source |
|---|---|
| Navigation links and public discovery | Google [crawlable links](https://developers.google.com/search/docs/crawling-indexing/links-crawlable), [JavaScript SEO](https://developers.google.com/search/docs/crawling-indexing/javascript/javascript-seo-basics), [technical guidance](https://developers.google.com/search/docs/fundamentals/get-started) |
| Forms and recovery | web.dev [validation](https://web.dev/learn/forms/validation) and [form testing](https://web.dev/learn/forms/testing) |
| Rendering and interaction performance | web.dev [critical path](https://web.dev/learn/performance/understanding-the-critical-path), [LCP](https://web.dev/articles/optimize-lcp), [INP](https://web.dev/articles/optimize-inp), [Web Vitals](https://web.dev/articles/vitals) |
| Framework-specific navigation | The selected router's current docs; for Next.js, [linking and navigating](https://nextjs.org/docs/app/getting-started/linking-and-navigating). Confirm behavior against the installed version and production mode. |
