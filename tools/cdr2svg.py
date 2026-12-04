#!/usr/bin/env python3
"""Render the curves of an unzipped X6 CDR file to SVG (independent check of the writer).

usage: cdr2svg.py <unzipped-dir> <page_w_in> <page_h_in> > out.svg
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from cdrcompare import objects  # noqa: E402

U = 254000.0


def color(rec_color):
    model = struct.unpack_from("<H", rec_color, 0)[0]
    v = rec_color[8:12]
    if model == 9:
        return "#%02x%02x%02x" % (v[0], v[0], v[0])
    if model == 5:
        return "#%02x%02x%02x" % (v[2], v[1], v[0])
    return "#000000"


def main():
    d, w, h = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
    print('<svg xmlns="http://www.w3.org/2000/svg" width="%gin" height="%gin" viewBox="%g %g %g %g">'
          % (w, h, -w / 2, -h / 2, w, h))
    print('<rect x="%g" y="%g" width="%g" height="%g" fill="white"/>' % (-w / 2, -h / 2, w, h))
    print('<g transform="scale(1,-1)">')
    for o in reversed(objects(d)):  # CDR lists top-most first
        parts, ctrl = [], []
        for (x, y), t in zip(o["pts"], o["types"]):
            X, Y = x / U, y / U
            if t & 0xC0 == 0xC0:
                ctrl.append((X, Y))
                continue
            if t & 0xC0 == 0:
                parts.append("M%.5f %.5f" % (X, Y))
            elif t & 0x80:
                (a, b), (c, e) = ctrl
                parts.append("C%.5f %.5f %.5f %.5f %.5f %.5f" % (a, b, c, e, X, Y))
            else:
                parts.append("L%.5f %.5f" % (X, Y))
            ctrl = []
            if t & 0x08 and t & 0xC0:
                parts.append("Z")
        fill = o["fill"]
        ftype = struct.unpack_from("<H", fill, 0x24)[0] if len(fill) > 0x26 else 0
        fc = color(fill[0x33:0x3F]) if ftype == 1 else "none"
        outl = o["outl"]
        ltype = struct.unpack_from("<H", outl, 0x63)[0]
        stroke = ""
        if ltype == 2:
            width = struct.unpack_from("<i", outl, 0x69)[0] / U
            stroke = ' stroke="%s" stroke-width="%.5f"' % (color(outl[0xA3:0xAF]), width)
        print('<path d="%s" fill="%s"%s/>' % (" ".join(parts), fc, stroke))
    print("</g></svg>")


if __name__ == "__main__":
    main()
