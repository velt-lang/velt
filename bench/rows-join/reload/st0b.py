import re,sys,collections
for n in ('service','progs'):
    t=open(f'/home/user/b9/st0/sums-{n}.txt').read().split('EDIT ')[1:]; C=collections.Counter(); tot=0; big=collections.Counter()
    for e in t:
        head,*ls=e.strip().split('\n')
        if not head.endswith(' ok'): continue
        tot+=1; prev=(0,0,'own same'); anyo=False; own=False
        for l in ls:
            m=re.match(r'(.*?)\|(own \w+)\|info (\d+) \[.*?\]\|defs (\d+) \[.*?\]\|defs\+',l)
            if not m: continue
            r,o,i,d=m[1],m[2],int(m[3]),int(m[4])
            if r=='bodies again': prev=(i,d,o); continue
            up=i>prev[0] or d>prev[1]
            if up: C[r,'others']+=1; anyo=True; big[max(i-prev[0],d-prev[1])]+=1
            if o!=prev[2]: C[r,'own']+=1; own=True
            prev=(i,d,o)
        C['any others']+=anyo; C['own differs']+=own; C['neither']+=not(anyo or own); C['own differs, others not']+=own and not anyo
    print(n,tot,dict(C),'how many others:',sorted(big.items()))
