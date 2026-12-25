"""Build the original XEN Umbra headline lettering with fontTools and Brotli."""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path


# Outlines are drawn in font coordinates: baseline 0, x-height 500, caps 710.
# The shoulder is shared, but the cut on the ascender of h sits above the caps.
SHOULDER = """
    V395 C185 469 247 512 329 512 C435 512 492 447 492 318
    V0 H384 V312 C384 404 351 445 287 445 C229 445 175 401 150 335
    V0 H42 Z"""

# Advance widths include the optical spacing of this particular two-line title.
OUTLINES = {
    '.notdef': (540, 'M50 0 V710 H490 V0 Z M110 60 H430 V650 H110 Z'),
    'space': (226, ''),
    'period': (196, """
        M98 -10 Q82 43 23 62 Q80 78 98 136 Q118 77 173 62 Q116 42 98 -10 Z"""),
    'O': (745, """
        M28 343 C28 567 179 723 387 723 C586 723 716 568 716 367
        C716 144 568 -13 357 -13 C157 -13 28 141 28 343 Z
        M151 377 C151 180 234 36 378 36 C513 36 593 149 593 334
        C593 530 511 674 367 674 C232 674 151 558 151 377 Z"""),
    'T': (610, """
        M33 710 H613 L589 603 L560 603 Q542 657 452 657 H363 V0 H247 V657
        H156 Q69 657 29 603 H1 Z"""),
    'n': (536, 'M42 474 L150 514' + SHOULDER),
    'h': (536, 'M42 712 L150 752' + SHOULDER),
    'r': (363, """
        M42 474 L150 514 V356 C181 453 249 524 361 508 L330 400
        C238 425 178 388 150 295 V0 H42 Z"""),
    'c': (461, """
        M25 239 C25 398 133 512 279 512 C344 512 407 491 448 455 L388 375
        C354 436 318 466 262 466 C182 466 133 397 133 285
        C133 143 205 63 307 63 C363 63 406 90 440 128 L459 110
        C423 39 355 -12 255 -12 C117 -12 25 86 25 239 Z"""),
    'e': (501, """
        M25 239 C25 395 128 512 271 512 C398 512 476 428 477 296 L136 244
        C150 131 212 63 315 63 C376 63 428 92 459 130 L479 112
        C439 31 364 -12 265 -12 C119 -12 25 86 25 239 Z
        M135 287 L365 327 C361 412 327 468 262 468 C187 468 132 394 135 287 Z"""),
    'd': (547, """
        M25 230 C25 395 137 512 285 512 Q351 512 398 484 V712 L506 752
        V0 H399 V79 C362 24 303 -12 226 -12 C105 -12 25 85 25 230 Z
        M137 262 C137 131 188 53 273 53 Q349 53 398 138 V402
        Q355 467 281 467 C195 467 137 388 137 262 Z"""),
    's': (430, """
        M24 51 L69 129 C109 68 162 33 228 33 C289 33 329 59 329 106
        C329 215 36 169 36 353 C36 451 127 512 232 512 Q333 512 397 467
        L355 392 Q303 468 219 468 C162 468 124 443 124 399
        C124 292 416 332 416 154 C416 52 327 -12 211 -12 Q97 -12 24 51 Z"""),
}


def build():
    font = FontBuilder(1000, isTTF=True)
    font.setupGlyphOrder(list(OUTLINES))
    font.setupCharacterMap({ord(c): c for c in 'OTcdehnrs'} | {32: 'space', 46: 'period'})
    glyphs = {}
    for name, (_, path) in OUTLINES.items():
        pen = TTGlyphPen(None)
        parse_path(path, Cu2QuPen(pen, max_err=0.5))
        glyphs[name] = pen.glyph()
    font.setupGlyf(glyphs)
    font.setupHorizontalMetrics({
        name: (width, glyphs[name].xMin if path else 0)
        for name, (width, path) in OUTLINES.items()
    })
    font.setupHorizontalHeader(ascent=850, descent=-150)
    font.setupNameTable(dict(familyName='XEN Umbra', styleName='Regular',
                             fullName='XEN Umbra Regular', psName='XENUmbra-Regular',
                             uniqueFontIdentifier='XENUmbra-Regular-1.0', version='Version 1.0'))
    font.setupOS2(sTypoAscender=850, sTypoDescender=-150, usWinAscent=850,
                  usWinDescent=150, sxHeight=500, sCapHeight=710)
    font.setupPost()
    font.font.recalcTimestamp = False
    font.font['head'].created = font.font['head'].modified = 3848688000
    font.font.flavor = 'woff2'
    font.save(Path(__file__).resolve().parents[1] / 'site/assets/umbra.woff2')


if __name__ == '__main__':
    build()
