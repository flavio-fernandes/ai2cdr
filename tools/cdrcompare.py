#!/usr/bin/env python3
"""Compare the curve objects of two unzipped X6 CDR files (geometry, styles, bounds).

usage: cdrcompare.py <unzipped-a> <unzipped-b> [--tol UNITS]
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from x6dump import args, load  # noqa: E402


def objects(d):
    root, names, streams = load(d)
    objs = []
    styles = {"fild": {}, "outl": {}}

    def data_of(body):
        sn, ln, off = struct.unpack_from("<III", body, 0)
        if sn == 0xFFFFFFFF:
            return body[8:8 + ln]
        return streams[sn][off:off + ln]

    def visit(buf, off, end, cur):
        while off + 8 <= end:
            cid = buf[off:off + 4]
            size = struct.unpack_from("<I", buf, off + 4)[0]
            body = off + 8
            if cid in (b"RIFF", b"LIST"):
                lt = buf[body:body + 4]
                if lt == b"obj ":
                    o = {}
                    visit(buf, body + 4, body + size, o)
                    objs.append(o)
                else:
                    visit(buf, body + 4, body + size, cur)
            else:
                data = data_of(buf[body:body + size])
                if cid in (b"fild", b"outl"):
                    styles[cid.decode()][struct.unpack_from("<I", data, 0)[0]] = data
                elif cur is not None:
                    cur[cid.decode("latin1")] = data
            off = body + size + (size & 1)

    visit(root, 0, len(root), None)
    out = []
    for o in objs:
        lo = o["loda"]
        clen, offs, types = args(lo)
        a = dict(zip(types, offs))
        p = a[0x1E]
        n = struct.unpack_from("<I", lo, p)[0]
        pts = [struct.unpack_from("<ii", lo, p + 4 + 8 * i) for i in range(n)]
        tys = lo[p + 4 + 8 * n:p + 4 + 9 * n]
        sp = a[0xC9]
        sn = struct.unpack_from("<I", lo, sp + 4)[0]
        style = lo[sp + 8:sp + 8 + 2 * sn].decode("utf-16le")
        fid = struct.unpack_from("<I", lo, a[0x14])[0]
        oid = struct.unpack_from("<I", lo, a[0x0A])[0]
        out.append(dict(
            pts=pts, types=tys, style=style,
            fill=styles["fild"][fid], outl=styles["outl"][oid],
            bbox=struct.unpack("<4i", o["bbox"]), obbx=struct.unpack("<8i", o["obbx"]),
            flgs=o["flgs"], ftil=o["ftil"], trfd=o["trfd"],
            argtypes=types,
        ))
    return out


def strip_ids(rec):
    # id (0..4) and style guid (12..28) are allowed to differ
    return rec[4:12] + rec[28:]


def main():
    a, b = sys.argv[1], sys.argv[2]
    tol = 3
    if "--tol" in sys.argv:
        tol = int(sys.argv[sys.argv.index("--tol") + 1])
    A, B = objects(a), objects(b)
    print("objects", len(A), len(B))
    problems = {}

    def bad(kind, i, msg):
        problems.setdefault(kind, []).append((i, msg))

    for i, (x, y) in enumerate(zip(A, B)):
        if len(x["pts"]) != len(y["pts"]):
            bad("node count", i, (len(x["pts"]), len(y["pts"])))
        else:
            dmax = max(max(abs(p[0] - q[0]), abs(p[1] - q[1])) for p, q in zip(x["pts"], y["pts"]))
            if dmax > tol:
                bad("coords", i, dmax)
            if x["types"] != y["types"]:
                bad("node types", i, (x["types"].hex(), y["types"].hex()))
        for k in ("style", "flgs", "ftil", "trfd", "argtypes"):
            if x[k] != y[k]:
                bad(k, i, (str(x[k])[:200], str(y[k])[:200]))
        for k in ("fill", "outl"):
            if strip_ids(x[k]) != strip_ids(y[k]):
                bad(k, i, (x[k].hex(), y[k].hex()))
        for k in ("bbox", "obbx"):
            d = max(abs(p - q) for p, q in zip(x[k], y[k]))
            if d > max(tol, 50):
                bad(k, i, (x[k], y[k]))
    for kind, items in problems.items():
        print("%-10s %5d mismatches, e.g. #%d: %s" % (kind, len(items), items[0][0], str(items[0][1])[:400]))
    if not problems:
        print("all objects match")


if __name__ == "__main__":
    main()
