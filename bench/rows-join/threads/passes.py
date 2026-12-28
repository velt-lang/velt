import subprocess,re,os,sys,statistics as st
D='/home/user/b9'; S=sys.argv[1]; k=sys.argv[2] if len(sys.argv)>2 else 'th'
b={'HOME':D+'/coldh/thr-tu','PATH':os.environ['PATH'],'TMPDIR':D+'/tmp','VELT_BUILD_STAMP':'off','VELT_CACHE_WARM':'off','VELT_TRIAL_CATCH':'1','VELT_SEMA_TIMINGS':'1'}
V={'plain':{},'t1':{'VELT_TRIAL_PUT':'1'},'t4':{'VELT_TRIAL_PUT':'4','VELT_TRIAL_ORDER':'long','VELT_TRIAL_CHUNK':'1'}}
V={'plain':{},'t1':{'VELT_TRIAL_PUT':'1'},'c16':{'VELT_TRIAL_PUT':'4'},'quart':{'VELT_TRIAL_PUT':'4','VELT_TRIAL_CHUNK':'2630','VELT_TRIAL_FIXED':'1'},'c256':{'VELT_TRIAL_PUT':'4','VELT_TRIAL_CHUNK':'256'}}
for v in list(V)[1:]: V[v].update(VELT_TRIAL_THREADS='1',VELT_TRIAL_MOVE='1')
R={v:{} for v in V}; order=[]
for r in range(7):
    for v,e in V.items():
        s=subprocess.run([D+f'/pk/{k}/bin/veltc','check','main.velt'],cwd=S,env={**b,**e},capture_output=True,text=True).stderr
        if r==0: open(f'{D}/out/passes-{v}.txt','w').write(s)
        for l in s.split('\n'):
            m=re.match(r'velt-sema: +(.*?):? +([\d.]+) ?ms',l) or re.match(r'velt-sema: +([\d.]+) ?ms +(.*)',l)
            if m:
                a,c=m.groups()
                if re.match(r'^[\d.]+$',a): a,c=c,a
                R[v].setdefault(a,[]).append(float(c)); a in order or order.append(a)
print(' '*60,*[f'{v:>8}' for v in V])
for a in order:
    x=[st.median(R[v].get(a,[0])) for v in V]
    if max(abs(y-x[0]) for y in x)>6 or x[0]>150: print(f'{a[:60]:60}',*[f'{y:8.1f}' for y in x])
