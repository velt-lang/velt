import re,sys
name={};src={};ans={}
L=open('/home/user/w/why.txt',errors='replace').read().split('\n')
st=[i for i,l in enumerate(L) if 'extra_keys::extraFrom (DefId(' in l]; 
for i,l in enumerate(L):
    if i<34000: continue
    m=re.match(r'can_throw: (.*?) \(DefId\((\d+)\)\) has \[(.*)\]$',l)
    if m: name[int(m[2])]=m[1]; src[int(m[2])]=m[3]; continue
    m=re.match(r'can_throw: (.*?) \[.*?\]: (true|false)',l)
    if m: ans[m[1]]=ans.get(m[1],False) or m[2]=='true'
byn={v:k for k,v in name.items()}
def kids(d): 
    s=src.get(d,''); return [int(x) for x in re.findall(r'(?:Fn|Body)\(DefId\((\d+)\)',s)]+[('init',int(x)) for x in re.findall(r'Inits\(DefId\((\d+)\)',s)],re.sub(r'\((?:Fn|Body|Inits)\(DefId\(\d+\)[^)]*\)[^)]*\),? ?','',s)
def show(d,dep,seen):
    k,rest=kids(d); print('  '*dep+name.get(d,str(d))[-70:],'ANS',ans.get(name.get(d)),'direct:',rest[:200])
    if d in seen or dep>5: return
    seen.add(d)
    for x in k:
        if isinstance(x,tuple): print('  '*(dep+1)+'inits of',x[1]); continue
        if x not in name: print('  '*(dep+1)+'?',x); continue
        if ans.get(name[x]) is not False: show(x,dep+1,seen)
for n in sys.argv[1:]:
    for q in byn:
        if q.endswith(n): show(byn[q],0,set())
