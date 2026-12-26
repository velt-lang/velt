# virstat.py <vir>...: of a program's VIR (velt build --release --emit=vir): functions that give back a Result (they write one
# through ret.out), call places with one as their result (its address is an argument), by how they call, and places that set the location
import re,sys
def kind(n):
    m=re.match(r'_G([a-z_]+?)_',n)
    if m: return 'glue'
    return 'std' if n.startswith('_V3std') else 'program' if n.startswith('_V') else 'other'
for p in sys.argv[1:]:
    res=set(); fns=[]; cur=None
    for l in open(p,errors='replace'):
        if l.startswith('agg#'):
            m=re.match(r'(agg#\d+) (Result<.*>) size=',l)
            if m and not re.search(r'>::(Ok|Err)$',m.group(2)): res.add(m.group(1))
        elif l.startswith('fn#'):
            cur=[l.split('(')[0].split()[-1],[]]; fns.append(cur)
        elif cur is not None:
            if l.startswith('}'): cur=None
            else: cur[1].append(l)
    T={}
    def add(k,f,v=1): T.setdefault(k,{}).setdefault(f,0); T[k][f]+=v
    for name,body in fns:
        k=kind(name); add(k,'functions'); add(k,'lines',len(body)); r=set(); a=set(); out=None; gives=False
        for l in body:
            m=re.match(r'  let (_\d+): (agg#\d+)\b',l)
            if m and m.group(2) in res: r.add(m.group(1))
            m=re.match(r'  param (_\d+): .*// ret\.out',l)
            if m: out=m.group(1)
            m=re.match(r'    (_\d+) = &(_\d+)$',l)
            if m and m.group(2) in r: a.add(m.group(1))
            if out and not gives:
                m=re.match(r'    \(\*%s as (agg#\d+)\)'%out,l); gives=bool(m and m.group(1) in res)
            if out and not gives and re.search(r'call .*\b%s\)'%out,l): add(k,'(hands its out on)')
            m=re.search(r'\bcall (fn#|extern#|\()',l)
            if m:
                w={'fn#':'direct','extern#':'extern','(':'indirect'}[m.group(1)]
                args=l[l.rfind('(') if w!='indirect' else l.find(')(')+1:]
                chk=any(x in a for x in re.findall(r'_\d+',args))
                add(k,w+' calls'); 
                if chk: add(k,w+' checked')
                if 'setThrownAt' in l: add(k,'location set')
        if gives: add(k,'give a Result')
    cols=['functions','give a Result','direct calls','direct checked','indirect calls','indirect checked','location set','lines']
    print(p); print(' '*9+''.join(f'{c:>17}' for c in cols)); tot=dict.fromkeys(cols,0)
    for k in ('program','std','glue','other'):
        d=T.get(k,{}); print(f'{k:9}'+''.join(f'{d.get(c,0):17,}' for c in cols))
        for c in cols: tot[c]+=d.get(c,0)
    print(f'{"all":9}'+''.join(f'{tot[c]:17,}' for c in cols))
