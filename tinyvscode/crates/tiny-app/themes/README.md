# Bundled themes

Built-in color themes shipped with `tinyeditor` (parsed by [`../src/app/themes/toml_file.rs`](../src/app/themes/toml_file.rs)). Custom `.toml` and imported VS Code `*-color-theme.json` files in `~/.tinyeditor/themes/` use the same color roles.

| File | Theme name | Mode | Upstream palette |
|---|---|---|---|
| `catppuccin-latte.toml` | Catppuccin Latte | Light | [catppuccin/palette](https://github.com/catppuccin/palette) |
| `catppuccin-mocha.toml` | Catppuccin Mocha | Dark | [catppuccin/palette](https://github.com/catppuccin/palette) |
| `dark-2017.toml` | Dark 2017 | Dark | [microsoft/vscode](https://github.com/microsoft/vscode) |
| `dracula.toml` | Dracula | Dark | [dracula/visual-studio-code](https://github.com/dracula/visual-studio-code) |
| `github-dark.toml` | GitHub Dark | Dark | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) |
| `github-light.toml` | GitHub Light | Light | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) |
| `gruvbox-dark.toml` | Gruvbox Dark | Dark | [morhetz/gruvbox](https://github.com/morhetz/gruvbox) |
| `monokai.toml` | Monokai | Dark | [microsoft/vscode](https://github.com/microsoft/vscode) |
| `nord.toml` | Nord | Dark | [nordtheme/nord](https://github.com/nordtheme/nord) |
| `one-dark.toml` | One Dark | Dark | [atom/atom](https://github.com/atom/atom) |
| `solarized-dark.toml` | Solarized Dark | Dark | [altercation/solarized](https://github.com/altercation/solarized) |
| `solarized-light.toml` | Solarized Light | Light | [altercation/solarized](https://github.com/altercation/solarized) |
| `tokyo-night.toml` | Tokyo Night | Dark | [tokyo-night/tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme) |

## Theme keys

- **Surfaces and text:** `dark` (`true` or `false`), `background` (editor and diff backdrop), `panel` (sidebar, terminal tabs, and status footer), `text`, `weak_text`, `accent` (primary buttons, active selection, links), and `border`.
- **Diffs and status:** `added`, `removed`, and optional `modified` (`#rrggbb` hex values); `added`, `removed` and `modified` are also the success, error and warning tones of status pills and banners.
- **Agent:** optional `ai`, the agent's own color (its thinking wave, and with `accent` the blue-to-violet shimmer of work in progress); unset, the terminal's magenta.
- **Terminal (`[terminal]`):** `foreground`, `background`, and the 16 ANSI colors (`black` through `white` and `bright_black` through `bright_white`).

Every bundled theme enforces WCAG contrast floors (`>= 4.5:1` for primary text and `>= 3.0:1` for secondary text and accent badges).
