from collections import Counter
import sys
def read(path):
    out=Counter()
    for line in open(path):
        if line.startswith("fn="):
            fn=line[3:].strip()
        elif line[0].isdigit():
            out[fn]+=int(line.split()[1])
    return out
a,b=map(read,sys.argv[1:3])
print(sum(a.values()),sum(b.values()))
for n in sorted(a.keys()|b.keys(),key=lambda x:-abs(a[x]-b[x]))[:20]:
    print(f'{int((b[n]-a[n])/25000):+4} {a[n]} {b[n]} {n[:110]}')
