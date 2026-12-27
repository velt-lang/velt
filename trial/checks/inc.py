import re,glob
for p in ('s20','svc'):
    tot=0; own=[0,0]; parents={}
    for f in glob.glob(f'/home/user/rows/cg/{p}.out*'):
        names={}; cur=cal=None; pend=0
        for l in open(f,errors='replace'):
            m=re.match(r'(c?)fn=\((\d+)\)(?: (.*))?',l)
            if m:
                if m.group(3): names[m.group(2)]=m.group(3).strip()
                if m.group(1): cal=m.group(2)
                else: cur=m.group(2)
            elif l.startswith('calls='): pend=int(l[6:].split()[0])
            elif l[0] in '0123456789+-*':
                v=int(l.split()[1])
                if pend:
                    if 'circular::held' in names.get(cal,''): q=parents.setdefault(names.get(cur,cur)[:70],[0,0]); q[0]+=pend; q[1]+=v
                    pend=0
                else:
                    tot+=v
                    if 'circular::held' in names.get(cur,''): own[0]+=v
    print(p,'all',tot/1e6,'M; held own',own[0]/1e6,'M',parents)
