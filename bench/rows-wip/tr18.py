import os,sys
s=open('/home/user/b9/batch.py').read(); sys.argv=['x','ub','1','1','1','b16=b16=tb16','b16+p=b16=tb16']; exec(s[:s.index("try: prep()")])
p='readfile'; c='b16+p'
def go(tag,env,n=0):
    ed(c,p,f'{tag} {time.time()}'); f=CF[c][1](p); e={**E(c),'VELT_UNITS_SAY':'1',**env}; e={k:v for k,v in e.items() if v}; q=subprocess.run([CF[c][0],'build',f,'-o',D+'/tr/say'],cwd=os.path.dirname(f),env=e,capture_output=True,text=True); restore(); print(tag,'|',[l[12:] for l in q.stderr.splitlines()])
own=home(c)+'/.velt/build-cache/v5/std-unit/own'
try:
    fresh(c); go('hand-made units there, packages on',{}); go('the same, packages setting off',{'VELT_UNITS_PACKAGES':''}); go('packages=1',{'VELT_UNITS_PACKAGES':'1'})
    shutil.rmtree(own); go('no units of its own, packages on',{})
    print(os.listdir(own) if os.path.isdir(own) else 'no own')
finally: restore()
