import re,sys
def rd(f):
    d={}
    for l in open(f):
        m=re.match(r'\s*([\d,]+) \(\s*[\d.]+%\)\s+(.*)',l)
        if m:
            n=re.sub(r'^.*?:(?=[\w<{])','',m[2]); n=re.sub(r'\s*\[.*\]$','',n); n=re.sub(r"'\d+$",'',n)
            d[n]=max(d.get(n,0),int(m[1].replace(',','')))
    return d
k,kind,top=sys.argv[1],sys.argv[2],int(sys.argv[3])
a,b=rd(f'{k}-off.{kind}'),rd(f'{k}-always.{kind}')
for n in sorted(set(a)|set(b),key=lambda n:-abs(b.get(n,0)-a.get(n,0)))[:top]:
    print(f'{a.get(n,0)/1e6:8.2f} {b.get(n,0)/1e6:8.2f} {(b.get(n,0)-a.get(n,0))/1e6:+8.2f}  {n[:130]}')
