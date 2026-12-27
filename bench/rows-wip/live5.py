import io,contextlib
with contextlib.redirect_stdout(io.StringIO()): exec(open('/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad/live2.py').read().split("sq='import")[0])
D='/home/user/b9'; p=D+'/st/sqv/src/functions/define.velt'; assert 'for (const c of name)' in open(p).read()
def go5(name,src):
    for n in range(2):
        f=f'{D}/st/chat2/bis_{name}.velt'; open(f,'w').write(src+f'// {n}\n'); e={x:os.environ[x] for x in ('PATH','VELT_ZIG')}; e.update(HOME=H,VELT_NATIVE_FROM_SOURCE='1',VELT_UNITS='off',VELT_SAY_LIVE='1',VELT_BUILD_CACHE=H+'/.velt/bc2',VELT_CLI=D+'/tr/veltcli',VELT_COMPILER=D+'/target/debug/velt',VELT_STD=D+'/next/std',VELT_SHARE=D+'/next/share/velt')
        q=subprocess.run([D+'/target/debug/velt','check',f],env=e,capture_output=True,text=True); os.replace(f,f'{D}/tmp/bis_{name}.velt')
    E=q.stderr.splitlines(); print(name,q.returncode,[l for l in E if l.startswith('ANYM')][:12]); 
    m=collections.Counter(l.split(' ')[2].rsplit('/',1)[0] for l in E if l.startswith('LIVE')); print('  ',m.most_common(12)); op=[l for l in E if 'live_methods.rs' in l]; print('   open_methods',len(op),op[:3]); return E
go5('v',full)
def dup(n,s):
    E=go5(n,s); ids=[l.split(' ')[1] for l in E if l.startswith('LIVE')]; c=collections.Counter(ids); print('   LIVE lines',len(ids),'different',len(c),'times each:',collections.Counter(c.values()).most_common(4))
dup('v',full); dup('stub',no)
