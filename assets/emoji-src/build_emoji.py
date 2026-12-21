"""Builds assets/emoji.pack: every emoji in an Apple Color Emoji font as a 64 px PNG.

GPUI can't draw color glyphs, so taqueria paints emoji as images. Every glyph the font has a
bitmap for is keyed by the codepoint sequence that produces it: the cmap for single codepoints,
GSUB ligatures for sequences (skin tones, ZWJ families and professions, flags, keycaps).
U+FE0F is dropped from keys; text is matched the same way.

Pack layout (little endian):
  b"EMJ1", u32 count, then per entry: u16 key length, key (UTF-8 hex like "1f469-200d-1f4bb"),
  u32 offset, u32 length; then the PNG bytes (offsets from the start of the data section).

With Unicode's emoji-test.txt it also writes the picker's list next to the pack
(emoji-list.tsv): "group<TAB>text<TAB>name<TAB>tones" for each fully-qualified emoji the pack
has: text is its exact codepoints (hex, "-" joined, FE0F kept), tones its five skin-tone
variants (light → dark, comma-separated) folded into the base.

usage: python -I build_emoji.py <AppleColorEmoji.ttf> <out.pack> [emoji-test.txt]
"""

import io
import struct
import sys

from fontTools.ttLib import TTFont
from PIL import Image

SIDE = 64
FE0F = 0xFE0F


def ligatures(gsub):
    """(first glyph, component glyphs, ligature glyph) for every ligature substitution."""
    out = []
    for lookup in gsub.table.LookupList.Lookup:
        for st in lookup.SubTable:
            if lookup.LookupType == 7:
                st = st.ExtSubTable
            if getattr(st, "LookupType", lookup.LookupType) != 4:
                continue
            for first, ligs in st.ligatures.items():
                for lig in ligs:
                    out.append((first, list(lig.Component), lig.LigGlyph))
    return out


def singles(gsub):
    """glyph -> substituted glyph from single substitutions (FE0F / presentation forms)."""
    out = {}
    for lookup in gsub.table.LookupList.Lookup:
        for st in lookup.SubTable:
            if lookup.LookupType == 7:
                st = st.ExtSubTable
            if getattr(st, "LookupType", lookup.LookupType) == 1:
                for a, b in st.mapping.items():
                    out.setdefault(b, a)
    return out


def main():
    src, out_path = sys.argv[1], sys.argv[2]
    font = TTFont(src)
    cmap = font.getBestCmap()
    seq = {}  # glyph -> tuple of codepoints
    for cp, g in cmap.items():
        if cp != FE0F:
            seq.setdefault(g, (cp,))
    back = singles(font["GSUB"])
    ligs = ligatures(font["GSUB"])
    # Ligatures can build on other ligatures' output: resolve until nothing new.
    changed = True
    while changed:
        changed = False
        for g, a in back.items():
            if g not in seq and a in seq:
                seq[g] = seq[a]
                changed = True
        for first, comps, lig in ligs:
            if lig in seq:
                continue
            parts = [first] + comps
            if all(p in seq or p in back and back[p] in seq for p in parts):
                cps = []
                for p in parts:
                    cps.extend(seq.get(p) or seq[back[p]])
                seq[lig] = tuple(c for c in cps if c != FE0F)
                changed = True

    # Bitmaps: the 64 ppem strike, else the largest one resized.
    cbdt, cblc = font["CBDT"], font["CBLC"]
    strikes = sorted(((st.bitmapSizeTable.ppemX, i) for i, st in enumerate(cblc.strikes)), reverse=True)
    by_ppem = {ppem: cbdt.strikeData[i] for ppem, i in strikes}

    def png_for(g):
        for ppem in [SIDE] + [p for p, _ in strikes if p != SIDE]:
            data = by_ppem[ppem].get(g)
            if data is None or not hasattr(data, "imageData"):
                continue
            img = Image.open(io.BytesIO(data.imageData)).convert("RGBA")
            if img.size != (SIDE, SIDE):
                # Square it on a transparent canvas, then fit to SIDE.
                side = max(img.size)
                canvas = Image.new("RGBA", (side, side))
                canvas.paste(img, ((side - img.width) // 2, (side - img.height) // 2))
                img = canvas.resize((SIDE, SIDE), Image.LANCZOS)
            b = io.BytesIO()
            img.save(b, "PNG", optimize=True)
            return b.getvalue()
        return None

    entries = {}
    for g, cps in seq.items():
        key = "-".join(f"{c:x}" for c in cps)
        if key in entries or not cps:
            continue
        png = png_for(g)
        if png:
            entries[key] = png
    keys = sorted(entries)
    index, data = bytearray(), bytearray()
    for k in keys:
        kb = k.encode()
        index += struct.pack("<H", len(kb)) + kb + struct.pack("<II", len(data), len(entries[k]))
        data += entries[k]
    with open(out_path, "wb") as f:
        f.write(b"EMJ1" + struct.pack("<I", len(keys)) + index + data)
    multi = sum(1 for k in keys if "-" in k)
    print(f"{out_path}: {len(keys)} emoji ({multi} sequences), {(len(index) + len(data)) / 1e6:.1f} MB")
    if len(sys.argv) > 3:
        write_list(sys.argv[3], set(keys), out_path.rsplit("/", 1)[0] + "/emoji-list.tsv")


TONES = {0x1F3FB, 0x1F3FC, 0x1F3FD, 0x1F3FE, 0x1F3FF}


def write_list(test_path, have, out_path):
    rows, tones, group = [], {}, ""
    for line in open(test_path, encoding="utf-8"):
        if line.startswith("# group:"):
            group = line.split(":", 1)[1].strip()
            continue
        if "; fully-qualified" not in line or group == "Component":
            continue
        cps = [int(c, 16) for c in line.split(";")[0].split()]
        key = "-".join(f"{c:x}" for c in cps if c != 0xFE0F)
        if key not in have:
            continue
        name = line.split("#", 1)[1].strip().split(" ", 2)[2]  # "😀 E1.0 grinning face"
        toned = [c for c in cps if c in TONES]
        if toned:
            # One tone throughout (👍🏽, 🧑🏽‍🤝‍🧑🏽): a variant of its base; mixed tones stay out.
            if len(set(toned)) == 1:
                base = "-".join(f"{c:x}" for c in cps if c not in TONES and c != 0xFE0F)
                tones.setdefault(base, {})[toned[0]] = "-".join(f"{c:x}" for c in cps)
            continue
        rows.append((group, key, "-".join(f"{c:x}" for c in cps), name))
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        for group, key, text, name in rows:
            t = tones.get(key, {})
            variants = ",".join(t[c] for c in sorted(TONES)) if len(t) == 5 else ""
            f.write(f"{group}\t{text}\t{name}\t{variants}\n")
    print(f"{out_path}: {len(rows)} picker emoji, {sum(1 for r in rows if len(tones.get(r[1], {})) == 5)} with skin tones")


if __name__ == "__main__":
    main()
