#!/usr/bin/env python3
"""Makes the small colour fonts of draw/tests/fonts, drawn for the tests: squares and nothing else.

    python3 tools/test-fonts.py        # needs fonttools; run it only to change them

pictures.ttf  COLR version 1 with the sequences of real emoji as ligatures; `strikes-cbdt.ttf` and `strikes-sbix.ttf`
hold the same grin as PNG images only.
"""
import struct
import zlib
from pathlib import Path

from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import newTable
from fontTools.ttLib.tables import otTables as ot

OUT = Path(__file__).resolve().parent.parent / "draw/tests/fonts"
UNITS = 1000
CMAP = {
    0x20: "space",
    0x31: "one",
    0x200D: "zwj",
    0x20E3: "keycap",
    0x2764: "heart",
    0xFE0F: "vs16",
    0x1F1F4: "ri_o",
    0x1F1F7: "ri_r",
    0x1F3FD: "tone",
    0x1F44D: "thumb",
    0x1F467: "girl",
    0x1F468: "man",
    0x1F469: "woman",
    0x1F58B: "pen",
    0x1F600: "grin",
}
LIGATURES = {
    "one_keycap": "one vs16 keycap",
    "flag": "ri_r ri_o",
    "thumb_tone": "thumb tone",
    "family": "man zwj woman zwj girl",
}
FEATURES = "feature ccmp {\n" + "".join(f"  sub {parts} by {name};\n" for name, parts in LIGATURES.items()) + "} ccmp;\n"


def square(x0=0, y0=-200, x1=1000, y1=800):
    pen = TTGlyphPen(None)
    pen.moveTo((x0, y0))
    pen.lineTo((x0, y1))
    pen.lineTo((x1, y1))
    pen.lineTo((x1, y0))
    pen.closePath()
    return pen.glyph()


def base(name, empty=()):
    order = [".notdef", *CMAP.values(), *LIGATURES, "box", "half"]
    fb = FontBuilder(UNITS, isTTF=True)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(CMAP)
    silent = {"space", "zwj", "vs16"}
    glyphs = {n: TTGlyphPen(None).glyph() if n in silent or n in empty else square() for n in order}
    # The text form of the digit is ink: the face has no colours for it.
    glyphs["one"] = square(200, 0, 400, 700)
    glyphs["half"] = square(0, -200, 500, 800)
    fb.setupGlyf(glyphs)
    wide = {n: 0 if n in {"zwj", "vs16"} else 1000 for n in order}
    fb.setupHorizontalMetrics({n: (w, 0) for n, w in wide.items()})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    fb.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200)
    fb.setupNameTable({"familyName": name, "styleName": "Regular", "psName": name.replace(" ", "")})
    fb.setupPost()
    addOpenTypeFeaturesFromString(fb.font, FEATURES)
    return fb


def pictures():
    fb = base("Xen Test Pictures")
    # Blue, green, red, yellow and half a white, by their index in the palette.
    fb.setupCPAL([[(0, 0, 1, 1), (0, 1, 0, 1), (1, 0, 0, 1), (1, 1, 0, 1), (1, 1, 1, 0.5)]])
    blue, green, red, yellow, veil, ink = 0, 1, 2, 3, 4, 0xFFFF

    def fill(color, glyph="box", alpha=1.0):
        solid = {"Format": ot.PaintFormat.PaintSolid, "PaletteIndex": color, "Alpha": alpha}
        return {"Format": ot.PaintFormat.PaintGlyph, "Glyph": glyph, "Paint": solid}

    def layers(*paints):
        return {"Format": ot.PaintFormat.PaintColrLayers, "Layers": list(paints)}

    stops = {"Extend": "pad", "ColorStop": [(0.0, red, 1.0), (1.0, blue, 1.0)]}
    linear = {"Format": ot.PaintFormat.PaintLinearGradient, "ColorLine": stops}
    linear |= {"x0": 0, "y0": 0, "x1": 1000, "y1": 0, "x2": 0, "y2": 1000}
    sweep = {"Format": ot.PaintFormat.PaintSweepGradient, "centerX": 500, "centerY": 300, "startAngle": 0, "endAngle": 360}
    sweep["ColorLine"] = {
        "Extend": "pad",
        "ColorStop": [(0.0, red, 1.0), (0.5, red, 1.0), (0.5, blue, 1.0), (1.0, blue, 1.0)],
    }
    out = {
        "Format": ot.PaintFormat.PaintComposite,
        "CompositeMode": "src_out",
        "SourcePaint": fill(green),
        "BackdropPaint": fill(green, "half"),
    }
    fb.setupCOLR(
        {
            "grin": fill(red),
            "heart": {"Format": ot.PaintFormat.PaintGlyph, "Glyph": "box", "Paint": linear},
            "thumb": fill(yellow),
            "thumb_tone": fill(green),
            "flag": layers(fill(blue), fill(yellow, "half")),
            "ri_r": fill(red),
            "ri_o": fill(green),
            "man": fill(blue),
            "woman": {"Format": ot.PaintFormat.PaintGlyph, "Glyph": "box", "Paint": sweep},
            "girl": out,
            "family": fill(yellow),
            "one_keycap": fill(blue),
            "pen": layers(fill(ink), fill(red, "half")),
            "tone": fill(veil),
        },
        version=1,
    )
    fb.save(OUT / "pictures.ttf")


