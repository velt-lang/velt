import subprocess,os,glob
exec(open('/home/user/b/lf/vi.py').read().split("def one")[0])
d='/home/user/b/lf/va/'
for f in sorted(f for f in glob.glob(d+'*.velt') if 'bad1' not in f):
    n=f[:-5]; o={}
    for m in ('0','1'):
        e=dict(base); 
        if m=='0': e.pop('VELT_VIEW_PAIRS')
        r=subprocess.run([V,'check',f],env=e,capture_output=True,text=True); o[m]=r.stdout+r.stderr
    same=o['0']==o['1']
    if n.endswith('bad1'): print('bad1',same,o['1'],'\n',sum('error' in l for l in o['1'].splitlines())); continue
    if not same or 'rror' in o['1']: print(os.path.basename(n),'check',same,[l for l in o['1'].splitlines() if 'error' in l][:4]); 
    if 'rror' in o['1']: continue
    for rel in ([],['--release']):
        r=subprocess.run([V,'run',*rel,f],env=base,capture_output=True,text=True); x=open(n+'.exp').read()
        print(os.path.basename(n),rel,'ok' if r.stdout==x and not r.returncode else ('DIFF',r.stdout[-400:],r.stderr[-600:],x))
