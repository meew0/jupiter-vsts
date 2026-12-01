"""Draws the K-SPACE wordmark in an extended Barlow that does not exist.

    python3 assets/logo/extend.py [weight ...]        (Black by default)

Writes assets/logo/k-space-<weight>.svg: one row per width, every letter a path of its own so
that it can be moved and reshaped by hand.

Barlow stops at its regular width. Stretching it makes the upright strokes fatter than the
level ones, which is what gives a stretched face away. So the outline is not scaled as a
whole: every point of it moves to k times its x, and then back inwards by d times the x
component of the outline's normal there, with d chosen so that an upright stem comes out as
thick as it was. Level strokes are left alone (their normal has no x), upright ones keep their
weight, bowls and diagonals fall in between, and only the counters and the spans grow, which is
what a designer does when drawing the extended cut. Straight sides stay straight, corners are
found again where the moved sides meet, and each curve is refitted as one cubic.

Needs fontTools, and the Barlow fonts where FONTS points (the system font folder by default).
"""
import math, os, sys
from fontTools.ttLib import TTFont
from fontTools.pens.basePen import BasePen

FONTS = os.environ.get("BARLOW_FONTS", "/usr/share/fonts/barlow")
WORD = "K-SPACE"
WIDTHS = (1.0, 1.25, 1.5, 1.75, 2.0)
HERE = os.path.dirname(os.path.abspath(__file__))


class Segments(BasePen):
    """Collects the contours of a glyph as lists of ('L', p0, p1) and ('Q', p0, c, p1)."""

    def __init__(self, glyphs):
        super().__init__(glyphs)
        self.contours = []

    def _moveTo(self, p):
        self.contours.append([])
        self.start = self.at = p

    def _lineTo(self, p):
        if p != self.at:
            self.contours[-1].append(("L", self.at, p))
        self.at = p

    def _qCurveToOne(self, c, p):
        self.contours[-1].append(("Q", self.at, c, p))
        self.at = p

    def _curveToOne(self, c1, c2, p):
        raise ValueError("cubic outlines are not handled: use the TrueType fonts")

    def _closePath(self):
        self._lineTo(self.start)


def unit(v):
    n = math.hypot(*v)
    return (v[0] / n, v[1] / n) if n > 1e-9 else (0.0, 0.0)


def point(seg, t):
    if seg[0] == "L":
        (x0, y0), (x1, y1) = seg[1], seg[2]
        return (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t)
    (x0, y0), (cx, cy), (x1, y1) = seg[1], seg[2], seg[3]
    a, b, c = (1 - t) ** 2, 2 * t * (1 - t), t * t
    return (a * x0 + b * cx + c * x1, a * y0 + b * cy + c * y1)


def tangent(seg, t):
    if seg[0] == "L":
        return unit((seg[2][0] - seg[1][0], seg[2][1] - seg[1][1]))
    (x0, y0), (cx, cy), (x1, y1) = seg[1], seg[2], seg[3]
    d = (2 * (1 - t) * (cx - x0) + 2 * t * (x1 - cx), 2 * (1 - t) * (cy - y0) + 2 * t * (y1 - cy))
    if math.hypot(*d) < 1e-9:           # a control point on an end point
        d = (x1 - x0, y1 - y0)
    return unit(d)


def moved(p, tan, k, d):
    """Where a point of the outline goes. The ink is to the right of the direction of travel in
    a TrueType outline, so the outward normal is to the left: (-ty, tx)."""
    return (k * p[0] - d * -tan[1], p[1])


def moved_tangent(seg, t, k, d):
    """The direction of the moved outline at t, by differences."""
    e = 1e-3
    t0, t1 = max(0.0, t - e), min(1.0, t + e)
    a = moved(point(seg, t0), tangent(seg, t0), k, d)
    b = moved(point(seg, t1), tangent(seg, t1), k, d)
    return unit((b[0] - a[0], b[1] - a[1]))


def meet(p, u, q, v):
    """Where the line through p along u meets the line through q along v."""
    det = u[0] * v[1] - u[1] * v[0]
    if abs(det) < 1e-6:
        return ((p[0] + q[0]) / 2, (p[1] + q[1]) / 2)
    s = ((q[0] - p[0]) * v[1] - (q[1] - p[1]) * v[0]) / det
    return (p[0] + u[0] * s, p[1] + u[1] * s)


