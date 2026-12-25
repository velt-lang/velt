"""How much of a program's debug build is std functions without type arguments, and how much of
that need not be compiled if std functions whose signatures can cross the boundary of a ready-made
object come from one (#5249).

    velt build --emit=vir server.velt > server.vir
    python3 bench/build/std_share.py STD_DIR server.vir [more.vir ...] [--json OUT]

It walks each program's VIR from the program's own code and stops at every std function whose
signature, read from std's source, has only the types a level allows. What it never reaches need not
be compiled. `--json`: for numbers, bools and strings, each module's functions called from outside the
object, with the lines behind them, and the state words used on both sides."""
import collections, json, os, re, sys

sys.setrecursionlimit(10**6)
args = sys.argv[1:]
out = None
if "--json" in args:
    i = args.index("--json"); out = args[i + 1]; del args[i:i + 2]
STD, programs = args[0], args[1:]

def kind(s):
    if s.startswith('_G'): return 'glue'
    if not s.startswith('_V3std'): return 'program/packages'
    i=2
    while (m:=re.match(r'[PNM]?(\d+)',s[i:])): i+=m.end()+int(m[1])
    if '_T' in s[i:]: return 'std, type arguments'
    return 'std plain: executor' if re.match(r'_V3stdP4langP5hooksP\d+(sched|reactor|park)',s) else 'std plain: other hooks' if s.startswith('_V3stdP4langP5hooks') else 'std plain: rest'
def segs(s):
    i=2;o=[]
    while (m:=re.match(r'([PNM]?)(\d+)',s[i:])):
        n=int(m[2]);j=i+m.end();o.append((m[1] or 'P',s[j:j+n].replace('__','\0').replace('\0','_')));i=j+n
    return o,s[i:]
files={}
def text(mod):
    if mod not in files:
        for p in(STD + '/' + mod+'.velt',STD + '/' + mod+'/index.velt'):
            if os.path.exists(p): files[mod]=re.sub(r'//[^\n]*','',open(p).read()); break
        else: files[mod]=''
    return files[mod]
def params(t,i):
    d=0;j=i
    while True:
        c=t[j]; d+=c in'([{<'; d-=c in')]}' or (c=='>' and t[j-1]!='='); j+=1
        if d==0: return t[i+1:j-1],j
def sig(s):
    o,rest=segs(s); mod='/'.join(x for k,x in o if k=='P'); mod=mod.split('/',1)[1] if '/' in mod else ''
    t=text(mod); names=[x for k,x in o if k in 'NM']
    if not names or not t: return None
    if o[-1][0]=='M': 
        m=re.search(r'(async\s+)?(?:get |set )?\b'+re.escape(names[-1])+r'\s*(<[^(]*>)?\(',t); cls=True
    else: m=re.search(r'(async\s+)?function\*?\s+'+re.escape(names[-1])+r'\s*(<[^(]*>)?\(',t); cls=False
    if not m: return None
    p,j=params(t,m.end()-1); r=re.match(r'\s*(?::\s*([^{;]*?))?\s*(?:throws\s+([^{;]*?))?\s*[{;]',t[j:])
    ps=[x.split('=')[0].split(':',1)[1].strip() if ':' in x else '?' for x in re.split(r',(?![^<(\[{]*[>)\]}])',p) if x.strip()]
    ret,thr=(r[1],r[2]) if r else ('?',None)
    if ret and ' throws ' in ret: ret,thr=ret.split(' throws ',1)
    return dict(ps=ps,ret=(ret or 'void').strip(),thr=thr,isasync=bool(m[1]) or (ret or'').startswith('Promise'),method=cls,mod=mod)
NUM={'i8','i16','i32','i64','u8','u16','u32','u64','isize','usize','f32','f64','number','bool','boolean'}
def tclass(x):
    x=re.sub(r'^(&mut|&|move|readonly)\s*','',x.strip())
    if x in NUM or x in('void','never'): return 'scalar'
    if x=='string': return 'string'
    if x=='u8[]': return 'bytes'
    if re.search(r'\|\s*(null|undefined)$',x): 
        c=tclass(x.rsplit('|',1)[0]); return 'nullable' if c in('scalar','string','bytes','nullable') else c
    if x.endswith('[]') or x.startswith(('[','Array<')): return 'array'
    if '=>' in x: return 'callback'
    if x in('any','unknown','object'): return 'any'
    if x=='?' : return 'unparsed'
    return 'class/struct'
def needs(s):
    g=sig(s)
    if g is None or s.endswith('$poll') : 
        return {'async'} if s.endswith('$poll') else {'unparsed'}
    n={tclass(x) for x in g['ps']}|{tclass(g['ret'])}
    if g['method']: n.add('class/struct')
    if g['thr']: n.add('throws')
    if g['isasync']: n.add('async')
    return n-{'scalar','string'}
