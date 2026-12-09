# Bundled themes

Each file is one theme in the TOML format that `from_toml` reads ([`../src/app/themes/toml_file.rs`](../src/app/themes/toml_file.rs)). The header comment
of each file names where its values come from.

| File | Name | Kind | Source of the values | License of the source |
|---|---|---|---|---|
| `catppuccin-latte.toml` | Catppuccin Latte | light | [catppuccin/palette](https://github.com/catppuccin/palette) `palette.json` | MIT |
| `catppuccin-mocha.toml` | Catppuccin Mocha | dark | [catppuccin/palette](https://github.com/catppuccin/palette) `palette.json` | MIT |
| `dark-2017.toml` | Dark 2017 | dark | [microsoft/vscode-cpptools](https://github.com/microsoft/vscode-cpptools) `Themes/themes/cpptools_dark_vs.json` for the editor colors; [microsoft/vscode](https://github.com/microsoft/vscode) built-in dark defaults for the rest | MIT for the VS Code defaults; the cpptools file's license was not checked |
| `dracula.toml` | Dracula | dark | [dracula/visual-studio-code](https://github.com/dracula/visual-studio-code) `src/dracula.yml` | MIT |
| `github-dark.toml` | GitHub Dark | dark | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) `src/theme.js`, `@primer/primitives` 7.17.1 | MIT |
| `github-light.toml` | GitHub Light | light | [primer/github-vscode-theme](https://github.com/primer/github-vscode-theme) `src/theme.js`, `@primer/primitives` 7.17.1 | MIT |
| `gruvbox-dark.toml` | Gruvbox Dark | dark | [morhetz/gruvbox](https://github.com/morhetz/gruvbox) `colors/gruvbox.vim` | MIT/X11 |
| `monokai.toml` | Monokai | dark | [microsoft/vscode](https://github.com/microsoft/vscode) `extensions/theme-monokai` | MIT for that file; the original palette's license (Wimer Hazenberg, [monokai.pro](https://monokai.pro)) was not confirmed |
| `nord.toml` | Nord | dark | [nordtheme/nord](https://github.com/nordtheme/nord) `src/nord.css`, [nordtheme/visual-studio-code](https://github.com/nordtheme/visual-studio-code) | MIT |
| `one-dark.toml` | One Dark | dark | [atom/atom](https://github.com/atom/atom/tree/master/packages) `one-dark-syntax`, `one-dark-ui` | MIT |
| `solarized-dark.toml` | Solarized Dark | dark | [altercation/solarized](https://github.com/altercation/solarized) `README.md` | MIT |
| `solarized-light.toml` | Solarized Light | light | [altercation/solarized](https://github.com/altercation/solarized) `README.md` | MIT |
| `tokyo-night.toml` | Tokyo Night | dark | [tokyo-night/tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme) | MIT |

## How the keys map to the window

`background` is behind the editor, the diff and text boxes; `panel` is behind the sidebar, the terminal tabs and
the status footer, and is also the terminal's background. `text` is the normal text and `weak_text` the dimmed
text, so both must be readable on `background` and on `panel`. `accent` fills the primary button under white
text, tints the selected row or tab and colors links. `border` is the line between surfaces. `added` and
`removed` color the diff's added and removed lines, drawn translucent. `[terminal]` holds `foreground`,
`background` and the 16 ANSI colors (`black` to `white`, `bright_black` to `bright_white`). `dark` chooses the
built-in theme that fills any key a file leaves out. No other key is accepted: an unknown one makes the file
fail to load. A color is `#rrggbb`.

Every bundled theme keeps `text` at 4.5:1 or more and `weak_text` and white-on-`accent` at 3:1 or more (WCAG
contrast). Where a palette's usual color missed that, the file's header says which color was used instead.
