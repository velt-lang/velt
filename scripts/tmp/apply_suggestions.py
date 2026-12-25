# apply rustc's own suggestions of the kinds listed; repeat until none is left; print the rest
import re,json,subprocess,sys,collections
OK=('Box::new','unboxing the value','dereferencing the box','consider dereferencing','as_deref')
def round_():
    out=subprocess.run(['cargo','check','--message-format=json','--keep-going']+sys.argv[1:],capture_output=True,text=True).stdout
    ed=collections.defaultdict(dict); rest=[]
    for l in out.splitlines():
        try: m=json.loads(l).get('message')
        except Exception: continue
        if not isinstance(m,dict) or m.get('level')!='error': continue
        done=False
        for c in m['children']:
            sp=[x for x in c['spans'] if x.get('suggested_replacement') is not None]
            if sp and any(k in c['message'] or any(k in x['suggested_replacement'] for x in sp) for k in OK):
                if any(not x['file_name'].startswith('crates/') for x in sp): continue
                for x in sp: ed[x['file_name']][(x['byte_start'],x['byte_end'])]=x['suggested_replacement']
                done=True; break
        if not done and re.search(r'expected `Option<Box<\w+>>`, found `Option<\w+>`',m['rendered']):
            for x in m['spans']:
                if x['is_primary']:
                    b=open(x['file_name'],'rb').read(); t=b[x['byte_start']:x['byte_end']].decode()
                    ln=x['text'][0]['text'].strip() if x['text'] else ''
                    new=f'{t}: {t}.map(Box::new)' if re.fullmatch(r'\w+',t) and re.search(r'(^|[{,] *)'+t+r'( *[,}]|$)',ln) and not re.search(r'\w+: *'+t+r'\b',ln) else f'{t}.map(Box::new)'
                    ed[x['file_name']][(x['byte_start'],x['byte_end'])]=new; done=True
        if not done and re.search(r'expected `Option<&(mut )?\w+>`, found `Option<&(mut )?Box<\w+>>`',m['rendered']):
            for x in m['spans']:
                if x['is_primary']:
                    b=open(x['file_name'],'rb').read(); t=b[x['byte_start']:x['byte_end']].decode()
                    new=t.replace('.as_ref()','.as_deref()').replace('.as_mut()','.as_deref_mut()')
                    if new==t: new=t+('.map(|t| &mut **t)' if 'Option<&mut' in m['rendered'] else '.map(|t| &**t)')
                    ed[x['file_name']][(x['byte_start'],x['byte_end'])]=new; done=True
        if not done: rest.append(m['rendered'])
    n=0
    for f,es in ed.items():
        b=open(f,'rb').read(); last=len(b)+1
        for (a,z),t in sorted(es.items(),reverse=True):
            if z>last: continue
            b=b[:a]+t.encode()+b[z:]; last=a; n+=1
        open(f,'wb').write(b)
    return n,rest
last=None
for _ in range(6):
    n,rest=round_()
    print('applied',n,'rest',len(rest))
    if not n or (n,len(rest))==last: break
    last=(n,len(rest))
for x in rest[:45]: print(x[:700])
