import re,sys,collections
exec(open('/tmp/w82t/grp.py').read().split("if __name__")[0])
def prog(f):
    agg={};st={};fn={};ext={};cur=None;body={}
    for l in open(f,errors='replace'):
        if l.startswith('agg#'): m=re.match(r'agg#(\d+) (.*)',l); agg[m[1]]=m[2]
        elif l.startswith('static#'): m=re.match(r'static#(\d+) (.*)',l,re.S); st[m[1]]=m[2][:400]
        elif l.startswith('fn#'):
            m=re.match(r'fn#(\d+) (?:[a-z]+ )*(\S+?)\(',l)
            if m: cur=m[2]; body[cur]=[re.sub(r'^fn#\d+ ','',l)]
        elif cur:
            body[cur].append(l)
            if l.startswith('}'): cur=None
    # an aggregate by its shape, its own references by theirs one level deep
    shape=lambda n,d=0: re.sub(r'agg#(\d+)',lambda m:'<'+(shape(m[1],d+1) if d<3 and m[1] in agg else '~')+'>',agg.get(n,'?'))
    sh={}
    def A(m):
        if m[1] not in sh: sh[m[1]]=shape(m[1])
        return '['+sh[m[1]]+']'
    def norm(b):
        t=''.join(b); t=re.sub(r'agg#(\d+)',A,t); t=re.sub(r'fn#\d+ ','',t); t=re.sub(r'extern#\d+ ','',t); t=re.sub(r'static#(\d+)',lambda m:'S'+re.sub(r'fn#\d+','fn',st.get(m[1],'?')),t); return t
    return body,norm
P=[prog(f) for f in sys.argv[1:3]]
stm=lambda b:sum(1 for l in b if l.startswith('    '))
tot=same=0;n=k=0;g=collections.defaultdict(lambda:[0,0]);ex=[]
for f in P[0][0]:
    if f not in P[1][0] or not f.startswith('_V') or not group(f)[1].startswith('std'): continue
    p,rest=seg(f)
    if rest.replace('$poll','').startswith('_T'): continue
    a,b=P[0][0][f],P[1][0][f]; s=stm(a); tot+=s;n+=1
    q=P[0][1](a)==P[1][1](b)
    same+=s*q;k+=q; x=g[group(f)[1]]; x[0]+=s;x[1]+=s*q
    if not q: ex.append((s,f))
print(f'plain std functions in both: {n}, {tot} lines; the same code: {k} = {100*k/n:.0f}%, {same} lines = {100*same/tot:.0f}%')
print('files with differing code:',[(f,v[0]-v[1]) for f,v in sorted(g.items(),key=lambda x:x[1][1]-x[1][0])[:14]])
import difflib
for s,f in sorted(ex,reverse=True)[:4]:
    a=P[0][1](P[0][0][f]).split('\n');b=P[1][1](P[1][0][f]).split('\n'); d=[x[:170] for x in difflib.unified_diff(a,b,lineterm='',n=0) if x[0] in '+-' and x[:3] not in('+++','---')]
    print('##',f[:90],len(d)); print('\n'.join(d[:5]))
