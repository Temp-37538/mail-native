#!/usr/bin/env python3
"""Refait les polices de l'appli (crates/mail-app/assets/fonts) depuis Inter.

    pip install fonttools
    outils/police.py dossier-de-Inter-4.1/extras/ttf

Allège Inter, et lui donne la hauteur de ligne de Geist, la police d'avant : les
écrans, réglés sur elle, gardent leurs places. Son nom devient « Inter Mail » :
un Inter installé sur le PC passerait sinon avant celui-ci.
"""
import sys
from pathlib import Path

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont

OUT = Path(__file__).parent.parent / "crates/mail-app/assets/fonts"
# Latin, grec, cyrillique, ponctuation, monnaies, flèches, signes et formes.
LETTERS = [
    (0x0, 0x17F), (0x192, 0x192), (0x1A0, 0x1B0), (0x1CD, 0x1DC), (0x1E6, 0x1E7), (0x1FC, 0x1FF), (0x218, 0x21B),
    (0x2B9, 0x2DD), (0x300, 0x338), (0x370, 0x3FF), (0x400, 0x4FF), (0x2070, 0x2089), (0x2150, 0x215E), (0x21A9, 0x21B5), (0x1E80, 0x1E85), (0x1E9E, 0x1E9E),
    (0x1EA0, 0x1EF9), (0x2000, 0x206F), (0x20A0, 0x20BF), (0x2100, 0x2126), (0x2190, 0x2199), (0x2200, 0x2265),
    (0x2460, 0x2468), (0x24EA, 0x24EA), (0x25A0, 0x25FF), (0x2776, 0x277E), (0x2605, 0x2606), (0x2713, 0x2717), (0xFB01, 0xFB02), (0xFFFD, 0xFFFD),
]
# Au-dessus et au-dessous de la ligne, en parts de la taille.
ABOVE, BELOW = 1.005, 0.295

for weight in ["Regular", "Medium", "SemiBold"]:
    font = TTFont(Path(sys.argv[1]) / f"Inter-{weight}.ttf")
    # Sans `calt`, qui change « -> » en flèche.
    subsetter = Subsetter(Options(layout_features=["kern", "mark", "mkmk", "ccmp", "locl"], name_IDs=["*"], notdef_outline=True))
    subsetter.populate(unicodes=[letter for first, last in LETTERS for letter in range(first, last + 1)])
    subsetter.subset(font)
    above, below = (round(part * font["head"].unitsPerEm) for part in (ABOVE, BELOW))
    lines, windows = font["hhea"], font["OS/2"]
    lines.ascent, lines.descent, lines.lineGap = above, -below, 0
    windows.sTypoAscender, windows.sTypoDescender, windows.sTypoLineGap = above, -below, 0
    windows.usWinAscent, windows.usWinDescent = above, below
    family = "Inter Mail"
    names = {1: family if weight == "Regular" else f"{family} {weight}", 3: f"{family} {weight}", 4: f"{family} {weight}", 6: f"InterMail-{weight}", 16: family, 17: weight}
    for name in list(font["name"].names):
        if name.nameID in names:
            font["name"].setName(names[name.nameID], name.nameID, name.platformID, name.platEncID, name.langID)
    font.save(OUT / f"Inter-{weight}.ttf")
