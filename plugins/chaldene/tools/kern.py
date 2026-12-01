#!/usr/bin/env python3
"""Give a font a classic `kern` table made from its GPOS pair kerning.

egui lays text out with ab_glyph, which only reads the old `kern` table; modern
fonts keep their kerning in GPOS, so without this step the interface is drawn
with no kerning at all. Run once on each bundled font:

    tools/kern.py assets/Nunito-Regular.ttf [...]

Only glyphs of the characters the interface can reasonably show are covered
(Latin and common punctuation): one `kern` subtable holds about 10 900 pairs.
"""
import sys
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

RANGES = [(0x20, 0x17F), (0x2010, 0x2027), (0x2030, 0x203A), (0x20AC, 0x20AC), (0x2190, 0x2193), (0x2212, 0x2212)]
LIMIT = 10900


def kern_lookups(gpos):
    indices = []
    for rec in gpos.FeatureList.FeatureRecord:
        if rec.FeatureTag == "kern":
            for i in rec.Feature.LookupListIndex:
                if i not in indices:
                    indices.append(i)
    return [gpos.LookupList.Lookup[i] for i in sorted(indices)]


def subtables(lookup):
    for st in lookup.SubTable:
        if st.LookupType == 9:
            st = st.ExtSubTable
        if st.LookupType == 2:
            yield st


def adjust(value):
    return (value.XAdvance or 0) if value is not None and hasattr(value, "XAdvance") else 0


def lookup_pairs(lookup, wanted):
    """Pairs of one lookup. As in shaping, the first subtable that answers for a pair wins."""
    out = {}
    for st in subtables(lookup):
        firsts = [g for g in st.Coverage.glyphs if g in wanted]
        if st.Format == 1:
            index = {g: i for i, g in enumerate(st.Coverage.glyphs)}
            for g in firsts:
                for rec in st.PairSet[index[g]].PairValueRecord:
                    if rec.SecondGlyph in wanted:
                        out.setdefault((g, rec.SecondGlyph), adjust(rec.Value1))
        else:
            c1, c2 = st.ClassDef1.classDefs, st.ClassDef2.classDefs
            for g in firsts:
                row = st.Class1Record[c1.get(g, 0)].Class2Record
                for h in wanted:
                    # A class subtable answers for every second glyph, even with zero.
                    out.setdefault((g, h), adjust(row[c2.get(h, 0)].Value1))
    return out


def convert(path):
    font = TTFont(path)
    cmap = font.getBestCmap()
    wanted = {cmap[c] for lo, hi in RANGES for c in range(lo, hi + 1) if c in cmap}
    pairs = {}
    for lookup in kern_lookups(font["GPOS"].table):
        for pair, value in lookup_pairs(lookup, wanted).items():
            pairs[pair] = pairs.get(pair, 0) + value
    pairs = {p: v for p, v in pairs.items() if v}
    if len(pairs) > LIMIT:
        # Keep ASCII pairs first, then the strongest of the rest.
        ascii_glyphs = {cmap[c] for c in range(0x20, 0x7F) if c in cmap}
        ranked = sorted(pairs, key=lambda p: (not (p[0] in ascii_glyphs and p[1] in ascii_glyphs), -abs(pairs[p])))
        dropped = len(pairs) - LIMIT
        pairs = {p: pairs[p] for p in ranked[:LIMIT]}
        print(f"  {dropped} weakest non-ASCII pairs left out")

    sub = KernTable_format_0()
    sub.version = 0
    sub.coverage = 1
    sub.format = 0
    sub.tupleIndex = None
    sub.kernTable = pairs
    table = newTable("kern")
    table.version = 0
    table.kernTables = [sub]
    font["kern"] = table
    font.save(path)
    name = {v: k for k, v in cmap.items()}
    show = lambda a, b: pairs.get((cmap[ord(a)], cmap[ord(b)]), 0)
    print(f"{path}: {len(pairs)} pairs; LT {show('L','T')}, AV {show('A','V')}, To {show('T','o')}, AT {show('A','T')}")


if __name__ == "__main__":
    for p in sys.argv[1:]:
        convert(p)
