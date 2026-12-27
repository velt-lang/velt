"""sure.py <json> <key>: each side against the mean of 0.6.0 and its copy, round by round: median of the ratios, and between what 95 of 100 drawings of the rounds put the ratio of medians; every counted run's unit"""
import json,sys,random,statistics as st
random.seed(1); d=json.load(open(sys.argv[1]))
for k in ([sys.argv[2]] if len(sys.argv)>2 else d):
    A=d[k]; w={c:[y['wall'] for y in r] for c,r in A.items()}; n=len(w['0.6.0']); med=lambda c,I: st.median(w[c][i] for i in I); base=lambda I:(med('0.6.0',I)+med('0.6.0b',I))/2; I=range(n); print(k,f'n={n}; 0.6.0 {med("0.6.0",I):.0f} and {med("0.6.0b",I):.0f} ms, mean {base(I):.0f}')
    for c in w:
        q=sorted((med(c,J)/base(J)-1)*100 for J in ([random.randrange(n) for _ in I] for _ in range(4000))); p=[w[c][i]/((w['0.6.0'][i]+w['0.6.0b'][i])/2) for i in I]
        u=[y['units'] for y in A[c]]; print(f"  {c:7} {med(c,I):6.0f} ms {(med(c,I)/base(I)-1)*100:+5.1f}% (95 of 100: {q[100]:+.1f} .. {q[3900]:+.1f}); slower in {sum(x>1 for x in p)} of {n}; unit from disk in {sum(any('loaded from disk' in l for l in x) for x in u)}, sizes {sorted({l.split('(')[1].split(' ')[0] for x in u for l in x if 'loaded from disk' in l})}, one round in {sum(any('took 1 rounds' in l for l in x) for x in u)}, makers left {sum(y['left'] for y in A[c])}")
