#!/usr/bin/env python3
"""Dump the RIFF chunk tree of a CDR root/riff file."""
import struct
import sys
import zlib

LISTS = {b"RIFF", b"LIST"}


def dump(buf, off, end, depth, maxdepth, out):
    while off + 8 <= end:
        cid = buf[off:off + 4]
        size = struct.unpack_from("<I", buf, off + 4)[0]
        body = off + 8
        if cid in LISTS:
            ltype = buf[body:body + 4]
            out.append("%s%s %s size=%d @%d" % ("  " * depth, cid.decode("latin1"), ltype.decode("latin1"), size, off))
            if ltype == b"cmpr":
                csize, usize, blocks, _ = struct.unpack_from("<IIII", buf, body + 4)
                out.append("%s  (cmpr csize=%d usize=%d)" % ("  " * depth, csize, usize))
            elif depth < maxdepth:
                dump(buf, body + 4, body + size, depth + 1, maxdepth, out)
        else:
            out.append("%s%s size=%d @%d %s" % ("  " * depth, cid.decode("latin1"), size, off, buf[body:body + min(size, 24)].hex()))
        off = body + size + (size & 1)


def main():
    path = sys.argv[1]
    maxdepth = int(sys.argv[2]) if len(sys.argv) > 2 else 99
    buf = open(path, "rb").read()
    out = []
    dump(buf, 0, len(buf), 0, maxdepth, out)
    print("\n".join(out))


if __name__ == "__main__":
    main()
