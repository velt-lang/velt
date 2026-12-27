import random,sys
seed,n=int(sys.argv[1]),int(sys.argv[2]); R=random.Random(seed)
HEAD='''type A = { name: string; first: () => string; tags: string[]; note?: string };
interface Adds { add(a: A): void }
const later: (() => void)[] = [];
const kept: string[] = [];
const seen = new Map<string, string>();
class Out { lines: string[] = []; put(s: string): void { this.lines.push(s); } }
const out = new Out();
function say(s: string): void { out.put(`[${s}]`); }
function take(s: string): string { return s + "~"; }
function run(f: () => void): void { f(); }
function pass(a: A): string { return a.name + a.first(); }
function word(i: number): string { return ["al", "be", "ga"][i % 3]! + "pha" + i.toString(); }
'''
WORLD=[
'function w%d(): void { const z: any = [{ name: word(1), first: () => "a", tags: ["b"] }]; say(z[0].name); z[0].name = "zz"; say(z[0].name + z.length); }',
'function w%d(): void { const p = new Proxy({ name: word(2), n: 1 }, { get(t: any, k: any): any { return k === "name" ? t[k] + "P" : t[k]; } }); say(p.name); }',
'function w%d(): void { const a: A = { name: word(3), first: () => "q", tags: ["b"] }; a.name = ""; say(a.name + a.first()); }',
'class W%d implements Adds { got: A[] = []; add(a: A): void { this.got.push(a); a.name = a.name + "+"; } }\nfunction w%d(): void { const w: Adds = new W%d(); const a: A = { name: word(4), first: () => "q", tags: ["b"] }; w.add(a); say(a.name); }',
'function w%d(): void { const m = new WeakMap<A, string>(); const a: A = { name: word(5), first: () => "q", tags: ["b"] }; m.set(a, a.name); say(m.get(a) ?? "none"); }',
'function each%d<T>(xs: T[], f: (x: T) => void): void { for (const x of xs) f(x); }\nfunction w%d(): void { const a: A = { name: word(6), first: () => "q", tags: ["b"] }; each%d([a, a], ({ name }) => { say(name); }); say(a.name); }',
'function w%d(): void { const a: A = { name: word(7), first: () => "q", tags: ["b"] }; const c = { ...a, name: "over" }; const d = structuredClone({ name: a.name }); say(c.name + a.name + d.name + Object.keys(a).join()); }',
'function Button%d(p: any): any { return { press: p.onPress, label: p.label }; }\nfunction w%d(): void { const as2: A[] = [{ name: word(8), first: () => "q", tags: ["b"] }]; const bs = as2.map((a) => Button%d({ key: a.name, label: "Add " + a.name, onPress: () => { say(pass(a)); } })); for (const b of bs) { b.press(); b.press(); say(b.label); } }',
'function w%d(): void { const a: any = { name: word(9), note: "n", first: () => "q", tags: ["b"] }; delete a.note; const b = a as A; say(b.name + (b.note ?? "-")); }',
'function w%d(): void { const fs: any[] = [(a: A) => pass(a), ({ name }: A) => name]; const a: A = { name: word(10), first: () => "q", tags: ["b"] }; for (const f of fs) say(f(a)); say(a.name); }',
'function* g%d(a: A): Generator<string> { const { name, first } = a; yield name; yield first(); yield name; }\nfunction w%d(): void { const a: A = { name: word(11), first: () => "q", tags: ["b"] }; for (const s of g%d(a)) say(s); say(a.name); }',
'function w%d(): void { say(JSON.stringify({ name: word(12), tags: ["b"] })); const o = JSON.parse("{\\"name\\":\\"js\\"}") as { name: string }; say(o.name); }',
]
CALL=['t%d.add(it);','((x: A) => { t%d.add(x); })(it);','t%d.add(it);','{ const q: any = it; t%d.add(q as A); }','[it].forEach((x) => { t%d.add(x); });','{ const { name, first, tags } = it; t%d.add({ name, first, tags }); }','{ const go = () => { t%d.add(it); }; go(); go(); }']
def st(i,c):
    name=c['nm']; k=R.randrange(22)
    return {0:f'const key{i} = `${{this.k}} ${{{name}}}`; seen.set(key{i}, `${{{name}}}: ${{first()}}`);',1:f'this.#do(() => {{ say({name}); }});',2:f'later.push(() => {{ say({name}); }});',3:f'say({name});',4:f'const z{i} = {name} + "!"; say(z{i});',5:f'if ({name} == "x") {{ return; }}',6:f'kept.push({name});',7:f'say(take({name}));',8:f'say(pass({{ name: {name}, first, tags: ["w"] }}));',9:f'this.#do2({name}, () => {{ say({name}); }});',10:f'const f{i} = () => {name}.length; say(String(f{i}()));',11:f'this.last = {name};',12:f'this.#keep(() => {{ say(`${{{name}}} ${{first()}}`); }});',13:f'run(() => {{ say({name} + first()); }});',14:f'say(first());',15:f'later.push(() => {{ run(() => {{ say({name}); }}); }});',16:f'this.by.set({name}, () => {{ say({name}); }});',17:f'const o{i} = {{ name: {name}, go: () => {{ say({name}); }} }}; o{i}.go(); later.push(o{i}.go);',18:f'say(`${{{name}}}` + `${{this.last}}`);',19:f'for (const c of [1, 2]) {{ this.#do(() => {{ say({name} + c); }}); }}',20:f'this.view = {{ name: {name}, first, tags: [{name}] }};',21:f'later.push(() => {{ say(first()); }}); say({name});'}[k]
