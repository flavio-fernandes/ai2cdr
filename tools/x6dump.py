#!/usr/bin/env python3
"""Dereference X6 (v16) CDR chunk refs and decode loda/trfd/outl/fild args.

usage: x6dump.py <unzipped-dir> [max_objects]
"""
import os
import struct
import sys

LISTS = {b"RIFF", b"LIST"}


def load(d):
    root = open(os.path.join(d, "content/root.dat"), "rb").read()
    names = open(os.path.join(d, "content/dataFileList.dat"), "rb").read().decode().split("\n")
    streams = [open(os.path.join(d, "content/data", n), "rb").read() for n in names if n]
    return root, names, streams


def deref(body, streams):
    sn, ln, off = struct.unpack_from("<III", body, 0)
    if sn == 0xFFFFFFFF:
        return body[8:8 + ln], "inline"
    return streams[sn][off:off + ln], "s%d@%d" % (sn, off)


def args(data):
    clen, nargs, sargs, stypes = struct.unpack_from("<IIII", data, 0)
    offs = list(struct.unpack_from("<%dI" % nargs, data, sargs))
    types = list(struct.unpack_from("<%dI" % nargs, data, stypes))[::-1]
    return clen, offs, types


def walk(buf, off, end, depth, streams, out, budget):
    while off + 8 <= end and budget[0] > 0:
        cid = buf[off:off + 4]
        size = struct.unpack_from("<I", buf, off + 4)[0]
        body = off + 8
        ind = "  " * depth
        if cid in LISTS:
            lt = buf[body:body + 4]
            out.append("%s%s %s" % (ind, cid.decode(), lt.decode("latin1")))
            if lt == b"obj ":
                budget[0] -= 1
            walk(buf, body + 4, body + size, depth + 1, streams, out, budget)
        else:
            data, where = deref(buf[body:body + size], streams) if size == 16 else (buf[body:body + size], "raw")
            line = "%s%s [%s len=%d] %s" % (ind, cid.decode("latin1"), where, len(data), data[:64].hex())
            out.append(line)
            if cid in (b"loda", b"trfd", b"outl", b"fild") and len(data) >= 16:
                try:
                    clen, offs, types = args(data)
                    if cid == b"loda":
                        ctype = struct.unpack_from("<I", data, 16)[0]
                        out.append("%s   chunkType=0x%x" % (ind, ctype))
                    for o, t in zip(offs, types):
                        nxt = sorted([x for x in offs if x > o] + [clen])[0]
                        out.append("%s   arg type=0x%x off=%d len=%d: %s" % (ind, t, o, nxt - o, data[o:min(nxt, o + 80)].hex()))
                except struct.error as e:
                    out.append("%s   (args err %s)" % (ind, e))
        off = body + size + (size & 1)


def main():
    root, names, streams = load(sys.argv[1])
    budget = [int(sys.argv[2]) if len(sys.argv) > 2 else 3]
    out = []
    walk(root, 0, len(root), 0, streams, out, budget)
    print("\n".join(out))


if __name__ == "__main__":
    main()
