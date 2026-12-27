import os,re,subprocess,sys,glob,concurrent.futures as cf
R='/home/user/branches/key-order'; V='/home/user/b/velt_vi'
base={k:v for k,v in os.environ.items() if not k.startswith('VELT')}; base.update(VELT_STD='/home/user/b/std_vi',VELT_SUPPORT_LIB='/home/user/b/libvelt_support_vi.a',VELT_ZIG=open('/home/user/b/zigpath').read().strip(),VELT_BUILD_CACHE='off',VELT_HOME='/home/user/b/lf/home',VELT_VIEW_PAIRS='1')
def one(f):
    try: r=subprocess.run([V,'check',f],cwd=os.path.dirname(f),env=base,capture_output=True,text=True,timeout=300)
    except subprocess.TimeoutExpired: return f,'timeout',''
    o=r.stderr+r.stdout
    return f,('ICE' if 'ICE' in o or 'panicked' in o or 'internal error' in o else r.returncode),o[-1500:] if 'ICE' in o or 'panicked' in o else ''
if __name__=='__main__':
    F=sys.argv[1:] or sorted(f for f in glob.glob('/home/user/b/lf/g_vi/**/*.velt',recursive=True) if not re.search(r'/_|\.test\.velt|package\.velt|zz',f))
    c={}
    with cf.ThreadPoolExecutor(3) as ex:
        for n,(f,s,o) in enumerate(ex.map(one,F)):
            c[s]=c.get(s,0)+1
            if s in ('ICE','timeout'): print(f,s,o[:700],flush=True)
            if n%1000==999: print(n+1,c,flush=True)
    print('END',c)
