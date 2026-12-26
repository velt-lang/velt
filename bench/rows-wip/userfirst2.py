"""userfirst.py <n>: first builds as a user has them, the packages fetched and sqlite's C built before (by another program), nothing set"""
import sys; n0=sys.argv[1]; src=open('/home/user/b9/user.py').read(); i=src.index("try:\n    for c in CF:\n"); sys.argv=['x','0',n0]; exec(src[:i])
import collections
def seed(c):
    "what other programs of the user left that is no program's own: fetched packages, sqlite's library, and in 'units' the packages' unit"
    shutil.rmtree(home(c),ignore_errors=True); shutil.copytree(home(c)+'-warm',home(c),symlinks=True)
MODES=[('0.6.0','-'),('0.6.0 b','-'),('trial 3','no unit yet'),('trial 3','unit there')]
t='trial 3'
try:
    # fetched once with programs of no server, then what they compiled is not kept: only home/cache (git, native) is taken over
    seed(t)
    for p in P:
        ed(t,p,'fetch'); velt(t,p); k=time.time(); time.sleep(1.5)
        while makers() and time.time()-k<120: time.sleep(.5)
    k=time.time()
    while makers() and time.time()-k<120: time.sleep(.5)
    time.sleep(2); restore(); H=home(t)
    keep=D+'/u/keep'; shutil.rmtree(keep,ignore_errors=True); shutil.copytree(H,keep,symlinks=True)
    print('in the home:',sorted(os.listdir(H+'/.velt')),'units',[(os.path.basename(f)[-12:],s) for f,s in units(t).items()],flush=True)
    A=collections.defaultdict(list)
    for p in ('chat-app','chat-server'):
        for n in range(F):
            for c,mode in MODES[n%4:]+MODES[:n%4]:
                seed(c)
                if c==t:
                    for x in os.listdir(keep+'/.velt'):
                        if x!='build-cache' and not os.path.exists(H+'/.velt/'+x): shutil.copytree(keep+'/.velt/'+x,H+'/.velt/'+x,symlinks=True)
                        elif x!='build-cache' and os.path.isdir(keep+'/.velt/'+x): shutil.copytree(keep+'/.velt/'+x,H+'/.velt/'+x,symlinks=True,dirs_exist_ok=True)
                    if mode=='unit there': shutil.copytree(keep+'/.velt/build-cache/v5/std-unit',H+'/.velt/build-cache/v5/std-unit',dirs_exist_ok=True)
                ed(c,p,f'first {n} {mode}'); r,_=velt(c,p); A[p,c,mode].append(r); answers(c,p,f'first {n} {mode}'); restore()
                k=time.time()
                while c==t and mode!='unit there' and time.time()-k<60 and (makers() or time.time()-k<2): time.sleep(.3)
        for c,mode in MODES:
            r=A[p,c,mode]; m=lambda x: st.median(y[x] for y in r); print(f"{p:12}first {c:8} {mode:12} n={len(r)} wall {m('wall'):5.0f} best {min(y['wall'] for y in r):5.0f} cpu {m('cpu'):5.0f} | "+' '.join(f'{s} {m(s):.0f}' for s in S+('generate',)),flush=True)
finally: restore()
print('userend',flush=True)
