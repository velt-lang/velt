import os,sys
s=open('/home/user/b9/batch.py').read(); sys.argv=['x','ub','1','1','1','b16=b16=tb16','b16+p=b16=tb16']; exec(s[:s.index("try: prep()")])
o=open(D+'/tmp/tr16.log','w')
try:
  for p,cmd in (('todo-api','build'),('chat-server','check'),('http_hello','build')):
    for c in ('b16+p',):
      fresh(c); ed(c,p,'warm'); velt(c,p); restore()
      for n in range(3):
        ed(c,p,f'tr {n}'); f=CF[c][1](p); x=[] if cmd=='check' else ['-o',D+'/tr/say','--timings']; e={**E(c),'VELT_UNITS_SAY':'1','VELT_SEMA_TIMINGS':'1'}
        q=subprocess.run([CF[c][0],cmd,f,*x],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); restore(); o.write(f'==== {p} {cmd} {c} {n}\n{q.stderr}\n')
        L_=q.stderr.splitlines(); t=q.stderr.split('velt-sema: totals')[-1].splitlines()
        if n: print('====',p,cmd,c,n,'|',[l for l in L_ if 'velt-units' in l or 'over' in l.lower()][:8]); print('\n'.join(l for l in t if ' ms' in l and float(re.search(r'([\d.]+) ms',l)[1])>=12)) if n==2 else 0
finally: restore()
