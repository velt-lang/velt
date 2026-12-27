B='/home/user/b9/'
s=open(B+'tmp/fncalls.py').read(); s=s[:s.index('a=load(')]; exec(s)
R=[load(B+'tmp/'+f) for f in ('cl.0.6.0b.20675.out','cl.b15.20922.out','cl.b15unit.22062.out')]
ks=[k for k in set().union(*(r[1] for r in R)) if 'velt_sema' in k]; ks.sort(key=lambda k:-max(R[1][1][k],R[2][1][k]))
with open(B+'sc/bench/rows-wip/lists/sema-calls.txt','w') as o:
    o.write('velt_sema, http_hello after an edit: calls and own instructions (thousands): 0.6.0 | b15 | b15 with the unit\n')
    for k in ks[:400]: o.write(' | '.join(f'{r[0][k]:8} {r[1][k]/1e3:8.0f}' for r in R)+'  '+k[:150]+'\n')
for w in ('trial_frames','mentions_err_var','Frame as core::clone::Clone>::clone','FnCx>::expr'):
    print(w,[sum(v for k,v in r[0].items() if k.endswith(w)) for r in R])
for w in ('mentions_err_var','trial_frames'): print('callers of',w,'unit',[(p[-70:],v) for (p,c),v in R[2][3].most_common() if c.endswith(w) and not p.endswith(w)][:6])
