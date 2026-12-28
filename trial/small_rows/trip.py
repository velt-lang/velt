"""trip.py N base new names: base, the base again (own home) and new, in random order each round: the median of each round's difference with a 95 % range (bootstrap)"""
import os,sys,random; N=int(sys.argv[1]); b,n=sys.argv[2:4]; names=sys.argv[4:]; D0='/home/user/rows/'
os.environ['SIDES']=f'{b}={D0}{b},{b}again={D0}{b},{n}={D0}{n}'; sys.argv=['x','none']
exec(open('/home/user/rows/condA.py').read().split("if __name__")[0])
random.seed(1)
def med(d):
    m=sorted(st.median(random.choices(d,k=len(d))) for _ in range(2000)); return f'{st.median(d):+6.2f} [{m[50]:+.2f} .. {m[1949]:+.2f}]'
h=env(b+'again')['HOME']
if not os.path.isdir(h): shutil.copytree(env(b)['HOME'],h,symlinks=True)
for p in names:
    R={s:[] for s in S}
    for k in range(-3,N):
        o=list(S); random.shuffle(o)
        for s in o:
            w,_=build(s,p,f'{k} {time.time()}')
            if k>=0: R[s].append(w)
    A,A2,B=R.values(); base=[(x+y)/2 for x,y in zip(A,A2)]
    print(f'{p:11}{b} {st.median(A):6.1f} again {st.median(A2):6.1f} {n} {st.median(B):6.1f} | control {med([y-x for x,y in zip(A,A2)])} | {n} against both {med([y-x for x,y in zip(base,B)])}',flush=True)
