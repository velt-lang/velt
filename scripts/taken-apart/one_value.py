# gen4.py <seed> <n>: one value taken apart per program, in a program that hands closures to tasks; the value holds a function
import random,sys
seed,n=int(sys.argv[1]),int(sys.argv[2]); R=random.Random(seed)
def prog():
    ro='readonly ' if R.random()<.6 else ''
    nm=R.choice(['"lit"','word(1)','word(k)','`t${k}`'])
    ty=R.choice(['obj','obj','obj','nested','opt','tup','cls'])
    T={'obj':f'type A = {{ {ro}name: string; {ro}first: (t: string) => string; {ro}n: number }};','nested':f'type A = {{ {ro}in: {{ {ro}name: string; {ro}n: number }}; {ro}name: string; {ro}first: (t: string) => string }};','opt':f'type A = {{ {ro}name: string | null; {ro}first: (t: string) => string; {ro}note?: string }};','tup':'type A = [string, (t: string) => string, number];','cls':f'class A {{ constructor(public {ro}name: string, public {ro}first: (t: string) => string, public {ro}n: number) {{}} }}'}[ty]
    mk={'obj':f'{{ name: {nm}, first: (t) => t + "f", n: 1 }}','nested':f'{{ in: {{ name: {nm} + "i", n: 2 }}, name: {nm}, first: (t) => t + "f" }}','opt':f'{{ name: {nm}, first: (t) => t + "f"'+R.choice([', note: word(2) }',' }']),'tup':f'[{nm}, (t) => t + "f", 1]','cls':f'new A({nm}, (t) => t + "f", 1)'}[ty]
    P={'obj':['{ name, first }','{ first, name }','{ name, ...rest }','{ name, first, n }','{ name: name, first = (t: string) => t }','{ name }'],'nested':['{ name, first, in: { name: b } }','{ in: { name }, first }','{ in: { name, n }, first }','{ name, first, in: inner }','{ in: { name } }'],'opt':['{ name, first, note = word(7) }','{ name, first }','{ note, name, first }','{ name, first, note = "d" }'],'tup':['[name, first]','[name, , n]','[name, ...rest]','[name, first, n]','[name]'],'cls':['{ name, first }','{ name, first, n }','{ n, name }']}[ty]
    p=R.choice(P); hf='first' in p; names=['name']+(['b'] if ': b' in p else [])+(['note'] if 'note' in p else [])+(['inner.name'] if 'inner' in p else [])+(['first("q")'] if hf else [])+(['String(n)'] if __import__('re').search(r'\bn\b',p) else [])+(['String(rest.length)'] if '[' in p and 'rest' in p else ['rest.first("r")'] if 'rest' in p else [])
    def e(): return R.choice(names)
    U=lambda: R.choice([f'say(`${{{e()}}}-${{{e()}}}`);',f'const [f, g] = [`s.${{{e()}}}`, `k ${{{e()}}}`]; say(f + g);',f'run(() => {{ say(`${{{e()}}} ${{{e()}}}`); }});',f'later.push(() => {{ say(`${{{e()}}}`); }});',f'say(show({e()} ?? "nul"));',f'keep.push({e()} ?? "nul");',f'const o = {{ x: {e()}, y: 1 }}; say(`${{o.x}}`);',f'say([{e()}, {e()}].join("/"));',f'm.set({e()} ?? "nul", {e()} ?? "nul");'])
    us=[]; seen=set()
    for _ in range(R.randrange(1,4)):
        u=U(); k=' '.join(u.split(' ')[:2])
        if ('const' in u and k in seen): continue
        seen.add(k); us.append(u)
    body=' '.join(us); where=R.choice(['param','param','param','call','loop','arrow','method','method','aparam','inner','loopcall'])
    if where in('param','method','arrow','aparam'): pass
    call={'param':f'function take({p}: A): void {{ {body} }}','method':f'class M {{ k = 1; take({p}: A): void {{ {body} }} }}\nconst mm = new M();','arrow':f'const take = ({p}: A): void => {{ {body} }};','aparam':f'async function take({p}: A): Promise<void> {{ {body} await Promise.resolve(); {body.replace("const [f, g]","const [f2, g2]").replace("say(f + g)","say(f2 + g2)").replace("const o =","const o2 =").replace("${o.x}","${o2.x}")} }}','call':f'function take(k: number): void {{ const {p} = make(k); {body} }}','loop':f'function take(k: number): void {{ for (const {p} of [make(k), make(k + 1)]) {{ {body} }} }}','loopcall':f'function take(k: number): void {{ for (const {p} of all(k)) {{ {body} }} }}','inner':f'function take(k: number): void {{ const go = () => {{ const {p} = make(k); {body} }}; go(); go(); }}'}[where]
    f={'param':'take','method':'mm.take','arrow':'take','aparam':'await take'}.get(where,'take')
    if where in('call','loop','inner','loopcall'): use='for (let k = 0; k < 3; k++) take(k);'
    else: use=R.choice([f'for (let k = 0; k < 3; k++) {f}(make(k));',f'const rows: A[] = [make(1), make(2)]; for (const r of rows) {{ {f}(r); {f}(r); }} for (const r of rows) {f}(r);',f'const ps = [make(1), make(2)].map((r) => {"async " if where=="aparam" else ""}() => {{ {f}(r); }}); for (const x of ps) {{ {"await " if where=="aparam" else ""}x(); {"await " if where=="aparam" else ""}x(); }}',f'const one = make(5); {f}(one); {f}(one);'])
    fr=R.choice(['const put = () => { n += 1; return f + n; };','const put = () => { seen = f; return seen + n; };'])
    return f'''// {ty} {where} {p}
{T}
const lines: string[] = []; const later: (() => void)[] = []; const keep: string[] = []; const m = new Map<string, string>();
function say(s: string): void {{ lines.push(s); }}
function run(f: () => void): void {{ f(); }}
function show(s: string): string {{ return `<${{s}}>`; }}
function word(i: number): string {{ return ["al", "be", "ga"][i % 3]! + "pha beta gamma delta " + i.toString(); }}
function make(k: number): A {{ return {mk}; }}
function all(k: number): A[] {{ return [make(k), make(k + 2)]; }}
async function written(write: () => string): Promise<string> {{ let why = write(); if (why === "again") {{ await new Promise<void>((done) => {{ const _ = setTimeout(() => done(), 1); }}); why = write(); }} return why; }}
async function front(): Promise<void> {{ let n = 0; let seen = ""; for (const f of ["a", "b"]) {{ {fr} say(await written(put)); }} }}
await front();
{call}
{use}
for (const f of later) f();
say(keep.join()); for (const [k, v] of m) say(k + v);
console.log(lines.join("\\n"));
'''
for i in range(n): open(f'g/{seed}_{i}.velt','w').write(prog())
