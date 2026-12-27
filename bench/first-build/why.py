import sys,os; PR=sys.argv[1].split(','); s=open('/home/user/b9/rows.py').read(); i=s.index("for p in os.environ.get("); sys.argv=['x','0']; exec(s[:i])
XENV['VELT_LOWER_PROFILE']='1'
K={c:sorted(glob.glob(W+'/keep-*-'+c))[-1] for c in ('base','head')}
for p in PR:
    for c in ('base','head'):
        SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read()
        if os.path.exists(W+'/home'): k+=1; os.rename(W+'/home',f'{W}/s-{stamp}-{k}')
        shutil.copytree(K[c],W+'/home',symlinks=True)
        try:
            with turn(c):
                subprocess.run([SIDES[c],'install'],cwd=f'{PROG}/examples',env=env(c,p),capture_output=True); settle(); f=f'{PROG}/{P[p][0]}'; edit(c,p,'why')
                q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}','--timings','-v'],cwd=os.path.dirname(f),env=env(c,p),capture_output=True,text=True); settle()
        finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
        e=q.stderr; open(f'{D}/out/why-{p}-{c}.txt','w').write(e)
        print(p,c,re.findall(r'pass \d+: ([\d.]+) ms',e),re.findall(r'(\d+) functions built as',e),re.findall(r'\(\d+ of \d+ functions from the build cache',e),' '.join(f'{m[1].strip()} {float(m[2]):.0f}' for m in re.finditer(r'^velt: (\s*\S.*?)\s+([\d.]+) ms',e,re.M) if float(m[2])>4))
        print('   ',[l[12:330] for l in e.splitlines() if re.search('grew|again:|without its',l)],'units:',[l[:150] for l in e.splitlines() if 'velt-units' in l][:3])
