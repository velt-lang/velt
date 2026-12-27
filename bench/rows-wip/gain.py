"gain.py <json> ...: what the guided build brings against the plain one, each row, and the middle; 0.6.0 beside"
import json,sys,statistics as st
P=[('b16','g16'),('b16+p','g16+p')]; G={}
for f in sys.argv[1:]:
    for k,A in json.load(open(f)).items():
        w=k.split('|')[1]; A={c:[y for y in r if w!='first' or y['wall']>=60] for c,r in A.items()}; n={c:len(r) for c,r in A.items()}
        m=lambda c,x='wall':st.median(y[x] for y in A[c]); z=(m('0.6.0')+m('0.6.0 b'))/2; b=lambda c:min(y['wall'] for y in A[c])
        for a,g in P:
            if a not in A: continue
            G.setdefault(a,[]).append(m(g)/m(a)-1); G.setdefault(a+' cpu',[]).append(m(g,'cpu')/m(a,'cpu')-1)
            print(f"{k:19}{a:6} 0.6.0 {m('0.6.0'):5.0f}/{m('0.6.0 b'):5.0f}  plain {m(a):5.0f} ({(m(a)/z-1)*100:+4.0f}%)  guided {m(g):5.0f} ({(m(g)/z-1)*100:+4.0f}%)  gain {(m(g)/m(a)-1)*100:+5.1f}%  cpu {(m(g,'cpu')/m(a,'cpu')-1)*100:+5.1f}%  best {(b(g)/b(a)-1)*100:+5.1f}%  runs {n[a]}/{n[g]}")
for a,v in G.items(): print(f'{a}: middle {st.median(v)*100:+.1f} %, worst {max(v)*100:+.1f}, best {min(v)*100:+.1f} ({len(v)} rows)')
v=G['b16']+G.get('b16+p',[]); print(f'all: middle {st.median(v)*100:+.1f} % ({len(v)} rows)')
