import re,collections,os,sys
O='/home/user/build/ab/'
def path(sym):
    m=re.match(r'_V(\d+)',sym)
    if not m: return None
    i=m.end(); n=int(m[1]); out=[sym[i:i+n]]; i+=n
    while (m:=re.match(r'P(\d+)',sym[i:])):
        i+=m.end(); n=int(m[1]); out.append(sym[i:i+n]); i+=n
    f=lambda s: re.sub(r'_([0-9a-f]{2})',lambda m:chr(int(m[1],16)),s.replace('__','\0')).replace('\0','_')
    return '/'.join(map(f,out))
def load(p):
    F={}; cur=None
    for l in open(p,errors='replace'):
        m=re.match(r'fn#\d+ (?:(\w+) )?([A-Za-z_][^(]*)\(',l)
        if m: cur=None if m[1]=='import' else m[2]; F[m[2]]=[0,m[1]=='import']; continue
        if l.startswith('}'): cur=None
        elif cur and l.startswith('    '): F[cur][0]+=1
    return F
if __name__=='__main__':
    A,B=load(O+'A.virlog'),load(O+'B.virlog'); print(len(A),len(B),sum(v[0] for v in A.values()),sum(v[0] for v in B.values()))
    old='/home/user/branches/v060/std/'
    def was(p):  # did 0.6.0's std have the module (a file or folder of the name)?
        q=p[4:]; return os.path.exists(old+q+'.velt') or os.path.isdir(old+q)
    for n,F in (('A',A),('B',B)):
        c=collections.defaultdict(lambda:[0,0])
        for s,(k,imp) in F.items():
            p=path(s)
            if s.startswith('_G'): g='glue'
            elif p is None: g='hooks, declared' if s.startswith('velt_') else 'other'
            elif p.startswith('std'): g='std: '+('module of 0.6.0 too' if was(p) else 'new since 0.6.0')
            elif p.startswith('http-server'): g='http-server'
            elif 'sqlite' in p: g='sqlite'
            else: g='chat'
            c[g][0]+=1; c[g][1]+=k
        print(n); [print(f'   {g:28}{v[0]:6} functions {v[1]:8} statements') for g,v in sorted(c.items(),key=lambda x:-x[1][1])]
    c=collections.defaultdict(lambda:[0,0]); a=collections.defaultdict(lambda:[0,0])
    for F,d in ((B,c),(A,a)):
        for s,(k,_) in F.items():
            p=path(s)
            if p and p.startswith('std'): q='/'.join(p.split('/')[:3]); d[q][0]+=1; d[q][1]+=k
    print('std by folder: B functions, VIR lines | A')
    for q,v in sorted(c.items(),key=lambda x:-(x[1][1]-a[x[0]][1]))[:26]: print(f'   {q:34}{v[0]:5}{v[1]:8} | {a[q][0]:5}{a[q][1]:8}')