def load(p):
    f={};refs=collections.defaultdict(set);size={};cur=None;ids={};st=collections.defaultdict(set)
    for l in open(p, errors='replace'):
        m=re.match(r'(fn|static)#(\d+) (.*)',l)
        if m:
            cur=m[1]+m[2]; mm=re.match(r'(?:\w+ )*?([^\s(:=]+)\s*[(:=]',m[3]); ids[cur]=mm[1] if mm else '?'; size[cur]=0; body=l[m.end(2):]
        elif re.match(r'(agg|extern)#',l): cur=None
        else: body=l
        if cur:
            for t,x in re.findall(r'\b(fn|static)#(\d+)',body): refs[cur].add(t+x)
            if cur[0]=='f' and l.strip() not in('','}'): size[cur]+=1
    return ids,refs,size
LEV=[('scalars, strings',set()),('+ throws',{'throws'}),('+ u8[], nullable',{'throws','bytes','nullable'}),('+ classes',{'throws','bytes','nullable','class/struct'}),('+ async',{'throws','bytes','nullable','class/struct','async'}),('+ arrays, callbacks, any',{'throws','bytes','nullable','class/struct','async','array','callback','any'})]

def words_of(p):
    """Per function, the thread-local values it uses and the small statics, which may be atomics."""
    words = collections.defaultdict(set); cur = None; small = set()
    for l in open(p, errors="replace"):
        # A static of at most 16 bytes that isn't text: an atomic's word, or a constant.
        m = re.match(r'static#(\d+) align=(?:[248]|16) "((?:\\.|[^"\\])*)"', l)
        if m and len(re.sub(r"\\(?:x..|.)|[^\\]", ".", m[2])) <= 16: small.add(m[1])
        m = re.match(r"fn#(\d+) ", l)
        if m: cur = "fn" + m[1]
        elif re.match(r"(agg|static|extern)#", l): cur = None
        elif cur:
            for x in re.findall(r"velt_tls_[gs]et_(\d+)", l): words[cur].add("thread local " + x)
            for x in re.findall(r"static#(\d+)", l):
                if x in small: words[cur].add("static#" + x)
    return words

memo = {}
entries = collections.defaultdict(dict); shared = {}
for p in programs:
    ids, refs, size = load(p); words = words_of(p)
    plain = lambda k: k[0] == "f" and kind(ids[k]).startswith("std plain")
    pred = collections.defaultdict(set)
    for a in refs:
        for b in refs[a]: pred[b].add(a)
    roots = [k for k in ids if k[0] == "f" and not plain(k) and (not pred[k] - {k} or ids[k].startswith("_V4main"))]
    total = sum(size.values()); fns = sum(k[0] == "f" and size[k] > 0 for k in ids)
    share = sum(size[k] for k in ids if plain(k)) / total
    print(f"{p}: {fns} functions, {total} lines, {share:.0%} of them std without type arguments")
    for i, (name, ok) in enumerate(LEV):
        seen, todo, first = set(), list(roots), {}
        while todo:
            k = todo.pop()
            if k in seen: continue
            seen.add(k)
            for r in refs[k]:
                if r not in ids or r in seen: continue
                if plain(r):
                    n = memo.setdefault(ids[r], needs(ids[r]))
                    if n <= ok: first[r] = 1; continue
                todo.append(r)
        gone = [k for k in ids if k[0] == "f" and size[k] > 0 and k not in seen]
        print(f"  {name:26} lines saved {sum(size[k] for k in gone) / total:4.0%}, functions {len(gone) / fns:4.0%}, entries {len(first)}")
        if i == 0:
            obj = set()
            for e in first:
                mine, t = set(), [e]
                while t:
                    k = t.pop()
                    if k in mine: continue
                    mine.add(k); t += refs[k]
                obj |= mine
                g = sig(ids[e]); o = segs(ids[e])[0]
                item = ".".join(x for k, x in o if k in "NM")
                row = entries[g["mod"]].setdefault(item, dict(params=g["ps"], result=g["ret"], lines=0, programs=[]))
                row["lines"] = max(row["lines"], sum(size[k] for k in mine if k[0] == "f")); row["programs"].append(os.path.basename(p))
            use = lambda ks: set().union(*(words[k] for k in ks))
            where = collections.defaultdict(set)
            both = use(seen) & use(obj)
            for k in seen | obj:
                for w in words[k] & both: where[w].add(ids[k])
            shared[os.path.basename(p)] = {w: sorted(v)[:4] for w, v in sorted(where.items())}
if out:
    json.dump(dict(modules={m: entries[m] for m in sorted(entries)}, state=shared), open(out, "w"), indent=1)
