#!/usr/bin/env python3
"""Give fonts a classic `kern` table made from their GPOS pair kerning.

egui lays text out with ab_glyph, which only reads the old `kern` table; modern
fonts keep their kerning in GPOS, so without this step an interface is drawn
with no kerning at all. Run on a font before bundling it, or with no arguments
on every font the plugins bundle:

    tools/kern.py [font.ttf ...]

Running it again replaces the table, so it is safe to repeat. Fonts without
pair kerning (the monospaced ones) are left alone.

Only glyphs of the characters an interface can reasonably show are covered
(Latin and common punctuation). One `kern` subtable holds about 10 900 pairs;
a font with more gets several, which ab_glyph searches in turn.
"""
import glob
import os
import sys
from fontTools.ttLib import TTFont, newTable
from fontTools.ttLib.tables._k_e_r_n import KernTable_format_0

RANGES = [(0x20, 0x17F), (0x2010, 0x2027), (0x2030, 0x203A), (0x20AC, 0x20AC), (0x2190, 0x2193), (0x2212, 0x2212)]
PER_SUBTABLE = 10900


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
    gpos = font["GPOS"].table if "GPOS" in font else None
    lookups = kern_lookups(gpos) if gpos is not None and gpos.FeatureList else []
    if not lookups:
        print(f"{path}: no pair kerning, left alone")
        return
    wanted = {cmap[c] for lo, hi in RANGES for c in range(lo, hi + 1) if c in cmap}
    pairs = {}
    for lookup in lookups:
        for pair, value in lookup_pairs(lookup, wanted).items():
            pairs[pair] = pairs.get(pair, 0) + value
    pairs = {p: v for p, v in pairs.items() if v}

    # In glyph order, which is the order the subtables are searched in.
    order = sorted(pairs, key=lambda p: (font.getGlyphID(p[0]), font.getGlyphID(p[1])))
    table = newTable("kern")
    table.version = 0
    table.kernTables = []
    for at in range(0, len(order), PER_SUBTABLE):
        sub = KernTable_format_0()
        sub.version = 0
        sub.coverage = 1
        sub.format = 0
        sub.tupleIndex = None
        sub.kernTable = {p: pairs[p] for p in order[at:at + PER_SUBTABLE]}
        table.kernTables.append(sub)
    font["kern"] = table
    font.save(path)
    show = lambda a, b: pairs.get((cmap[ord(a)], cmap[ord(b)]), 0)
    print(f"{path}: {len(pairs)} pairs in {len(table.kernTables)} subtable(s); "
          f"LT {show('L','T')}, AV {show('A','V')}, To {show('T','o')}, AT {show('A','T')} of {font['head'].unitsPerEm}")


if __name__ == "__main__":
    paths = sys.argv[1:]
    if not paths:
        root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "plugins")
        paths = sorted(glob.glob(os.path.join(root, "*", "assets", "**", "*.ttf"), recursive=True))
        paths = [os.path.relpath(p) for p in paths]
    for p in paths:
        convert(p)
