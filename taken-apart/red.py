#!/usr/bin/env python3
"""red.py <in> <out>: fewest lines for which the join prints EMPTY and Node doesn't"""
import subprocess,sys,os
from concurrent.futures import ThreadPoolExecutor
W='/home/user/w/'; env=dict(os.environ,VELT_ZIG=open(W+'zigpath').read().strip(),VELT_HOME=W+'wr/home',VELT_BUILD_CACHE=W+'wr/c-j22m',VELT_STD=W+'j22/std',VELT_UNITS='off',VELT_BUILD_STAMP='off')
os.makedirs('rd',exist_ok=True); n=[0]
def bad(lines):
    n[0]+=1; f=f'rd/t{n[0]}'; open(f+'.velt','w').write('\n'.join(lines)+'\n')
    try:
        b=subprocess.run([W+'t-j22/velt','build',f+'.velt','-o',f],env=env,capture_output=True,timeout=60)
        if b.returncode: return False
        o=subprocess.run(['./'+f],capture_output=True,text=True,timeout=5).stdout
        if 'EMPTY' not in o: return False
        open(f+'.mts','w').write('\n'.join(lines)+'\n')
        m=subprocess.run(['node','--no-warnings','--experimental-transform-types',f+'.mts'],capture_output=True,text=True,timeout=10)
        return m.returncode==0 and 'EMPTY' not in m.stdout
    except subprocess.TimeoutExpired: return False
    finally:
        for e in('','.o','.entry.o','.link-stamp','.build-stamp'):
            try: os.remove(f+e)
            except OSError: pass
L=[l for l in open(sys.argv[1]).read().split('\n') if l.strip()]
def blocks(L):
    # single lines, runs, and balanced blocks
    c=[]
    for i,l in enumerate(L):
        d=l.count('{')+l.count('(')+l.count('[')-l.count('}')-l.count(')')-l.count(']')
        if d>0:
            j=i; k=d
            while k>0 and j+1<len(L): j+=1; m=L[j]; k+=m.count('{')+m.count('(')+m.count('[')-m.count('}')-m.count(')')-m.count(']')
            c.append((i,j))
        elif d==0: c.append((i,i))
    return sorted(c,key=lambda x:x[0]-x[1])
assert bad(L); print(len(L))
ex=ThreadPoolExecutor(4); go=True
while go:
    go=False; c=blocks(L); i=0
    while i<len(c):
        g=c[i:i+4]; T=[L[:a]+L[b+1:] for a,b in g]
        for (a,b),t,r in zip(g,T,ex.map(bad,T)):
            if r:
                L=t; go=True; c=blocks(L); i=max(0,min(i,len(c)-1)); open(sys.argv[2],'w').write('\n'.join(L)+'\n'); print(len(L),flush=True); break
        else: i+=4
print('done',n[0])
