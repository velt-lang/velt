import sys,re
def load(p):
    h={};s=set();t={}
    for l in open(p):
        m=re.match(r'velt-units: holds (.*): (\d+)$',l)
        if m:h[m[1]]=int(m[2])
        m=re.match(r'velt-units: set (.*)',l)
        if m:s=set(m[1].split())
    return h,s
a,sa=load(sys.argv[1]);b,sb=load(sys.argv[2])
print(len(a),len(b),'flags only whole',sa-sb,'only over',sb-sa)
for k in sorted(set(a)|set(b)):
    if a.get(k,0)!=b.get(k,0): print(f"{k}: whole {a.get(k,0)} over {b.get(k,0)}")
