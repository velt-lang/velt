"""prune.py <cut std> <out>: takes from every file with cut bodies what nothing in it names any more: private functions, constants, types and C declarations, then
imports, so a module that served only bodies isn't loaded. Exports stay."""
import sys,os,re,shutil,collections
src,dst=sys.argv[1:3]; code=open('/home/user/b9/cut.py').read(); a=code.index('KW={'); b=code.index("SRC=''.join"); exec(code[a:b])
W=re.compile(r'[A-Za-z_$][\w$]*'); N=collections.Counter(); HOLD=open('/home/user/b9/hold.txt').read().split()
def decls(s,T):
    "top-level declarations: (first token, last token)"
    out=[]; k=0
    while k<len(T):
        a=k; kw=None
        while k<len(T):
            t=T[k][0]
            if t=='@' and kw is None:
                k+=2
                while k<len(T) and T[k][0]=='.': k+=2
                if T[k][0]=='(': k=match(T,k)+1
                continue
            if kw is None and t in ('function','class','struct','interface','enum','const','let','type','import','extend','namespace') and not (t=='const' and T[k+1][0]=='function'): kw=t
            if t==';': k+=1; break
            if t=='{' and kw in ('class','struct','interface','enum','extend','namespace'): k=match(T,k)+1; break
            if t=='(' and kw=='function':
                e=match(T,k); b=body(T,e+1)
                if b is not None: k=match(T,b)+1; break
                k=e+1; continue
            k=match(T,k)+1 if t in O else k+1
        out.append((a,k,kw))
    return out
def words(s,T,a,b):
    w=collections.Counter()
    for t,i,j in T[a:b]:
        if t=='t' or t[0] in '`"' : w.update(W.findall(s[i:j]))
        elif W.fullmatch(t): w[t]+=1
    return w
def one(path):
    s=open(path).read(); n0=s.count('\n')
    while True:
        T=toks(s); D=decls(s,T); tot=words(s,T,0,len(T)); drop=[]
        for a,b,kw in D:
            tx=[t[0] for t in T[a:b]]; own=words(s,T,a,b)
            if kw=='import':
                if any(re.search(r'[/"]'+re.escape(x.split('/')[-1])+r'"\s*;?$',s[T[a][1]:T[b-1][2]]) for x in HOLD): continue
                m=re.match(r'import(\s+type)?\s*\{(.*?)\}\s*from',s[T[a][1]:T[b-1][2]],re.S)
                if not m:
                    m2=re.match(r'import\s+\*\s+as\s+(\w+)',s[T[a][1]:T[b-1][2]])
                    if m2 and tot[m2[1]]==1: drop.append((T[a][1],T[b-1][2],'')); N['import']+=1
                    continue
                items=[x.strip() for x in re.sub(r'//[^\n]*','',m[2]).split(',') if x.strip()]; keep=[]
                for x in items:
                    n=x.split()[-1]; loc=len(re.findall(r'(?<![\w$])'+re.escape(n)+r'(?![\w$])',m[2]))
                    if tot[n]>loc: keep.append(x)
                if len(keep)!=len(items):
                    o=s[T[a][1]:T[b-1][2]]; N['import' if not keep else 'import name']+=1
                    drop.append((T[a][1],T[b-1][2],'' if not keep else o[:m.start(2)]+' '+', '.join(keep)+' '+o[m.end(2):]))
                continue
            if '/prelude/' in path or 'export' in tx[:12] or kw in (None,'extend'): continue
            i=tx.index(kw); n=tx[i+1]
            if n in ('{','['): continue
            if 'function abort$abort' in s[T[a][1]:T[b-1][2]]: continue
            if n=='c' or (kw=='function' and n=='*'): n=tx[i+2]
            if tot[n]==own[n] : drop.append((T[a][1],T[b-1][2],'')); N[kw]+=1
        if not drop: break
        for a,b,r in sorted(drop,reverse=True): s=s[:a]+r+s[b:]
    open(path,'w').write(s)
shutil.rmtree(dst,ignore_errors=True); shutil.copytree(src,dst); done={l.split(':')[0] for l in open(src+'.cut')}
for f in sorted(done):
    try: one(dst+'/'+f)
    except Exception as e: N['not read']+=1; print('left as it was',f,type(e).__name__,e)
print(dict(N))
