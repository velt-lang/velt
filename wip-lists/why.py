import sys,re,collections; exec(open('/tmp/w82t/grp2.py').read().split("A,B=load")[0])
for name,lg,df in (('http_hello','/tmp/w82t/._http_hello-w.log','/tmp/w82t/._http_hello.defs'),('chat','/tmp/w82t/chat_main-w.log','/tmp/w82t/chat_main.defs')):
    D={}
    for l in open(df,errors='replace'):
        m=re.match(r'XDEF (\S+) gen=(\d+) async=(\w+) method=(\w+) throws=(\w+) sig=(\S*) entry=(\w+)',l)
        if m: D[m[1]]=dict(gen=int(m[2]),a=m[3]=='true',m=m[4]=='true',t=m[5]=='true',sig=m[6],e=m[7]=='true')
    B=log(lg); first=collections.defaultdict(lambda:[0,0]); any_=collections.defaultdict(lambda:[0,0]); only=collections.defaultdict(lambda:[0,0]); sigs=collections.Counter(); tot=[0,0]; miss=[0,0]; comb=collections.Counter(); std=0
    names={'C':'a class object','F':'a function value','D':'an interface or any','A':'an array','O':'an option','S':'an object type or union','T':'a tuple','X':'something else (a promise, a map, a type parameter)'}
    for f,s in B.items():
        if not f.startswith('_V') or not group(f)[1].startswith('std'): continue
        p,rest=seg(f); r=rest.replace('$poll','')
        if r.startswith('_T'): continue
        tot[0]+=1; tot[1]+=s
        clo='closure' in f; key=f.replace('$poll','')
        key=re.sub(r'(_LA|\$\w+)$','',key)
        d=D.get(key)
        if d is None and not clo: miss[0]+=1; miss[1]+=s; continue
        why=[]
        if clo: why.append('a closure (made where its variables are)')
        if d:
            if d['a'] or '$poll' in f: why.append('async')
            if d['t']: why.append('may throw')
            if d['m'] : why.append('a method')
            if d['sig']: why.append('takes or gives more than numbers and strings')
            if not d['e']: why.append('its module is not on the list')
        elif '$poll' in f: why.append('async')
        if not why: why.append('none of these')
        for w in why: any_[w][0]+=1; any_[w][1]+=s
        comb[' + '.join(why)]+=s
        if len(why)==1: only[why[0]][0]+=1; only[why[0]][1]+=s
        for c in set(d['sig']) if d else (): sigs[names[c]]+=s
    print(f'== {name}: plain std functions {tot[0]} with {tot[1]} statements; not found by name {miss}')
    for k,v in sorted(any_.items(),key=lambda x:-x[1][1]): print(f'  {k:50} holds back {v[0]:5} fn {v[1]:6} st = {100*v[1]/tot[1]:.0f}%; alone {only[k][0]:4} fn {only[k][1]:5} st')
    print('  combinations:',[(k,v) for k,v in comb.most_common(9)])
    print('  what crosses (statements of functions with one):',sigs.most_common())
