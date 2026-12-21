"""Builds the bundled UI font: static "DM Sans Taqueria" cuts (400/500/600/700).

GPUI on Windows resolves fallback fonts only among installed system fonts, so bundled Georgian /
Cyrillic fonts can't be fallbacks. Each cut is therefore one merged file:
  Latin and everything else  <- DM Sans (OFL-1.1), optical size 9 ("DM Sans 9pt")
  Cyrillic + Greek           <- Inter 4 (OFL-1.1)
  Georgian                   <- SB Georgian (MIT)
  Arabic                     <- Noto Sans Arabic (OFL-1.1), same em as DM Sans (#10)
Inter and SB Georgian are rescaled (kerning included) so their x-height matches DM Sans'.
Licences sit next to the output: OFL-DMSans.txt, OFL-Inter.txt, MIT-SB-Georgian.txt, OFL-NotoSansArabic.txt.

usage: python -I build_fonts.py <DMSans[opsz,wght].ttf> <InterVariable.ttf> <SB-Georgian.ttf> <NotoSansArabic[wdth,wght].ttf> <out dir>
"""

import argparse
import os

from fontTools import subset
from fontTools.merge import Merger
from fontTools.pens.boundsPen import BoundsPen
from fontTools.ttLib import TTFont
from fontTools.ttLib.scaleUpem import scale_upem
from fontTools.varLib import instancer

FAMILY = "DM Sans Taqueria"
# (weight, style, SB Georgian's matching named-instance weight)
WEIGHTS = [(400, "Regular", 400), (500, "Medium", 510), (600, "SemiBold", 590), (700, "Bold", 700)]
CYRILLIC = [(0x0400, 0x052F), (0x1C80, 0x1C8F), (0x2DE0, 0x2DFF), (0xA640, 0xA69F)]
GREEK = [(0x0370, 0x03FF), (0x1F00, 0x1FFF)]
GEORGIAN = [(0x10A0, 0x10FF), (0x1C90, 0x1CBF), (0x2D00, 0x2D2F)]
ARABIC = [(0x0600, 0x06FF), (0x0750, 0x077F), (0x0870, 0x08FF), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF)]
COPYRIGHT = ("DM Sans: Copyright 2014 The DM Sans Project Authors (OFL-1.1). "
             "Inter: Copyright 2016 The Inter Project Authors (OFL-1.1). SB Georgian: Copyright 2026 3otxe Inc. (MIT). "
             "Noto Sans Arabic: Copyright 2022 The Noto Project Authors (OFL-1.1).")
LICENCE = ("Latin and other glyphs from DM Sans, Cyrillic/Greek glyphs from Inter and Arabic glyphs from Noto Sans Arabic: "
           "SIL Open Font License 1.1. Georgian glyphs from SB Georgian: MIT License. "
           "See OFL-DMSans.txt, OFL-Inter.txt, OFL-NotoSansArabic.txt, MIT-SB-Georgian.txt.")


def cps(ranges):
    return [c for a, b in ranges for c in range(a, b + 1)]


def keep_only(font, codepoints):
    opts = subset.Options()
    opts.layout_features = ["*"]
    opts.name_IDs = ["*"]
    opts.name_languages = ["*"]
    opts.notdef_outline = True
    opts.glyph_names = True
    opts.drop_tables += ["STAT", "DSIG", "meta"]
    s = subset.Subsetter(opts)
    s.populate(unicodes=codepoints)
    s.subset(font)


def top(font, ch):
    gs = font.getGlyphSet()
    pen = BoundsPen(gs)
    gs[font.getBestCmap()[ord(ch)]].draw(pen)
    return pen.bounds[3]


def fit(font, xh, ch, upem):
    """Scale everything (outlines, advances, kerning) so `ch` reaches `xh`, in a `upem` font."""
    target = round(font["head"].unitsPerEm * xh / top(font, ch))
    scale_upem(font, target)
    font["head"].unitsPerEm = upem
    return target / upem


