# Bundled fonts

`tinyeditor` embeds four compact font subsets (`86 KiB` total) in [`src/typeface.rs`](../../src/typeface.rs), replacing `egui`'s `1.35 MiB` default font bundle while keeping crisp UI text, monospace code, icons, and provider badges.

| File | Coverage | Upstream source | License |
|---|---|---|---|
| `Inter-UI.ttf` | Inter Regular (Latin, punctuation, arrows, macOS key glyphs, GPOS kerning) | [rsms/inter v4.1](https://github.com/rsms/inter/releases/tag/v4.1) | SIL OFL 1.1 ([LICENSE-Inter.txt](LICENSE-Inter.txt)) |
| `Hack-code.ttf` | Hack Regular v3.003 (Latin-1 and code punctuation) | `epaint_default_fonts` | MIT & Bitstream Vera ([LICENSE-Hack.txt](LICENSE-Hack.txt)) |
| `codicon-ui.ttf` | Subset of [VS Code Codicons](https://github.com/microsoft/vscode-codicons) used in `src/icons.rs` and `src/file_icons.rs` | `@vscode/codicons` | CC BY 4.0 ([LICENSE-codicons.txt](LICENSE-codicons.txt)) |
| `providers.ttf` | Monochrome provider marks (Claude, Codex, Cursor, Gemini, Google, xAI) from [Lobe Icons](https://github.com/lobehub/lobe-icons) | `build-provider-font.py` | MIT ([LICENSE-providers.txt](LICENSE-providers.txt)) |

Scripts outside these subsets (CJK, Cyrillic, Arabic, Hebrew, color emoji) resolve automatically at runtime from system fonts through `src/fonts/`, streaming only the single requested face. Box-drawing, block, Braille, and Powerline glyphs render procedurally in the terminal view.

## Regenerate subsets

Requires `fonttools` (`pip install fonttools`):

```sh
# Inter UI subset
python3 -m fontTools.subset Inter-Regular.ttf --output-file=Inter-UI.ttf \
  --unicodes='U+0020-007E,U+00A0-017F,U+0192,U+02C6-02DD,U+2010-2027,U+2030-203A,U+2044,U+20AC,U+2116,U+2122,U+2190-2195,U+21B5,U+2212,U+2215,U+2318,U+2325,U+2303,U+21E7,U+232B,U+238B,U+25B2-25C0,U+25CF,U+FFFD' \
  --layout-features=kern --no-hinting --desubroutinize --name-IDs='*'

# Hack monospace subset
python3 -m fontTools.subset Hack-Regular.ttf --output-file=Hack-code.ttf \
  --unicodes='U+0020-007E,U+00A0-00FF,U+2010-2027,U+2030-203A,U+20AC,U+2122,U+2190-2195,U+2212,U+FFFD' \
  --layout-features='' --no-hinting --desubroutinize --name-IDs='*'

# Codicons subset matching icons.rs and file_icons.rs
python3 -m fontTools.subset codicon.ttf --output-file=codicon-ui.ttf \
  --unicodes="$(grep -ohE '\\u\{[0-9a-f]{4}\}' ../../src/icons.rs ../../src/file_icons.rs | tr -d '\\u{}' | sort -u | paste -sd, -)" \
  --layout-features='' --no-hinting --desubroutinize --name-IDs='*'

# Provider marks
python3 build-provider-font.py
```
