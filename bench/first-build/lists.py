import sys; sys.argv=['x','0','hello','hello']; exec(open('/home/user/b/s2/step1.py').read().split("if __name__")[0]); import struct
E0=env
def ents(kind='counted'):
    d=glob.glob(H+f'/.velt/build-cache/v*/{kind}')[0]; o={}
    for i in glob.glob(d+'/*.idx'):
        x=open(i,'rb').read(); pk=open(i[:-3]+'pack','rb').read() if os.path.exists(i[:-3]+'pack') else b''
        for j in range(0,len(x),56):
            off,ln=struct.unpack('<QI',x[j+32:j+44])
            if ln<16384: o[x[j:j+32]]=pk[off:off+ln].decode()
    for f in glob.glob(d+'/large/*/*'):
        if os.path.isfile(f) and '.' not in os.path.basename(f): o[bytes.fromhex(''.join(f.split('/')[-2:]))]=open(f,'rb').read()[16:].decode()
    return o
def tagged(t):
    out=[];cur='';n={}
    for l in t.split('\n')[1:]:
        if l[:1]==' ': out.append(cur+l)
        elif len(l)==1: n[l]=n.get(l,-1)+1; cur=f'{l}{n[l]}'
        else: out.append(l)
    return out
fresh(); base=ents()
if 1:
    for k,v in base.items():
        s=[l for l in tagged(v) if l.startswith('t11 ')]
        if s: print('warm entry with shaped records:',len(v),s)
    print('starter shaped/record types:',[l for t in ents('counted-start').values() for l in tagged(t) if 'Record' in l or l.startswith('t11')][:6])
for p in ('http_hello','regex_server'):
    SRC={p:open(f'{T}/examples/{p}.velt').read()}; R=[]
    for off in (0,1):
        env=(lambda prof=False: dict(E0(prof),VELT_COUNTED_START='off')) if off else E0
        fresh(); build(p,'one'); n=[v for k,v in ents().items() if k not in base]; assert len(n)==1; R.append(tagged(n[0])); 
    a,b=map(set,R); print(p,'only after the start:',[x[:140] for x in sorted(a-b)][:12],len(a-b),'| only from nothing:',[x[:140] for x in sorted(b-a)][:12],len(b-a))
print('---'); fresh()
for k,v in ents().items():
    L=tagged(v); m=[l for l in L if l.startswith('k0')]; t=[l for l in L if l[:3] in('t0 ','t1 ') and l[3:] in ('u64[]','usize[]','usize','Option<string>[]','string[]','u8[]','i64[]','dyn std/prelude/dynamic::any[]')]
    if t: print(len(v),'package modules',len(m),'socket' if any('websocket/accept' in x for x in m) else '',sorted(t))
