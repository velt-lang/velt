# cluster.py <log>...: red goldens grouped by their first ICE, crash, panic, compile error or other output
import re,sys,collections
g=collections.OrderedDict()
def cause(a):
    for pat,kind in [(r"ICE: [^\n]*","ICE"),(r"internal compiler error: [^\n]*\n[^\n]*","ICE")]:
        m=re.search(pat,a)
        if m: return (0,m.group().replace("\n"," "))
    m=re.search(r"exit (139|134|136|132|-\d+) \(want",a)
    if m: return (1,"crash: exit "+m.group(1))
    m=re.search(r"timed out[^\n]*|killed[^\n]*",a)
    if m: return (2,m.group())
    m=re.search(r"\npanic: [^\n]*|\n\s*velt debug-alloc:[^\n]*",a)
    if m: return (3,m.group().strip())
    if "expected compile error, but" in a: return (5,"expected compile error, but build succeeded")
    m=re.search(r"\.velt:\d+:\d+: (error: [^\n]*)",a)
    if m: return (4,m.group(1))
    m=re.search(r"\nUncaught [^\n]*",a)
    if m: return (6,"other end: "+re.sub(r" at /\S+","",m.group().strip()))
    m=re.search(r": (leak check[^\n]*|exit \d+ \(want \d+\)|stderr missing[^\n]*|[^\n]*)",a)
    return (7,"other output: "+(m.group(1) if m else "?")[:120])
n=0
for p in sys.argv[1:]:
    t=open(p,errors='replace').read(); i=t.find("panicked at"); t=t[i:] if i>=0 else ""
    by=collections.OrderedDict()
    for s in re.split(r'^(?=(?:tests/golden|examples)/[^ :\n]*\.velt(?: \[[^\]\n]*\]| passes)?:)',t,flags=re.M)[1:]:
        by.setdefault(re.match(r'\S+?\.velt',s).group(),[]).append(s)
    for f,ss in by.items():
        n+=1; k,c=cause("".join(ss)); c=re.sub(r"`[^`]{60,}`","`…`",c)[:230]
        g.setdefault((k,c),[]).append(re.sub(r"^tests/golden/|\.velt$","",f))
print("red goldens:",n)
for (k,c),fs in sorted(g.items(),key=lambda x:(x[0][0],-len(x[1]))): print(f"{len(fs)} x {c}\n     "+", ".join(fs))
