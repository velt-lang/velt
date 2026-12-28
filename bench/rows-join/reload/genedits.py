# genedits.py <dir> <seed> <n>: body edits as people make them, one line each (kind, file, text, instead); text stands once in its file
import re,sys,random,glob,os
d,seed,n=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); R=random.Random(seed)
FN=re.compile(r'^(?P<ind> *)(?:export )?(?:static )?(?P<as>async )?(?:function )?(?P<name>\w+)(?:<[^>(]*>)?\((?P<ps>[^()]*)\)(?:: (?P<ret>[^{\n]+?))? \{\n(?P<body>(?:(?P=ind) +.*\n|\n)+?)(?P=ind)\}\n',re.M)
out=[]
def body_edits(f,src,m):
    b=m['body']; ind=m['ind']+'  '; ps=[p.strip() for p in m['ps'].split(',') if ':' in p]; ls=b.split('\n')[:-1]; res=[]
    if m['name'] in ('if','for','while','switch','catch') or not b.strip(): return
    top=[i for i,l in enumerate(ls) if l.startswith(ind) and not l.startswith(ind+' ')]
    simple=[i for i in top if re.match(r'\s*(?!return|const|let|throw|break|continue|\}|if|for|while)[\w.\[\]]+.*;$',ls[i])]
    head=lambda x: res.append((x[0],'\n'.join([ind+x[1]]+ls)+'\n'))
    def put(kind,i,new): res.append((kind,'\n'.join(ls[:i]+new+ls[i+1:])+'\n'))
    ctor=m['name']=='constructor'
    if not ctor:
        head(('call added','console.log("edited");')); head(('guarded return? throw added','if (Date.now() < 0) { throw new Error("edited"); }'))
        head(('closure added','const twice = (k: number) => k * 2; console.log(twice(2));'))
        if m['as']: head(('await added','await Promise.resolve();'))
    for p in ps:
        nm,ty=[x.strip() for x in p.split(':',1)]; nm=nm.strip('?.')
        if ctor: continue
        if re.match(r'^[\w]+\[\]$',ty): head(('param changed',f'{nm}.reverse();')); head(('param aliased',f'const other = {nm}; console.log(other.length);')); head(('param captured',f'const size = () => {nm}.length; console.log(size());'))
        elif ty=='string': head(('param read',f'console.log({nm}.length);')); head(('param captured',f'const size = () => {nm}.length; console.log(size());')); head(('param reassigned',f'{nm} = {nm} + "";'))
        elif ty=='number': head(('param reassigned',f'{nm} = {nm} + 1;'))
        elif re.match(r'^[A-Z]\w*$',ty): head(('param aliased',f'const other = {nm}; console.log(other === {nm});'))
    for i in simple:
        put('statement removed',i,[]); put('statement guarded',i,[f'{ind}if (Date.now() > 0) {{','  '+ls[i],ind+'}']); put('statement twice',i,[ls[i],ls[i]])
    for i,l in enumerate(ls):
        s=re.match(r'^(\s*)return ([^;]+);$',l)
        if s and not re.match(r'\s*(if|for|while).*[^{]$',ls[i-1] if i else ''): put('return through a variable',i,[f'{s[1]}const kept = {s[2]};',f'{s[1]}return kept;'])
        for a,c in [('.trim()','.trimEnd()'),('.toUpperCase()','.toLowerCase()'),('.push(','.unshift('),('Math.floor(','Math.ceil('),('.slice(','.substring('),('.get(','.get('),('.values()','.values()')]:
            if a!=c and a in l: put('callee swapped',i,[l.replace(a,c,1)])
        for a,c in [(' < ',' <= '),(' == ',' != '),(' === ',' !== '),(' > ',' >= '),(' && ',' || ')]:
            if a in l and re.match(r'\s*(if|while|return|const)',l): put('condition changed',i,[l.replace(a,c,1)])
        s=re.search(r'\b(\w+(?:\.\w+)*) \* (\w+(?:\.\w+)*)',l)
        if s: put('sum changed',i,[l.replace(s[0],f'({s[0]} + {s[1]})',1)])
        s=re.match(r'^(\s*)(\w+) \+= (.+);$',l)
        if s: put('sum changed',i,[f'{s[1]}{s[2]} += {s[3]};',f'{s[1]}{s[2]} += {s[3]};'])
    for k,nb in res: yield k,b,nb,m
for f in sorted(glob.glob(d+'/*.velt')):
    src=open(f).read()
    for m in FN.finditer(src):
        for k,b,nb,m in body_edits(f,src,m):
            whole=m[0]; new=whole[:m.start('body')-m.start()]+nb+whole[m.end('body')-m.start():]
            if src.count(whole)==1 and '\t' not in whole: out.append((k,os.path.basename(f),whole,new))
by={}
for e in out: by.setdefault(e[0],[]).append(e)
R2=[]; ks=sorted(by)
while len(R2)<n and any(by.values()):
    for k in ks:
        if by[k]: R2.append(by[k].pop(R.randrange(len(by[k]))))
for e in R2[:n]: print('\t'.join(x.replace('\n','␊') for x in e))
print(len(out),{k:len(v) for k,v in by.items()},file=sys.stderr)
