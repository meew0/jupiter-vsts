#!/usr/bin/env python3
"""Cuts one device out of a preset saved by Bitwig, as a snippet Taygete can splice in.

    python3 -I tools/bwpreset/extract_device.py "Saved.bwpreset" EQ-2 assets/bitwig_eq2_device.bin
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bw

def find(o, name):
    if o[0] != 'obj':
        return None
    if o[1] == 64 and any(f == 154 and v[0] == 8 and v[1][1] == name for f, v in o[2]):
        return o
    for f, v in o[2]:
        t, p = v
        kids = [p] if t == 9 else p if t == 0x12 else [x for _, x in p] if t == 0x14 else []
        for k in kids:
            r = find(k, name)
            if r:
                return r
    return None

def has_ref(o):
    if o[0] != 'obj':
        return True
    for f, v in o[2]:
        t, p = v
        if t in (0x0b, 0x1a):
            return True
        kids = [p] if t == 9 else p if t == 0x12 else [x for _, x in p] if t == 0x14 else []
        if any(has_ref(k) for k in kids):
            return True
    return False

if __name__ == '__main__':
    f = bw.parse(open(sys.argv[1], 'rb').read())
    dev = find(f['body'], sys.argv[2])
    assert dev, 'device not found'
    assert not has_ref(dev), 'device contains object references and cannot be spliced as is'
    open(sys.argv[3], 'wb').write(bw.wobj(dev))
    print('wrote', sys.argv[3], len(bw.wobj(dev)), 'bytes')