def cls(i):
    c={}; p=R.randrange(7); c['nm']='nm' if p==1 else 'name'
    par={0:'{ name, first }: A',1:'{ name: nm, first }: A',2:'{ name, first, tags: [t0] }: A',3:'{ name, first, note = "none" }: A',4:'a: A',5:'{ first, name, tags }: A',6:'{ name, ...rest }: A'}[p]
    pre={4:'const { name, first } = a;',6:'const first = rest.first;',3:'say(note);',2:'say(t0 ?? "-");',5:'say(tags.join());'}.get(p,'')
    body=' '.join(st(j,c) for j in range(R.randrange(2,6)))
    asy=''
    impl=' implements Adds' if R.random()<.5 else ''
    return f'''class T{i}{impl} {{ k = "k{i}"; last = ""; by: Map<string, () => void> = new Map(); mine: (() => void)[] = []; view: A | null = null;
  #do(f: () => void): void {{ f(); }}
  #do2(s: string, f: () => void): void {{ f(); say(s); }}
  #keep(f: () => void): void {{ this.mine.push(f); }}
  add({par}): void {{ {pre} {body} }}
  end(): void {{ say(this.last + (this.view?.name ?? "")); for (const f of this.mine) f(); for (const [k, f] of this.by) {{ say(k); f(); }} }}
}}'''
def use(i):
    u=R.choice([0,1,2,3,4,5,5,5,5]); s=f'say("== {i}"); const t{i} = new T{i}();'
    mk=f'const its{i}: A[] = []; for (let i = 0; i < 3; i++) {{ const n = word(i); its{i}.push({{ name: n, first: () => n + "!", tags: [n, "t"] }}); }}'
    s+={0:mk+f' for (const it of its{i}) t{i}.add(it);',1:f'for (let i = 0; i < 3; i++) t{i}.add({{ name: word(i), first: () => "f", tags: [word(i)] }});',2:f't{i}.add({{ name: "lit", first: () => "x", tags: ["q"], note: "n" }});',3:mk+f' const hs{i} = its{i}.map((it) => () => {{ t{i}.add(it); }}); for (const h of hs{i}) {{ h(); h(); }}',5:mk+f' for (const it of its{i}) {{ '+R.choice(CALL).replace('%d',str(i))+' '+R.choice(CALL).replace('%d',str(i))+' say(it.name); }',4:mk+f' for (const it of its{i}) {{ t{i}.add(it); t{i}.add({{ ...it, name: it.name + "2" }}); say(it.name); }}'}[u]
    if u in(0,3,4,5): s+=f' say(its{i}.map((x) => x.name + x.first()).join());'
    return s+f' t{i}.end();'
for f in range(n):
    N=12; ws=R.sample(range(len(WORLD)),R.randrange(2,7)); open(f'g/{seed}_{f}.velt','w').write(HEAD+'\n'.join(cls(i) for i in range(N))+'\n'+'\n'.join('function u%d(): void { %s }'%(i,use(i)) for i in range(N))+'\n'+'\n'.join(f'u{i}();' for i in range(N))+'\n'+'\n'.join(WORLD[w].replace('%d',str(w)) for w in ws)+'\n'+'\n'.join(f'w{w}();' for w in ws)+'\nfor (const f of later) f();\nsay(kept.join());\nfor (const [k, v] of seen) say(k + "=" + v);\nconsole.log(out.lines.join("\\n"));\n')
