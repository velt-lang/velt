import os,sys,resource; sys.argv=['x','none']; os.environ.setdefault('SIDES','m2k=/home/user/rows/m2k,m3=/home/user/rows/m3'); exec(open('/home/user/rows/condA.py').read().split("if __name__")[0])
for p in P:
    r={}
    for s in S:
        v=[]
        for k in range(3):
            w,q=build(s,p,f'rss {k} {time.time()}',pre=['/usr/bin/python3','/home/user/rows/rssw.py']); v.append(int(re.search(r'RSS (\d+)',q.stderr)[1])//1024)
        r[s]=min(v)
    print(p,r,flush=True)
