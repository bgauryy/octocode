# Launch and stealth

Launch flags apply only when starting a fresh Chrome process (`"reused": true` keeps existing flags — call `cleanup` or switch `port`).

```bash
octocode-browser-tools /raw open --headless --port 9222 --url "<url>"          # headless isolated default (1280x720)
octocode-browser-tools /raw open --port 9222 --url "<url>"                     # visible isolated profile (/raw default)
octocode-browser-tools /raw open --profile Default --port 9222 --chromePath "<Chromium>"   # unlocked Chromium/Brave profile
octocode-browser-tools /raw open --headless --proxyServer "socks5://127.0.0.1:1080"
```

- **WebMCP on fresh launches**: Every fresh launch includes `--enable-features=WebMCP` (Chrome 150+); `launch.enableFeatures` appends to that switch ([typed `open.launch` fields](coverage-trace-flags.md#typed-openlaunch-flags)).
- **Proxy & window flags**: Example proxy configuration: `dist/engine/octocode-browser-tools.vpn.example.json`. Window size sets outer dimensions; pair with `open.emulation` for mobile viewport/DPR/touch.
- **Profiles vs personal Chrome**: `launch.profile` (`--profile <dir>`) works only on quit, unlocked profiles of Chromium, Chrome for Testing, Canary, or Brave; Google Chrome 136+ [ignores `--remote-debugging-port` on its default data dir](https://developer.chrome.com/blog/remote-debugging-port). For running personal Chrome, use `open` with `defaultBrowser: true, acknowledge: true` ([tabs-and-policy.md](tabs-and-policy.md#default-user-browser-and-attach)) or copy approved domain cookies with `open.cookies` ([intents.md](intents.md#auth-and-browser-mode-choice)).
- **Provider stealth**: for a provider's own stealth, proxies and CAPTCHA handling, `open` with `remote` attaches to its browser instead of launching one; see [Remote browser](tabs-and-policy.md#remote-browser-remote). Local launch flags, proxy and `connection.stealth` do not apply to it.

## Stealth (`connection.stealth: true`)

Native Chrome settings are the default. Opt-in `stealth` (`undercover.mjs`) applies CDP-only overrides with zero injected page scripts:

- Strips `HeadlessChrome` from User-Agent and UA Client Hints across pages, workers, and HTTP headers; expands headless screen bounds to cover the window; and keeps `document.hasFocus()` `true`.
- Follows custom `--userAgent` OS hints (Windows, macOS, Linux, Android, iOS, Chrome OS) consistently while keeping `navigator.platform` aligned between pages and workers so changing it never splits a worker from its page.
- Runs 12 isolated-world self-checks (`webdriver`, headless markers, UA/UA-CH, worker parity, screen, focus, plugins, languages, notifications); software WebGL renderers (SwiftShader/llvmpipe) emit `STEALTH_WARN` rather than fake strings.

| Mode | Behavior |
| --- | --- |
| `--stealth --new-tab <url>` | Opens `about:blank`, applies overrides, verifies, then navigates. |
| `--stealth` on existing tab | Reloads under overrides and verifies (`--no-reload` skips reload and emits `STEALTH_RELOAD_SKIPPED`). |
| `--no-stealth` | Explicit native mode (mutually exclusive with `--stealth`). |

Scope limits: `window.open` / `target="_blank"` child windows start with native UA until attached with `stealth`, service workers are outside page attachment, and engine-level probes can still fingerprint headless rendering. Smoke checks: `check` `stealth-check` and `affiliates-stealth-check`. Next: [recovery.md](recovery.md).
