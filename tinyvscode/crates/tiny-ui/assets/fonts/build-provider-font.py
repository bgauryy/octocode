"""Build the bundled CLI glyphs using the pinned, MIT-licensed Lobe Icons paths."""
from pathlib import Path
from subprocess import check_output
from xml.etree import ElementTree
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

REV = "5034719d101444e1e5931831bdc1a858c9111f8a"
NAMES = ["claude", "codex", "cursor", "gemini", "google", "xai", "opencode"]
font = FontBuilder(960, isTTF=True)
order = [".notdef", *NAMES]
font.setupGlyphOrder(order)
font.setupCharacterMap({0xE100 + i: n for i, n in enumerate(NAMES)})
glyphs = {".notdef": TTGlyphPen(None).glyph()}
for name in NAMES:
    url = f"https://raw.githubusercontent.com/lobehub/lobe-icons/{REV}/packages/static-svg/icons/{name}.svg"
    root = ElementTree.fromstring(check_output(["curl", "-fsSL", url]))
    assert root.attrib["viewBox"] == "0 0 24 24"
    pen = TTGlyphPen(None)
    transform = TransformPen(Cu2QuPen(pen, 0.8), (40, 0, 0, -40, 0, 820))
    for path in root.findall("{*}path"):
        assert "transform" not in path.attrib
        parse_path(path.attrib["d"], transform)
    glyphs[name] = pen.glyph()
font.setupGlyf(glyphs)
font.setupHorizontalMetrics({name: (960, 0) for name in order})
font.setupHorizontalHeader(ascent=820, descent=-140)
font.setupNameTable({"familyName": "Tinyeditor Providers", "styleName": "Regular", "psName": "TinyeditorProviders"})
font.setupOS2(sTypoAscender=820, sTypoDescender=-140, usWinAscent=820, usWinDescent=140)
font.setupPost()
font.setupMaxp()
font.font.recalcTimestamp = False
font.font["head"].created = font.font["head"].modified = 3800000000
font.save(Path(__file__).with_name("providers.ttf"))
