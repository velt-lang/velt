import re,collections,sys
exec(open('/home/user/build/ab/mods.py').read().split("\nif __name__")[0])
G=[('TLS, certificates',r'std/net/tls'),('crypto',r'std/crypto'),('compression',r'std/compress'),('http/2, http wire',r'std/net/http/(h2|wire|h1|head|chunk)|std/net/http2'),
('net: sockets, fds, dns',r'std/net/(fd|tcp|udp|dns|socket|poll|addr|unix|net|ip|standing|listen)|std/fs/fd|std/net/[a-z_]*sched'),('executor, tasks, sync',r'std/(task|sync)|std/lang/hooks/(sched|promise|await|off_task|worker)|std/time/.*sched'),
('hooks, memory',r'std/lang/hooks|std/ffi|std/os|std/io|std/simd'),('text, numbers, bytes',r'std/lang/(string|number|bytes|text|sort)|std/text|std/encoding|std/prelude/(string|number|bytes)|std/time'),
('fetch, url, websocket',r'std/net'),('maps, arrays, prelude',r'std/lang|std/prelude|std/collections')]
def group(p):
    for g,r in G:
        if re.match(r,p): return g
    return 'other std'
def shape(s):
    if re.search(r'_T\d',s): return 'generic'
    if '$poll' in s or '$free' in s or '$resume' in s: return 'async'
    if 'closure' in s: return 'closure'
    return 'method' if re.search(r'N\d+[A-Za-z_]\w*?M\d+',s) else 'free'
def rows(t):
    for m in re.finditer(r'^fnall\t(\d)\t([\d.]+)\t(\d+)\t(\d+)\t(.*)$',t,re.M): yield m[5],int(m[4]),float(m[2])/1e3
if __name__=='__main__':
    t=open(sys.argv[1],errors='replace').read(); R=collections.defaultdict(lambda:collections.defaultdict(lambda:[0,0,0.0])); tot=[0,0,0.0]
    for s,st,ms in rows(t):
        p=path(s); tot[0]+=1; tot[1]+=st; tot[2]+=ms
        g=group(p) if p and p.startswith('std') else 'glue' if s.startswith('_G') else 'declared' if s.startswith('velt_o') or s.startswith('velt_h') else 'packages' if p and ('http-server' in p or 'sqlite' in p) else 'program'
        x=R[g][shape(s)]; x[0]+=1; x[1]+=st; x[2]+=ms
    print(f"{'':26}"+''.join(f'{k:>20}' for k in ('free','method','closure','async','generic','all')))
    for g,v in sorted(R.items(),key=lambda x:-sum(a[2] for a in x[1].values())):
        c=[v.get(k,[0,0,0]) for k in ('free','method','closure','async','generic')]; c.append([sum(a[i] for a in c) for i in range(3)])
        print(f'{g:26}'+''.join(f'{a[0]:6}{a[1]:8}{a[2]:6.0f}' for a in c))
    print('all',tot)
