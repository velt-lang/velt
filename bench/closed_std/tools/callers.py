import re,glob,sys
t=''.join(open(f,errors='replace').read() for f in glob.glob('@WORK@/t1/cl/*')); D={}
for m in re.finditer(r'^define .*?^}',t,re.M|re.S):
    f=re.search(r'@"?([^"(]+)"?\(',m[0])[1]; D[f]=m[0]
sh=lambda f:re.sub(r'[PNM]\d+','.',f.replace('_V3std','').replace('__','_'))
for w in sys.argv[1:]:
    for f in D:
        if w in f: c=[(sh(g),len(re.findall(r'@"?'+re.escape(f)+r'"?\(',b))) for g,b in D.items() if g!=f and re.search(r'@"?'+re.escape(f)+r'"?\(',b)]; print(sh(f),D[f].count('\n'),'<-',c[:8])
