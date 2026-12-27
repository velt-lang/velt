"said.py <batch json> [program]: medians in words, each row naming its state"
import json,sys,statistics as st
d=json.load(open(sys.argv[1])); N={'b15':"batch 15 (1c0a4aee4c)",'b16':"51e2ebe3dc, std's unit (what a user of this head gets)",'b16+a':"51e2ebe3dc, the unit forced with VELT_UNITS=always (no user gets it)",'b16+h':"51e2ebe3dc, std's unit + http-server in it, as the list lets it (what would ship; switched on by hand)",'b16+p':"51e2ebe3dc, std's unit + packages' unit, switched on by hand (no user gets it yet)"}
W={'first':'first build','edit':'build after an edit','check':'check after an edit','again':'check, nothing changed'}
for k,A in d.items():
    p,w=k.split('|')
    if len(sys.argv)>2 and p not in sys.argv[2].split(','): continue
    drop={c:sum(w=='first' and y['wall']<45 for y in r) for c,r in A.items()}; A={c:[y for y in r if w!='first' or y['wall']>=45] for c,r in A.items()}
    if any(drop.values()): print('  (left out, not a build:',drop,')')
    m=lambda c,x='wall':st.median(y[x] for y in A[c]); z,zc=[(m('0.6.0',x)+m('0.6.0 b',x))/2 for x in ('wall','cpu')]
    print(f"{p}, {W[w]}: 0.6.0 {m('0.6.0'):.0f} and {m('0.6.0 b'):.0f} ms (CPU {zc:.0f})")
    for c in N:
        if c in A and (c!='b16+p' or p in ('http_hello','todo-api','chat-app','chat-server')): print(f"  {m(c):5.0f} ms {(m(c)/z-1)*100:+4.0f} %, CPU {m(c,'cpu'):5.0f} {(m(c,'cpu')/zc-1)*100:+4.0f} %  {N[c]}")
