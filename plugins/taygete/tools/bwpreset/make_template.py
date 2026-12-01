#!/usr/bin/env python3
"""Turns a preset saved by Bitwig into the template Taygete embeds.

    python3 -I tools/bwpreset/make_template.py "Saved Preset.bwpreset" assets/bitwig_drum_machine_template.bin

Drops the attached sample archive and blanks everything personal (creator, user name,
machine name and id, absolute paths); Taygete fills those in when it writes a preset.
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bw

# class id -> field ids whose strings are blanked
BLANK = {
    42: (56, 1229, 58, 59),   # machine_specific_file_location: machine name/id, user, absolute path
    64: (158,),               # native_device_preset: creator
}
META_BLANK = ('creator',)

def scrub(o):
    if o[0] != 'obj':
        return
    fields = o[2]
    for i, (f, v) in enumerate(fields):
        t, p = v
        if t == 8 and f in BLANK.get(o[1], ()):
            fields[i] = (f, (8, ('u8', '')))
        elif t == 9:
            scrub(p)
        elif t == 0x12:
            for x in p: scrub(x)
        elif t == 0x14:
            for _, x in p: scrub(x)
        elif t == 0x1a and p[0] == 'obj':
            scrub(p[1])

def main(src, dst):
    d = open(src, 'rb').read()
    f = bw.parse(d)
    scrub(f['body'])
    name, fields = f['meta']
    fields = [(k, (8, ('u8', '')) if k[1] in META_BLANK else v) for k, v in fields]
    meta = bw.wmeta((name, fields))
    body = bw.wobj(f['body'])
    body_start = 42 + len(meta) + 5000 + 1
    out = f['hdr'][:16].encode() + ('%08x%08x%08x00' % (body_start, 0, body_start + len(body))).encode()
    out += meta + b' ' * 5000 + b'\n' + body
    open(dst, 'wb').write(out)
    print('wrote', dst, len(out), 'bytes')

if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2])
