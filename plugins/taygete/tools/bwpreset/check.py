#!/usr/bin/env python3
"""Structural check of a .bwpreset: offsets, round trip, object references, attached samples.

    python3 -I tools/bwpreset/check.py some.bwpreset
"""
import hashlib, io, os, sys, zipfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bw

def kids(v):
    t, p = v
    return [p] if t == 9 else p if t == 0x12 else [x for _, x in p] if t == 0x14 else []

def check(fn):
    d = open(fn, 'rb').read()
    f = bw.parse(d)
    hdr = f['hdr']
    assert int(hdr[16:24], 16) == f['body_start'], 'body offset in header is wrong'
    assert int(hdr[32:40], 16) == f['body_end'], 'attachment offset in header is wrong'
    assert bw.wobj(f['body']) == d[f['body_start']:f['body_end']], 'body does not round-trip'
    z = zipfile.ZipFile(io.BytesIO(d[f['body_end']:]))
    assert z.testzip() is None
    objs = [None]
    def walk(o):
        if o[0] != 'obj': return
        objs.append(o)
        for _, v in o[2]:
            for k in kids(v): walk(k)
    walk(f['body'])
    def refs(o, out):
        if o[0] == 'ref': out.append(o[1]); return
        for _, v in o[2]:
            for k in kids(v): refs(k, out)
    all_refs = []; refs(f['body'], all_refs)
    assert all(0 < r < len(objs) for r in all_refs), 'dangling object reference'
    file_refs = [v for fid, v in f['body'][2] if fid == 5154][0][1]
    assert all(objs[x[1]][1] == 1190 for x in file_refs), 'file_references point at the wrong objects'
    n_files = 0
    for i, o in enumerate(objs):
        if not o: continue
        if o[1] == 1193:
            inner = []; refs(o, inner)
            assert inner == [i], 'sample reference does not point back at itself'
        if o[1] == 1190:
            fl = dict(o[2]); n_files += 1
            data = z.read(fl[3386][1][1])
            assert hashlib.md5(data).digest() == dict(fl[1299][1][2])[22][1], 'checksum mismatch'
            assert int.from_bytes(fl[23][1], 'big') == len(data), 'length mismatch'
    assert n_files == len(file_refs), 'file reference list is incomplete'
    pads = sum(1 for o in objs if o and o[1] == 594)
    chokes = [(dict(o[2])[6164][1][0], dict(o[2])[6165][1][0]) for o in objs if o and o[1] == 1672]
    devices = [dict(o[2])[154][1][1] for o in objs if o and o[1] == 64]
    print('%s: OK — %d objects, %d pads, %d samples, devices %s, chokes %s' % (
        os.path.basename(fn), len(objs) - 1, pads, n_files,
        {n: devices.count(n) for n in sorted(set(devices))}, chokes))

if __name__ == '__main__':
    for fn in sys.argv[1:]:
        check(fn)
