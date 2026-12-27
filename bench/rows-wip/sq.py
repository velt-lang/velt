import sys,shutil,re; sys.path.insert(0,'/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad'); from bis import *
Q=D+'/st/sqv/src'; full=open(D+'/st/chat/server.velt').read(); keep=D+'/tmp/sqv-src'
if not os.path.isdir(keep): shutil.copytree(Q,keep)
def go(name,edits,src=full):
    for r,_,fs in os.walk(keep):
        for f in fs: shutil.copy2(f'{r}/{f}',f'{r}/{f}'.replace(keep,Q))
    for f,fn in edits: p=f'{Q}/{f}'; s=open(p).read(); n=fn(s); assert n!=s,(name,f); open(p,'w').write(n)
    cnt(src,name,d='st/chat2')
def cut(a,b): return lambda s: s[:s.index(a)]+s[s.index(b,s.index(a)):]
if __name__=='__main__':
    go('path copy, as it is',[])
    print(open(keep+'/lib.velt').read())
    print(open(keep+'/errors.velt').read()[:3500])
