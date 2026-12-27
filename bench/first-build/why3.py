import sys,os; PR=sys.argv[1].split(','); src=open('/home/user/b9/b4.py').read(); i=src.index("for p in ('http_hello'"); os.environ['TAG']='v4'; sys.argv=['x','0']; exec(src[:i])
for p in PR:
    for c in ('roots',):
        SRC[c,p]=open(f'{tree(c)}/{P[p][0]}').read(); D2={}
        try:
            with turn(c):
                for n in range(3):
                    keep(c,'v4',lambda: warmstd(c)); inst(c,p); f=f'{PROG}/{P[p][0]}'; edit(c,p,f'why{n}')
                    q=subprocess.run([SIDES[c],'build',f,'-o',f'{D}/tr/{c}-{p}','--timings','-v'],cwd=os.path.dirname(f),env=dict(env(c,p),VELT_LOWER_PROFILE='1' if n==2 else ''),capture_output=True,text=True); settle(); e=q.stderr
                    for m in re.finditer(r'^velt: (\s*\S.*?)\s+([\d.]+) ms',e,re.M): D2.setdefault(m[1].strip(),[]).append(float(m[2]))
        finally: open(f'{tree(c)}/{P[p][0]}','w').write(SRC[c,p])
        print(p,c,' '.join(f'{x} {st.median(v):.0f}' for x,v in D2.items() if st.median(v)>3),'| units:',[l[12:160] for l in e.splitlines() if 'velt-units' in l],flush=True)
