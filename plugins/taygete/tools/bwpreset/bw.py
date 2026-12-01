"""Lossless parser / serializer for Bitwig BtWg binary files (exploration tool)."""
import struct, sys, json

class R:
    def __init__(s, d, pos=0): s.d=d; s.p=pos
    def u(s, n=4):
        v=int.from_bytes(s.d[s.p:s.p+n],'big'); s.p+=n; return v
    def peek(s, n=4): return int.from_bytes(s.d[s.p:s.p+n],'big')
    def raw(s, n):
        v=s.d[s.p:s.p+n]; s.p+=n; return v
    def string(s):
        n=s.u()
        if n & 0x80000000:
            n&=0x7fffffff; return ('u16', s.raw(n*2).decode('utf-16-be'))
        return ('u8', s.raw(n).decode('utf-8'))

def wstr(v):
    enc, t = v
    if enc=='u16':
        b=t.encode('utf-16-be'); return struct.pack('>I', 0x80000000|(len(b)//2))+b
    b=t.encode('utf-8'); return struct.pack('>I', len(b))+b

# value = (tag, payload)
def rvalue(r):
    t=r.u(1)
    if t==1: return (t, r.raw(1))
    if t==2: return (t, r.raw(2))
    if t==3: return (t, r.raw(4))
    if t==4: return (t, r.raw(8))
    if t==5: return (t, r.raw(1))
    if t==6: return (t, r.raw(4))
    if t==7: return (t, r.raw(8))
    if t==8: return (t, r.string())
    if t==9: return (t, robj(r))
    if t==0x0a: return (t, None)
    if t==0x0b: return (t, r.u())
    if t==0x0d:
        n=r.u(); return (t, r.raw(n))
    if t==0x12:
        items=[]
        while r.peek()!=3: items.append(robj(r))
        r.u(); return (t, items)
    if t==0x14:
        items=[]
        while True:
            st=r.u(1)
            if st==0: break
            assert st==1, (st, hex(r.p))
            k=r.string(); items.append((k, robj(r)))
        return (t, items)
    if t==0x15: return (t, r.raw(16))
    if t==0x16: return (t, r.raw(16))
    if t==0x17:
        n=r.u(); return (t, r.raw(4*n))
    if t==0x19:
        n=r.u(); return (t, [r.string() for _ in range(n)])
    if t==0x1a:
        sub=r.peek()
        if sub==1:
            r.u(); return (t, ('ref', r.u(), r.string()))
        o=robj(r); return (t, ('obj', o, r.string()))
    raise ValueError('unknown type %d at %x'%(t, r.p))

def robj(r):
    c=r.u()
    if c==1: return ('ref', r.u())
    fields=[]
    while True:
        f=r.u()
        if f==0: break
        fields.append((f, rvalue(r)))
    return ('obj', c, fields)

def wvalue(v):
    t,p=v; o=bytes([t])
    if t in (1,2,3,4,5,6,7,0x15,0x16): return o+p
    if t==8: return o+wstr(p)
    if t==9: return o+wobj(p)
    if t==0x0a: return o
    if t==0x0b: return o+struct.pack('>I',p)
    if t==0x0d: return o+struct.pack('>I',len(p))+p
    if t==0x12: return o+b''.join(wobj(x) for x in p)+struct.pack('>I',3)
    if t==0x14: return o+b''.join(b'\x01'+wstr(k)+wobj(x) for k,x in p)+b'\x00'
    if t==0x17: return o+struct.pack('>I',len(p)//4)+p
    if t==0x19: return o+struct.pack('>I',len(p))+b''.join(wstr(x) for x in p)
    if t==0x1a:
        if p[0]=='ref': return o+struct.pack('>II',1,p[1])+wstr(p[2])
        return o+wobj(p[1])+wstr(p[2])
    raise ValueError(t)

def wobj(o):
    if o[0]=='ref': return struct.pack('>II',1,o[1])
    return struct.pack('>I',o[1])+b''.join(struct.pack('>I',f)+wvalue(v) for f,v in o[2])+struct.pack('>I',0)

def rmeta(r):
    assert r.u()==4
    name=r.string(); fields=[]
    while r.peek()!=0:
        assert r.u()==1
        k=r.string(); fields.append((k, rvalue(r)))
    r.u()
    return (name, fields)

def wmeta(m):
    return struct.pack('>I',4)+wstr(m[0])+b''.join(struct.pack('>I',1)+wstr(k)+wvalue(v) for k,v in m[1])+struct.pack('>I',0)

def parse(d):
    hdr=d[:42].decode()
    r=R(d,42)
    meta=rmeta(r)
    meta_end=r.p
    while r.u(1)!=0x0a: pass
    body_start=r.p
    body=robj(r)
    return dict(hdr=hdr, meta=meta, meta_end=meta_end, body_start=body_start, body=body, body_end=r.p, total=len(d))

if __name__=='__main__':
    d=open(sys.argv[1],'rb').read()
    f=parse(d)
    print(f['hdr'], 'meta_end', hex(f['meta_end']), 'body_start', hex(f['body_start']), 'body_end', hex(f['body_end']), 'total', hex(f['total']))
    print('pad bytes between meta and body:', set(d[f['meta_end']:f['body_start']-1]), f['body_start']-1-f['meta_end'])
    print('meta roundtrip', wmeta(f['meta'])==d[42:f['meta_end']])
    print('body roundtrip', wobj(f['body'])==d[f['body_start']:f['body_end']])
    print('after body:', d[f['body_end']:f['body_end']+16])
    for k,v in f['meta'][1]:
        print('  ', k[1], '=', (v[1] if v[0] in (8,0x19) else v))
