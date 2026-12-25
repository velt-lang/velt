# grp.py <old.vir> <new.vir> [n]: functions by std file and generic function, old against new
import re,sys,collections
TERM=re.compile(r'\s+(return|goto|branch|if |switch|unreachable|br |tail|resume|_\d+(\.\S+)? = call |call )')
def load(f):
    out={};name=None;inb=False
    for l in open(f,errors='replace'):
        if l.startswith('fn#'):
            m=re.match(r'fn#\d+ (?:[a-z]+ )*(\S+?)\(',l); name=m[1] if m else None; inb=False; st=0; continue
        if name is None: continue
        if l.startswith('}'): out[name]=st; name=None; continue
        if re.match(r'\s*bb\d+',l): inb=True; continue
        if inb and l.strip() and not TERM.match(l): st+=1
    return out
def seg(s):
    # _V<len><seg>P..N..M.. mangled path
    parts=[];i=2;kind='V'
    while i<len(s):
        m=re.match(r'([PNMCV]?)(\d+)',s[i:])
        if not m: break
        n=int(m[2]);j=i+len(m[0]);parts.append((m[1],s[j:j+n]));i=j+n
    return parts,s[i:]
un=lambda s:re.sub(r'_([0-9a-f]{2})',lambda m:chr(int(m[1],16)),s.replace('__','\0')).replace('\0','_')
def group(s):
    poll='$poll' in s
    if s.startswith('_G'):
        k=re.match(r'_G([a-z_]+?)_(?=[_\dV]|$)',s); k=k[1] if k else s[2:20]
        return 'glue '+k,'glue'
    if s.startswith('_V'):
        p,rest=seg(s); names=[un(x[1]) for x in p]
        file='/'.join(n for (k,_),n in zip(p,names) if k in('P','V','')); fn='.'.join(n for (k,_),n in zip(p,names) if k not in('P','V',''))
        fn=re.sub(r'\{closure#\d+\}','{closure}',fn)
        return file+' :: '+(fn or rest[:30])+(' [poll]' if poll else ''),file
    return s[:40],'other'
if __name__=='__main__':
    A,B=load(sys.argv[1]),load(sys.argv[2]); n=int(sys.argv[3]) if len(sys.argv)>3 else 30
    print('old',len(A),sum(A.values()),'new',len(B),sum(B.values()))
    for which in (1,0):
        c=collections.defaultdict(lambda:[0,0,0,0])
        for k,X in ((0,A),(2,B)):
            for f,s in X.items(): g=group(f)[which]; c[g][k]+=1; c[g][k+1]+=s
        r=sorted(c.items(),key=lambda x:-(x[1][3]-x[1][1]))
        print(('== by file' if which else '== by function')+'  (functions old->new, statements old->new)')
        for g,v in r[:n]: print(f'{v[3]-v[1]:+7} st {v[2]-v[0]:+5} fn  {v[0]:4}->{v[2]:4} fn {v[1]:6}->{v[3]:6} st  {g[:110]}')
        print('  ...shrunk:',[(g[:60],v[3]-v[1]) for g,v in r[-6:]])
