s=open('/home/user/b9/tmp/pf.py').read(); exec(s[:s.index('try:\n    for p in')])
_E=E
E=lambda c:{**_E(c),'VELT_UNITS':'auto'}
p='http_hello'
try:
    for c in ('b15',):
        fresh(c); ed(c,p,'w'); one(c,p); restore(); ed(c,p,'cs'); n='b15unit'; one(c,p,('valgrind','--tool=cachegrind','--cache-sim=yes','--branch-sim=yes','--LL=33554432,16,64',f'--cachegrind-out-file={D}/tmp/cs.{n}.%p.out','--trace-children=yes',f'--log-file={D}/tmp/cs.{n}.%p')); restore()
finally: restore()

