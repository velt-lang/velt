import re,sys,collections
def load(f):
    names={};kids=collections.defaultdict(lambda:collections.Counter());selfc=collections.Counter();cur=callee=None;calls=False
    def nm(s):
        m=re.match(r'\((\d+)\)(?: (.*))?$',s)
        if m[2]: names[m[1]]=m[2]
        return re.sub(r"'\d+$",'',names[m[1]])
    for l in open(f):
        l=l.rstrip('\n')
        if l.startswith('fn='): cur=nm(l[3:])
        elif l.startswith('cfn='): callee=nm(l[4:])
        elif l.startswith('calls='): calls=True
        elif l and (l[0].isdigit() or l[0] in '+-*'):
            p=l.split()
            if len(p)<2: continue
            c=int(p[1])
            if calls: kids[cur][callee]+=c; calls=False
            else: selfc[cur]+=c
    return kids,selfc
def show(f,root,depth,mn):
    k,s=load(f); inc=lambda n:s[n]+sum(k[n].values())
    r=[n for n in list(k) if n.endswith(root)][0]
    def go(n,c,d,seen):
        print(f'{"  "*d}{c/1e6:7.2f}  {n[-110:]}')
        if d>=depth or n in seen: return
        tot=inc(n); sc=c/tot if tot else 0
        if s[n]*sc>mn: print(f'{"  "*(d+1)}{s[n]*sc/1e6:7.2f}  (self)')
        for a,b in k[n].most_common():
            if b*sc>=mn: go(a,b*sc,d+1,seen|{n})
    go(r,inc(r),0,frozenset())
show(sys.argv[1],sys.argv[2],int(sys.argv[3]),float(sys.argv[4])*1e6)
