s=open('/home/user/b9/tmp/pf.py').read(); exec(s[:s.index('try:\n    for p in')])
p='http_hello'
try:
    for c in ('0.6.0 b','b15'):
        fresh(c); ed(c,p,'w'); one(c,p); restore(); ed(c,p,'cs'); n=c.replace(' ',''); one(c,p,('valgrind','--tool=cachegrind','--cache-sim=yes','--branch-sim=yes','--LL=33554432,16,64',f'--cachegrind-out-file={D}/tmp/cs.{n}.%p.out','--trace-children=yes',f'--log-file={D}/tmp/cs.{n}.%p')); restore()
        for x in glob.glob(f'{D}/tmp/cs.{n}.*'):
            if x.endswith('.out'): continue
            t=open(x).read()
            if '/velt' in re.search(r'Command: (\S+)',t)[1] and 'I refs' in t.replace('  ',' ').replace('   ',' ') or 'refs' in t: print(c,x.split('/')[-1]); print('\n'.join('  '+l.split('==')[-1].strip() for l in t.splitlines() if re.search(r'refs|misses|Mispred|rate',l)),flush=True)
finally: restore()