def png(size):
    """Red above, blue below, with a clear column at the right."""
    clear = size // 4
    rows = b"".join(
        b"\0" + (b"\xff\0\0\xff" if y < size // 2 else b"\0\0\xff\xff") * (size - clear) + b"\0\0\0\0" * clear
        for y in range(size)
    )

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    head = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")


def cbdt():
    from fontTools.ttLib.tables.BitmapGlyphMetrics import SmallGlyphMetrics
    from fontTools.ttLib.tables.C_B_D_T_ import cbdt_bitmap_format_17
    from fontTools.ttLib.tables.E_B_L_C_ import SbitLineMetrics, Strike, eblc_index_sub_table_1

    fb = base("Xen Test Strikes", empty={"grin"})
    font, size = fb.font, 64
    image = cbdt_bitmap_format_17(b"", font)
    image.metrics = SmallGlyphMetrics()
    for key, value in dict(height=size, width=size, BearingX=0, BearingY=51, Advance=size).items():
        setattr(image.metrics, key, value)
    image.imageData = png(size)
    data = font["CBDT"] = newTable("CBDT")
    data.version, data.strikeData = 3.0, [{"grin": image}]
    sizes = font["CBLC"] = newTable("CBLC")
    sizes.version = 3.0
    strike = Strike()
    table = strike.bitmapSizeTable
    table.colorRef = 0
    for name in ("hori", "vert"):
        line = SbitLineMetrics()
        for key in ("ascender", "descender", "widthMax", "caretSlopeNumerator", "caretSlopeDenominator", "caretOffset"):
            setattr(line, key, 0)
        for key in ("minOriginSB", "minAdvanceSB", "maxBeforeBL", "minAfterBL", "pad1", "pad2"):
            setattr(line, key, 0)
        setattr(table, name, line)
    grin = font.getGlyphID("grin")
    table.startGlyphIndex = table.endGlyphIndex = grin
    table.ppemX = table.ppemY = size
    table.bitDepth, table.flags = 32, 1
    index = eblc_index_sub_table_1(b"", font)
    index.names, index.indexFormat, index.imageFormat = ["grin"], 1, 17
    index.firstGlyphIndex = index.lastGlyphIndex = grin
    strike.indexSubTables = [index]
    sizes.strikes = [strike]
    fb.save(OUT / "strikes-cbdt.ttf")


def sbix():
    from fontTools.ttLib.tables.sbixGlyph import Glyph
    from fontTools.ttLib.tables.sbixStrike import Strike

    fb = base("Xen Test Strikes", empty={"grin"})
    table = fb.font["sbix"] = newTable("sbix")
    table.version, table.flags = 1, 1
    for size in (16, 64):
        strike = Strike(ppem=size, resolution=72)
        for name in fb.font.getGlyphOrder():
            strike.glyphs[name] = Glyph(glyphName=name)
        strike.glyphs["grin"] = Glyph(
            glyphName="grin", graphicType="png ", imageData=png(size), originOffsetX=0, originOffsetY=-size // 5
        )
        table.strikes[size] = strike
    fb.save(OUT / "strikes-sbix.ttf")


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    pictures()
    cbdt()
    sbix()
    for path in sorted(OUT.glob("*.ttf")):
        print(path.name, path.stat().st_size)
