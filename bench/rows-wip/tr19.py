import os,sys
s=open('/home/user/b9/batch.py').read(); sys.argv=['x','ub','1','1','1','b16=b16=tb16','b16+a=b16=tb16','b15=b15=tb15']; exec(s[:s.index("try: prep()")])
try:
  for p in ('wordfreq',):
    for c in ('b16','b16+a','b15'):
      fresh(c); ed(c,p,'warm'); velt(c,p); restore()
      for n in range(2):
        ed(c,p,f'tr {n}'); f=CF[c][1](p); q=subprocess.run([CF[c][0],'build',f,'-o',D+'/tr/say'],cwd=os.path.dirname(f),env={**E(c),'VELT_UNITS_SAY':'1','VELT_SEMA_TIMINGS':'1'},capture_output=True,text=True); restore(); print(p,c,n,[l for l in q.stderr.splitlines() if 'velt-units' in l],[l for l in q.stderr.split('velt-sema: totals')[-1].splitlines() if 'bodies' in l or '  check  ' in l])
finally: restore()
