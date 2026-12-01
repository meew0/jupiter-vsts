import sys, struct, re, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bw
# Optional: point PYTWIG_NAMES at pytwig's src/lib/luts/names.py (https://gitlab.com/jaxter184/pytwig)
# to get field and class names in the dump. It is read as text, never executed.
import os
_names = os.environ.get('PYTWIG_NAMES')
src = open(_names).read() if _names and os.path.exists(_names) else ''
# names.py holds two dict literals of int -> str; parse them textually (do not import/execute).
fn={}; cn={}
cur=None
for line in src.splitlines():
    if line.startswith('field_names'): cur=fn
    elif line.startswith('class_names'): cur=cn
    m=re.match(r"\s*(\d+)\s*:\s*['\"]([^'\"]*)['\"]", line)
    if m and cur is not None: cur[int(m.group(1))]=m.group(2)
def val(v):
    t,p=v
    if t in (1,2,3,4): return int.from_bytes(p,'big',signed=True)
    if t==5: return bool(p[0])
    if t==6: return struct.unpack('>f',p)[0]
    if t==7: return struct.unpack('>d',p)[0]
    if t==8: return repr(p[1])
    if t==0x0a: return None
    if t==0x0b: return 'REF#%d'%p
    if t==0x0d: return 'bytes[%d] %s'%(len(p), p[:24].hex())
    if t==0x15: return 'uuid '+p.hex()
    if t==0x16: return 'color '+str(struct.unpack('>ffff',p))
    if t==0x17: return 'floats '+str(struct.unpack('>%df'%(len(p)//4),p)[:8])
    if t==0x19: return [x[1] for x in p]
    return None
counter=[0]
def dump(o, ind=0, out=sys.stdout, maxdepth=99):
    pad='  '*ind
    if o[0]=='ref':
        out.write('%s-> ref #%d\n'%(pad,o[1])); return
    counter[0]+=1
    out.write('%s{%s(%d)} #%d\n'%(pad, cn.get(o[1],'?'), o[1], counter[0]))
    for f,v in o[2]:
        name='%s(%d)'%(fn.get(f,'?'),f)
        t,p=v
        if t==9:
            out.write('%s  %s =\n'%(pad,name)); dump(p, ind+2, out)
        elif t==0x12:
            out.write('%s  %s = list[%d]\n'%(pad,name,len(p)))
            for x in p: dump(x, ind+2, out)
        elif t==0x14:
            out.write('%s  %s = map[%d]\n'%(pad,name,len(p)))
            for k,x in p:
                out.write('%s    %r:\n'%(pad,k[1])); dump(x, ind+3, out)
        elif t==0x1a:
            out.write('%s  %s = route %s\n'%(pad,name, p[2][1] if p[0]=='ref' else p[2][1]))
            if p[0]=='obj': dump(p[1], ind+2, out)
            else: out.write('%s    -> ref #%d\n'%(pad,p[1]))
        else:
            out.write('%s  %s = [t%d] %s\n'%(pad,name,t,val(v)))
if __name__=='__main__':
    f=bw.parse(open(sys.argv[1],'rb').read())
    dump(f['body'], 0, open(sys.argv[2],'w'))
    print('objects', counter[0])