def fit_cubic(pts, d0, d1):
    """One cubic from pts[0] to pts[-1] that leaves along d0 and arrives along d1 and passes
    as near the points between as it can (the least squares step of Schneider's algorithm)."""
    p0, p3 = pts[0], pts[-1]
    lens = [0.0]
    for a, b in zip(pts, pts[1:]):
        lens.append(lens[-1] + math.hypot(b[0] - a[0], b[1] - a[1]))
    total = lens[-1]
    third = total / 3
    if total < 1e-6:
        return p0, p0, p3, p3
    c00 = c01 = c11 = x0 = x1 = 0.0
    for p, l in zip(pts, lens):
        u = l / total
        b0, b1, b2, b3 = (1 - u) ** 3, 3 * u * (1 - u) ** 2, 3 * u * u * (1 - u), u ** 3
        a0 = (d0[0] * b1, d0[1] * b1)
        a1 = (-d1[0] * b2, -d1[1] * b2)
        c00 += a0[0] * a0[0] + a0[1] * a0[1]
        c01 += a0[0] * a1[0] + a0[1] * a1[1]
        c11 += a1[0] * a1[0] + a1[1] * a1[1]
        r = (p[0] - (p0[0] * (b0 + b1) + p3[0] * (b2 + b3)), p[1] - (p0[1] * (b0 + b1) + p3[1] * (b2 + b3)))
        x0 += a0[0] * r[0] + a0[1] * r[1]
        x1 += a1[0] * r[0] + a1[1] * r[1]
    det = c00 * c11 - c01 * c01
    if abs(det) > 1e-9:
        al, ar = (x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det
    else:
        al = ar = third
    if not (0.05 * total < al < 2 * total and 0.05 * total < ar < 2 * total):
        al = ar = third
    return p0, (p0[0] + d0[0] * al, p0[1] + d0[1] * al), (p3[0] - d1[0] * ar, p3[1] - d1[1] * ar), p3


def chord(seg):
    return math.hypot(seg[-1][0] - seg[1][0], seg[-1][1] - seg[1][1])


def sharpen(contour):
    """Barlow's corners are rounded by an arc a few units wide. Moved point by point, such an
    arc would be turned inside out, so the corners are made sharp first: every run of small
    arcs is replaced by the point where its two neighbours meet. Returns the contour, and for
    each join that was rounded, {index of the segment before it: (how far the rounding reached
    back along that segment, and forward along the next)}."""
    n = len(contour)
    # A corner arc is a few units across and turns a good part of the corner; a short stretch of
    # a bowl is as short but hardly turns.
    def turn(seg):
        a, b = tangent(seg, 0), tangent(seg, 1)
        return math.degrees(math.acos(max(-1.0, min(1.0, a[0] * b[0] + a[1] * b[1]))))
    small = [seg[0] == "Q" and chord(seg) < 30 and turn(seg) > 35 for seg in contour]
    if all(small) or not any(small):
        return contour, {}
    first = next((i for i in range(n) if not small[i] and not small[i - 1]), next(i for i in range(n) if not small[i]))
    order = [(first + i) % n for i in range(n)]
    out, rounded, i = [], {}, 0
    while i < n:
        seg = contour[order[i]]
        if not small[order[i]]:
            out.append(list(seg))
            i += 1
            continue
        j = i
        while j < n and small[order[j]]:
            j += 1
        before, after = out[-1], list(contour[order[j % n]]) if j < n else out[0]
        ta, tb = tangent(tuple(before), 1), tangent(tuple(after), 0)
        if ta[0] * tb[0] + ta[1] * tb[1] > 0.9:
            # Not a corner but a small bend: leave it as it is.
            out.extend(list(contour[order[m]]) for m in range(i, j))
            i = j
            continue
        corner = meet(before[-1], ta, after[1], tb)
        rounded[len(out) - 1] = (math.hypot(corner[0] - before[-1][0], corner[1] - before[-1][1]),
                                 math.hypot(corner[0] - after[1][0], corner[1] - after[1][1]))
        before[-1] = corner
        if j < n:
            # The next segment is taken from the source when its turn comes: move its start there.
            src = list(contour[order[j]])
            src[1] = corner
            contour = list(contour)
            contour[order[j]] = tuple(src)
        else:
            out[0][1] = corner
        i = j
    return [tuple(seg) for seg in out], rounded


def extend(contour, k, d):
    """One contour, widened. Returns the starting point and the new segments: ('L', p) and
    ('C', c1, c2, p)."""
    contour, rounded = sharpen(contour)
    n = len(contour)
    ends = []       # per segment: [start point, start direction, end point, end direction]
    for seg in contour:
        ends.append([moved(point(seg, 0), tangent(seg, 0), k, d), moved_tangent(seg, 0, k, d),
                     moved(point(seg, 1), tangent(seg, 1), k, d), moved_tangent(seg, 1, k, d)])
    nodes = []
    for i in range(n):
        a, b = ends[i], ends[(i + 1) % n]
        ta, tb = tangent(contour[i], 1), tangent(contour[(i + 1) % n], 0)
        if ta[0] * tb[0] + ta[1] * tb[1] > 0.97:
            # A smooth join: one point, one direction.
            node = ((a[2][0] + b[0][0]) / 2, (a[2][1] + b[0][1]) / 2)
            way = unit((a[3][0] + b[1][0], a[3][1] + b[1][1]))
            a[3] = b[1] = way
        else:
            # A corner: where the two moved sides meet.
            node = meet(a[2], a[3], b[0], b[1])
        nodes.append(node)
    for i in range(n):
        a, b = ends[i], ends[(i + 1) % n]
        a[2] = b[0] = nodes[i]
        if i in rounded:
            # Round the corner again, as far along each side as it was.
            back, fwd = rounded[i]
            a[2] = (nodes[i][0] - a[3][0] * back, nodes[i][1] - a[3][1] * back)
            b[0] = (nodes[i][0] + b[1][0] * fwd, nodes[i][1] + b[1][1] * fwd)
    out = []
    for i, (seg, e) in enumerate(zip(contour, ends)):
        if seg[0] == "L":
            out.append(("L", e[2]))
        else:
            inner = [moved(point(seg, t / 24), tangent(seg, t / 24), k, d) for t in range(2, 23)]
            _, c1, c2, _ = fit_cubic([e[0]] + inner + [e[2]], e[1], e[3])
            out.append(("C", c1, c2, e[2]))
        if i in rounded:
            node, nxt = nodes[i], ends[(i + 1) % n][0]
            out.append(("C", (e[2][0] + 0.6 * (node[0] - e[2][0]), e[2][1] + 0.6 * (node[1] - e[2][1])),
                        (nxt[0] + 0.6 * (node[0] - nxt[0]), nxt[1] + 0.6 * (node[1] - nxt[1])), nxt))
    return ends[0][0], out


def stem_of(font):
    """The thickness of an upright stroke: the width of the capital I."""
    glyf = font["glyf"][font.getBestCmap()[ord("I")]]
    return glyf.xMax - glyf.xMin


def kerning(path, word):
    """What the font's own kerning adds between the letters, from hb-shape if it is there."""
    import json, subprocess
    try:
        out = subprocess.run(["hb-shape", "--output-format=json", "--no-glyph-names", path, word],
                             capture_output=True, text=True, check=True).stdout
        kerned = [g["ax"] for g in json.loads(out)]
        out = subprocess.run(["hb-shape", "--output-format=json", "--no-glyph-names", "--features=-kern", path, word],
                             capture_output=True, text=True, check=True).stdout
        plain = [g["ax"] for g in json.loads(out)]
        return [a - b for a, b in zip(kerned, plain)]
    except Exception:
        return [0] * len(word)


def wordmark(weight):
    path = os.path.join(FONTS, f"Barlow-{weight}.ttf")
    font = TTFont(path)
    glyphs, cmap, hmtx = font.getGlyphSet(), font.getBestCmap(), font["hmtx"]
    cap = font["OS/2"].sCapHeight
    stem = stem_of(font)
    kern = kerning(path, WORD)
    fmt = lambda p: f"{p[0]:.1f} {-p[1]:.1f}"       # SVG's y runs down
    rows, y, widest = [], 0.0, 0.0
    for k in WIDTHS:
        d = (k - 1) * stem / 2
        x, letters = 0.0, []
        for i, ch in enumerate(WORD):
            name = cmap[ord(ch)]
            pen = Segments(glyphs)
            glyphs[name].draw(pen)
            parts = []
            for contour in pen.contours:
                start, segs = extend(contour, k, d)
                # Minus d: the side bearings grow with the letter, like its counters.
                sh = lambda p: (p[0] - d, p[1])
                parts.append("M" + fmt(sh(start)) + " " + " ".join(
                    "L" + fmt(sh(s[1])) if s[0] == "L" else "C" + " ".join(fmt(sh(q)) for q in s[1:]) for s in segs) + " Z")
            ident = "hyphen" if ch == "-" else ch
            letters.append(f'    <path id="{ident}-{round(k * 100)}" transform="translate({x:.1f} 0)" d="{" ".join(parts)}"/>')
            x += k * hmtx[name][0] - 2 * d + k * kern[i]
        y += cap + 260
        widest = max(widest, x)
        rows.append(f'  <g id="width-{round(k * 100)}" transform="translate(0 {y:.0f})">\n' + "\n".join(letters) + "\n  </g>")
    out = os.path.join(HERE, f"k-space-{weight.lower()}.svg")
    with open(out, "w") as f:
        f.write(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="-100 0 {widest + 200:.0f} {y + 260:.0f}" fill="#1f2a33">\n'
                f'  <!-- K-SPACE in Barlow {weight}, extended to {", ".join(str(round(k * 100)) for k in WIDTHS)} % of its width by\n'
                f'       assets/logo/extend.py. Units are those of the font: 1000 to the em, capitals {cap} high. -->\n'
                + "\n".join(rows) + "\n</svg>\n")
    return out


if __name__ == "__main__":
    for w in sys.argv[1:] or ["Black"]:
        print(wordmark(w))
