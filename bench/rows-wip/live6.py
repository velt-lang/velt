import io,contextlib
with contextlib.redirect_stdout(io.StringIO()): exec(open('/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad/live5.py').read().split("dup('v',full)")[0])
def body(n,s):
    with contextlib.redirect_stdout(io.StringIO()): E=go5(n,s)
    seen=collections.Counter(); first={}; live=set()
    for i,l in enumerate(E):
        p=l.split(' ')
        if p[0]=='BODY' and p[2].startswith('std'): seen[p[1]]+=1; first.setdefault(p[1],l)
        elif p[0]=='LIVE': live.add(p[1])
    dead=[i for i in seen if i not in live]; print(n,'std bodies checked',sum(seen.values()),'different',len(seen),'times each',collections.Counter(seen.values()).most_common(4),'never live',len(dead)); m=collections.Counter(first[i].split(' ')[2].rsplit('/',1)[0] for i in dead); print('   never live, by folder',m.most_common(16)); return E,seen,first,live
r=body('v',full); r2=body('stub',no)
A={ ' '.join(r2[2][i].split(' ')[2:]) for i in r2[1]}; more=[i for i in r[1] if ' '.join(r[2][i].split(' ')[2:]) not in A]; print('checked in v, not in stub:',len(more),collections.Counter(r[2][i].split(' ')[2].rsplit('/',1)[0] for i in more).most_common(16))
E0=r[0]; idx={}
for n,l in enumerate(E0):
    if l.startswith('BODY') and l.split(' ')[1] in set(more) and l.split(' ')[1] not in idx: idx[l.split(' ')[1]]=n
f=sorted(idx.values())[:3]; print('first of them at',f)
for n in f[:2]: print('  ...'); print('\n'.join('   '+x[:170] for x in E0[max(0,n-6):n+3]))
