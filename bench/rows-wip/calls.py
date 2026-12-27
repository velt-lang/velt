s=open('/home/user/b9/tmp/pf.py').read(); exec(s[:s.index('try:\n    for p in')])
p='http_hello'
try:
    for c in ('0.6.0 b','b15'):
        fresh(c); ed(c,p,'w'); one(c,p); restore(); ed(c,p,'cs'); n=c.replace(' ',''); one(c,p,('valgrind','--tool=callgrind','--compress-strings=no','--compress-pos=no',f'--callgrind-out-file={D}/tmp/cl.{n}.%p.out','--trace-children=yes',f'--log-file={D}/tmp/cl.{n}.%p')); restore()
finally: restore()

