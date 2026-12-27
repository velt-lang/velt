import os,sys
s=open('/home/user/b9/batch.py').read(); sys.argv=['x','ub','1','1','1','b15=b15=tb15','b16=b16=tb16','b16+p=b16=tb16']; exec(s[:s.index("try: prep()")])
try:
  for c in ('b16','b16+p'):
    fresh(c)
    for n in range(4):
        ed(c,'http_hello',f'say {n}'); f=CF[c][1]('http_hello'); t=time.time(); q=subprocess.run([CF[c][0],'build',f,'-o',D+'/tr/say'],cwd=os.path.dirname(f),env={**E(c),'VELT_UNITS_SAY':'1'},capture_output=True,text=True); print(c,n,round(time.time()-t,2),'s',[l for l in q.stderr.splitlines() if 'velt-units' in l],[(os.path.basename(f)[-14:],os.path.getsize(f)) for f in glob.glob(home(c)+'/**/*.unit',recursive=True,include_hidden=True)],flush=True); time.sleep(1 if n<2 else 15)
finally: restore()
