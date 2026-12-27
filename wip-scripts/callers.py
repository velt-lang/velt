# callers.py <out> <function end>: who calls it, inclusive M
import re,sys,collections
names={};cur=callee=None;pend=False;C=collections.Counter()
def nm(s):
    m=re.match(r"\((\d+)\)(?: (.*))?",s)
    if m[2]: names[m[1]]=m[2]
    return m[1]
for l in open(sys.argv[1],errors="replace"):
    if l.startswith("fn="): cur=nm(l[3:].rstrip())
    elif l.startswith("cfn="): callee=nm(l[4:].rstrip())
    elif l.startswith("calls="): pend=True; n=int(l[6:].split()[0])
    elif pend and l[0] in "0123456789+-*": C[(callee,cur)]+=int(l.split()[1]); pend=False
for (a,b),c in C.most_common():
    if names[a].endswith(sys.argv[2]) and c>5e5: print(f"{c/1e6:6.1f}  {names[b][:130]}")
