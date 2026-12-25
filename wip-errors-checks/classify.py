# classify.py <golden log>...: each red golden once: crash or lost catch, other output, refused
import re,sys
out={}
for p in sys.argv[1:]:
    s=open(p,errors='replace').read(); i=s.find("panicked at crates/veltc/tests/golden.rs"); s=s[i:] if i>=0 else ''
    parts=re.split(r'(?m)^((?:tests/golden|examples)/[^ :]*\.velt)(?= \[| passes|:)',s)
    for g,b in zip(parts[1::2],parts[2::2]):
        crash=re.search(r'ICE|internal compiler error|debug-alloc|signal|exit (?:134|139|-1|136)|double free|SIG|leak check|unfreed',b)
        lost=re.search(r'Uncaught|panic: ',b); refused='the build failed' in b or re.search(r'(?m)^\S+\.velt:\d+:\d+: error',b)
        k='1 crash' if crash else '3 refused' if refused else '1 lost catch' if lost else '2 other output'
        m=re.search(r'(ICE[^\n]*|fn#[^\n]*|velt debug-alloc[^\n]*|error: [^\n]*|Uncaught [^\n]*|panic: [^\n]*|leak check[^\n]*|exit -?\d+[^\n]*)',b)
        if g not in out or k<out[g][0]: out[g]=(k,(m.group(1) if m else '')[:140])
for g,(k,m) in sorted(out.items(),key=lambda x:(x[1][0],x[0])): print(f'{k}\t{g}\t{m}')
