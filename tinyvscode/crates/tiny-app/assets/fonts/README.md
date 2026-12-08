# Bundled fonts

Three small subsets compiled into the binary by [`src/look/typeface.rs`](../../src/look/typeface.rs), 86 KiB
together. They replace egui's bundled fonts: `default_fonts` (Hack 302 KiB, Ubuntu-Light 353 KiB) and
`monochrome_emoji_fonts` (NotoEmoji 409 KiB, emoji-icon-font 317 KiB), 1.35 MiB in all.

| File | What | Source | License |
|---|---|---|---|
| `Inter-UI.ttf` | Inter Regular, Latin and UI punctuation, with GPOS kerning and no hinting | [rsms/inter v4.1](https://github.com/rsms/inter/releases/tag/v4.1) `Inter-4.1.zip`, sha256 `9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e`, `extras/ttf/Inter-Regular.ttf` | SIL OFL 1.1 ([LICENSE-Inter.txt](LICENSE-Inter.txt)), no Reserved Font Name |
| `Hack-code.ttf` | Hack Regular, Latin-1 and punctuation, no hinting: code and terminals | `Hack-Regular.ttf` of the `epaint_default_fonts` 0.38.0 crate, sha256 `15f55cc0c85a2988d2b4b3a8cdb5d77fdfbaf319e1bb5309d725db9818fb7125` (Hack v3.003) | MIT and Bitstream Vera ([LICENSE-Hack.txt](LICENSE-Hack.txt)); the name has no reserved word |
| `codicon-ui.ttf` | The 45 [codicons](https://github.com/microsoft/vscode-codicons) named in `src/look/icons.rs` and `src/look/file_icons.rs` | npm `@vscode/codicons@0.0.46-24` `dist/codicon.ttf`, integrity `sha512-KIDWUYxG6eh+DHRg+3G4bS487T+g1ZkLfB4HylOBbCcHsvLdfLMRM/m92DS1Ljhi8nglLr9ucwwWhHTEAC+DpA==` | CC BY 4.0, © Microsoft Corporation ([LICENSE-codicons.txt](LICENSE-codicons.txt)); subset, not otherwise changed |

Anything these do not cover (other scripts, box drawing in a file, color emoji) is found on the system at
runtime by `src/look/fonts`, which reads only the one face it needs. The terminal draws box drawing,
block, Braille and Powerline glyphs itself.

## Regenerate

Needs `fonttools` (`pip install fonttools`). Run from this folder with the sources unpacked beside it.

```sh
# Inter: Latin, Latin-1, Latin Extended-A, punctuation, arrows and the macOS key symbols.
python3 -m fontTools.subset Inter-Regular.ttf --output-file=Inter-UI.ttf \
  --unicodes='U+0020-007E,U+00A0-017F,U+0192,U+02C6-02DD,U+2010-2027,U+2030-203A,U+2044,U+20AC,U+2116,U+2122,U+2190-2195,U+21B5,U+2212,U+2215,U+2318,U+2325,U+2303,U+21E7,U+232B,U+238B,U+25B2-25C0,U+25CF,U+FFFD' \
  --layout-features=kern --no-hinting --desubroutinize --name-IDs='*'

# Hack: Latin-1 and punctuation.
python3 -m fontTools.subset Hack-Regular.ttf --output-file=Hack-code.ttf \
  --unicodes='U+0020-007E,U+00A0-00FF,U+2010-2027,U+2030-203A,U+20AC,U+2122,U+2190-2195,U+2212,U+FFFD' \
  --layout-features='' --no-hinting --desubroutinize --name-IDs='*'

# Codicons: exactly the code points of the constants in icons.rs and file_icons.rs.
python3 -m fontTools.subset codicon.ttf --output-file=codicon-ui.ttf \
  --unicodes="$(grep -ohE '\\u\{[0-9a-f]{4}\}' ../../src/look/icons.rs ../../src/look/file_icons.rs | tr -d '\\u{}' | sort -u | paste -sd, -)" \
  --layout-features='' --no-hinting --desubroutinize --name-IDs='*'
```

A new icon needs its code point from `dist/codicon.csv` of the same package, a constant in `icons.rs` or
`file_icons.rs`, and the codicon command above run again. The `every_icon_has_a_glyph_in_the_bundled_fonts`
tests fail until the font has the glyph.

The CLI picker uses four monochrome provider marks from [Lobe Icons](https://github.com/lobehub/lobe-icons/tree/5034719d101444e1e5931831bdc1a858c9111f8a). Rebuild `providers.ttf` with `python3 build-provider-font.py` from this folder with fontTools and curl installed. The renderer uses the existing egui font atlas. See `LICENSE-providers.txt`.
