src=open('/tmp/w82t/why.py').read(); import re
exec(src.split("for name,lg,df in")[0])
import collections
def load_(lg,df):
    D={}
    for l in open(df,errors='replace'):
        m=re.match(r'XDEF (\S+) gen=(\d+) async=(\w+) method=(\w+) throws=(\w+) sig=(\S*) entry=(\w+)',l)
        if m: D[m[1]]=(m[3]=='true',m[4]=='true',m[5]=='true',set(m[6]),m[7]=='true')
    R=[];
    for f,s in log(lg).items():
        if not f.startswith('_V') or not group(f)[1].startswith('std'): continue
        p,rest=seg(f)
        if rest.replace('$poll','').startswith('_T'): continue
        clo='closure' in f; d=D.get(re.sub(r'(_LA|\$\w+)$','',f.replace('$poll','')))
        if d is None: d=(False,False,False,{'?'},False)
        R.append((s,group(f)[1],{'closure'} if clo else set(),d,'$poll' in f))
    return R
steps=[('today: free functions of numbers and strings, listed modules',set(),False,False,False,False),
('1. every module of std listed',set(),True,False,False,False),('2. and methods',set(),True,True,False,False),
('3. and class objects cross',{'C'},True,True,False,False),('4. and arrays',{'C','A'},True,True,False,False),
('5. and options, object types, tuples',{'C','A','O','S','T'},True,True,False,False),
('6. and errors thrown',{'C','A','O','S','T'},True,True,True,False),
('7. and async',{'C','A','O','S','T','X'},True,True,True,True)]
P=[load_('/tmp/w82t/._http_hello-w.log','/tmp/w82t/._http_hello.defs'),load_('/tmp/w82t/chat_main-w.log','/tmp/w82t/chat_main.defs')]
print('statements that could come from objects, together with the steps above it (http_hello of',sum(r[0] for r in P[0]),', chat of',sum(r[0] for r in P[1]),'; tls+crypto of chat of',sum(r[0] for r in P[1] if re.match('std/(net/tls|crypto)',r[1])),')')
for name,ty,mod,meth,thr,asy in steps:
    o=[]
    for R in P:
        for only in ((None,'std/(net/tls|crypto)') if R is P[1] else (None,)):
            o.append(sum(s for s,g,c,(a,m,t,sig,e),poll in R if not c and (mod or e) and (meth or not m) and (thr or not t) and (asy or not(a or poll)) and sig<=ty and (only is None or re.match(only,g))))
    print(f'{name:60} {o[0]:7} {o[1]:7}  tls {o[2]:7}')