def set_names(font, style, weight):
    name = font["name"]
    name.names = [r for r in name.names if r.nameID in {0, 1, 2, 3, 4, 5, 6, 13, 14, 16, 17}]
    ribbi = style in ("Regular", "Bold")
    ps = f"{FAMILY.replace(' ', '')}-{style}"
    for nid, s in {0: COPYRIGHT, 1: FAMILY if ribbi else f"{FAMILY} {style}", 2: style if ribbi else "Regular", 3: f"{ps};taqueria",
                   4: f"{FAMILY} {style}", 6: ps, 13: LICENCE, 14: "https://openfontlicense.org", 16: FAMILY, 17: style}.items():
        name.setName(s, nid, 3, 1, 0x409)
        name.setName(s, nid, 1, 0, 0)
    os2 = font["OS/2"]
    os2.usWeightClass = weight
    os2.fsSelection = (os2.fsSelection & ~0b1100001) | (0b100000 if style == "Bold" else 0b1000000 if style == "Regular" else 0)
    font["head"].macStyle = 1 if style == "Bold" else 0


def static(path, axes):
    f = TTFont(path)
    f.flavor = None
    instancer.instantiateVariableFont(f, axes, inplace=True, updateFontNames=False)
    for tag in ("STAT", "fvar", "gvar", "avar", "HVAR", "MVAR", "cvar"):
        if tag in f:
            del f[tag]
    return f


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dmsans")
    ap.add_argument("inter")
    ap.add_argument("georgian")
    ap.add_argument("arabic")
    ap.add_argument("out")
    a = ap.parse_args()
    tmp = os.path.join(a.out, "_tmp")
    os.makedirs(tmp, exist_ok=True)
    drop = set(cps(CYRILLIC) + cps(GREEK) + cps(GEORGIAN) + cps(ARABIC))

    for wght, style, geo_wght in WEIGHTS:
        base = static(a.dmsans, {"opsz": 9, "wght": wght})
        upem, xh = base["head"].unitsPerEm, top(base, "x")
        keep_only(base, sorted(set(base.getBestCmap()) - drop))

        inter = static(a.inter, {"opsz": 14, "wght": wght})
        keep_only(inter, cps(CYRILLIC) + cps(GREEK))
        k_cyr = fit(inter, xh, "х", upem)  # Cyrillic ha: a plain x-height letter

        geo = static(a.georgian, {"opsz": 17, "wght": geo_wght})
        keep_only(geo, cps(GEORGIAN))
        k_geo = fit(geo, xh, "ა", upem)  # Mkhedruli "a" sits on the x-height

        ara = static(a.arabic, {"wdth": 100, "wght": wght})
        keep_only(ara, cps(ARABIC))
        if ara["head"].unitsPerEm != upem:
            scale_upem(ara, upem)

        parts = []
        for i, f in enumerate((base, inter, geo, ara)):
            p = os.path.join(tmp, f"{style}-{i}.ttf")
            f.save(p)
            parts.append(p)
        merged = Merger().merge(parts)
        for tag in ("hhea", "OS/2"):  # DM Sans' vertical metrics win
            for attr in ("ascent", "descent", "lineGap", "sTypoAscender", "sTypoDescender", "sTypoLineGap", "usWinAscent", "usWinDescent", "sxHeight", "sCapHeight"):
                if hasattr(base[tag], attr) and hasattr(merged[tag], attr):
                    setattr(merged[tag], attr, getattr(base[tag], attr))
        set_names(merged, style, wght)
        out = os.path.join(a.out, f"DMSansTaqueria-{style}.ttf")
        merged.save(out)
        print(out, os.path.getsize(out), "glyphs", len(merged.getGlyphOrder()), "cyrillic x", round(k_cyr, 3), "georgian x", round(k_geo, 3))

    for p in os.listdir(tmp):
        os.remove(os.path.join(tmp, p))
    os.rmdir(tmp)


if __name__ == "__main__":
    main()
