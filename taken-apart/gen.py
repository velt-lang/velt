#!/usr/bin/env python3
"""gen.py <dir> [seed]: programs that add to an object or an array and list it again."""
import sys, itertools, random, os
out=sys.argv[1]; random.seed(int(sys.argv[2]) if len(sys.argv)>2 else 1)
REACT='''type Fn = () => void;
let active: Fn | null = null;
const deps = new WeakMap<object, Map<PropertyKey, Set<Fn>>>();
const proxies = new WeakMap<object, any>();
const ALL = Symbol("all");
function track(t: object, k: PropertyKey): void {
  if (active == null) return;
  let m = deps.get(t);
  if (m == null) { m = new Map(); deps.set(t, m); }
  let s = m.get(k);
  if (s == null) { s = new Set(); m.set(k, s); }
  s.add(active);
}
function trigger(t: object, k: PropertyKey): void {
  const s = deps.get(t)?.get(k);
  if (s != null) for (const f of [...s]) f();
}
function effect(f: Fn): void {
  const run = () => { const was = active; active = run; try { f(); } finally { active = was; } };
  run();
}
function reactive<T extends object>(target: T): T {
  const old = proxies.get(target);
  if (old != null) return old as T;
  const p = new Proxy(target, {
    get(t: any, k: any, r: any) {
      track(t, k);
      const v = Reflect.get(t, k, r);
      return typeof v === "object" && v !== null ? reactive(v) : v;
    },
    set(t: any, k: any, v: any, r: any) {
      const had = Object.prototype.hasOwnProperty.call(t, k);
      const was = t[k];
      const ok = Reflect.set(t, k, v, r);
      if (!had) trigger(t, ALL);
      if (!had || was !== v) trigger(t, k);
      return ok;
    },
    has(t: any, k: any) { track(t, k); return Reflect.has(t, k); },
    ownKeys(t: any) { track(t, ALL); return Reflect.ownKeys(t); },
    deleteProperty(t: any, k: any) {
      const ok = Reflect.deleteProperty(t, k);
      trigger(t, ALL); trigger(t, k);
      return ok;
    },
  });
  proxies.set(target, p);
  return p as T;
}
'''
PLAIN='''type Fn = () => void;
const again: Fn[] = [];
function effect(f: Fn): void { again.push(f); f(); }
function reactive<T extends object>(target: T): T { return target; }
'''
# record-like: (declaration of state, expression of the record)
RECS={
 'lit':('const o: Record<string, Item> = reactive<Record<string, Item>>({ a: item("a", 1) });','o'),
 'empty':('const o: Record<string, Item> = reactive<Record<string, Item>>({});','o'),
 'cls':('class Store { name = "s"; items: Record<string, Item> = {}; get list(): Item[] { return Object.values(this.items); } }\nconst st = reactive(new Store());','st.items'),
 'nest':('interface State { board: { items: Record<string, Item>; title: string } }\nconst st: State = reactive<State>({ board: { items: { a: item("a", 1) }, title: "t" } });','st.board.items'),
 'idx':('interface Bag { [k: string]: Item }\nconst o: Bag = reactive<Bag>({ z: item("z", 9) });','o'),
 'anyo':('const o: any = reactive<any>({ a: item("a", 1) });','o'),
 'opt':('interface Late { a: Item; b?: Item; c?: Item }\nconst o: Late = reactive<Late>({ a: item("a", 1) });','o'),
}
ADDS={
 'key':'{r}[{k}] = item({k}, {n});',
 'any':'({r} as any)[{k}] = item({k}, {n});',
 'assign':'Object.assign({r}, {{ [{k}]: item({k}, {n}) }});',
 'fn':'put({r} as Record<string, Item>, {k}, {n});',
 'fnany':'putAny({r}, {k}, {n});',
 'each':'[{k}].forEach((q) => {{ ({r} as Record<string, Item>)[q] = item(q, {n}); }});',
 'def':'Object.defineProperty({r}, {k}, {{ value: item({k}, {n}), enumerable: true, configurable: true, writable: true }});',
}
LISTS={
 'keys':'Object.keys({r}).join()',
 'keysmap':'Object.keys({r}).map((k) => ({r} as any)[k].n).join()',
 'vals':'Object.values({r} as Record<string, Item>).filter((i) => i.n > 0).map((i) => i.id).join()',
 'ents':'Object.entries({r} as Record<string, Item>).map(([k, v]) => k + v.n).join()',
 'forin':'forIn({r} as Record<string, Item>)',
 'forinany':'forInAny({r})',
 'len':'String(Object.keys({r}).length)',
 'has':'["a", "b", "c", "d"].filter((k) => k in {r}).join()',
 'spread':'Object.keys({{ ...({r} as Record<string, Item>) }}).join()',
 'json':'JSON.stringify({r})',
}
ARRS={
 'arr':('const o: Item[] = reactive<Item[]>([item("a", 1)]);','o'),
 'earr':('const o: Item[] = reactive<Item[]>([]);','o'),
 'clsarr':('class Store { items: Item[] = []; add(i: Item): void { this.items.push(i); } }\nconst st = reactive(new Store());','st.items'),
 'nestarr':('interface State { board: { items: Item[] } }\nconst st: State = reactive<State>({ board: { items: [item("a", 1)] } });','st.board.items'),
 'anyarr':('const o: any = reactive<any>([item("a", 1)]);','o'),
}
AADDS={
 'push':'{r}.push(item({k}, {n}));',
 'at':'{r}[{r}.length] = item({k}, {n});',
 'fn':'pushTo({r}, item({k}, {n}));',
 'fnany':'pushAny({r}, item({k}, {n}));',
 'each':'[{k}].forEach((q) => {{ {r}.push(item(q, {n})); }});',
 'splice':'{r}.splice(0, 0, item({k}, {n}));',
}
ALISTS={
 'map':'({r} as Item[]).map((i) => i.id).join()',
 'filter':'({r} as Item[]).filter((i) => i.n > 0).length + ""',
 'forof':'forOf({r})',
 'index':'byIndex({r})',
 'reduce':'String(({r} as Item[]).reduce((s, i) => s + i.n, 0))',
 'spread':'[...({r} as Item[])].map((i) => i.id).join()',
 'anyof':'forOfAny({r})',
}
HELP='''interface Item { id: string; n: number }
function item(id: string, n: number): Item { return { id, n }; }
function put(r: Record<string, Item>, k: string, n: number): void { r[k] = item(k, n); }
function putAny(r: any, k: string, n: number): void { r[k] = item(k, n); }
function pushTo(r: Item[], i: Item): void { r.push(i); }
function pushAny(r: any, i: Item): void { r.push(i); }
function forIn(r: Record<string, Item>): string { let s = ""; for (const k in r) s += k + r[k].n + " "; return s; }
function forInAny(r: any): string { let s = ""; for (const k in r) s += k + r[k].n + " "; return s; }
function forOf(r: Item[]): string { let s = ""; for (const i of r) s += i.id + " "; return s; }
function forOfAny(r: any): string { let s = ""; for (const i of r) s += i.id + " "; return s; }
function byIndex(r: Item[]): string { let s = ""; for (let i = 0; i < r.length; i++) s += r[i].id + " "; return s; }
'''
WHENS=['again','effect','memo','loop','method','late']
import re
def used(body):
    # only the helpers used: a whole-program fact must not see the others
    keep=[]
    for l in HELP.splitlines():
        m=re.match(r'function (\w+)',l)
        if m and m.group(1)!='item' and not re.search(r'\b'+m.group(1)+r'\(',body): continue
        keep.append(l)
    return '\n'.join(keep)+'\n'
def prog(react,decl,r,add,lst,when):
    A=lambda k,n: add.format(r=r,k=k,n=n)
    L=lst.format(r=r)
    if when=='again':
        b=f'console.log({L});\n{A(chr(34)+"b"+chr(34),2)}\nconsole.log({L});\n{A(chr(34)+"c"+chr(34),3)}\nconsole.log({L});\n'
    elif when=='effect':
        b=f'const seen: string[] = [];\neffect(() => {{ seen.push({L}); }});\n{A(chr(34)+"b"+chr(34),2)}\n{A(chr(34)+"c"+chr(34),3)}\nif (seen.length == 1) seen.push({L});\nconsole.log(seen.join(" | "));\n'
    elif when=='memo':
        b=f'const views = new Map<string, () => string>();\nviews.set("v", () => {L});\nfunction show(): string {{ return views.get("v")!(); }}\nconsole.log(show());\nfunction change(k: string, n: number): void {{ {A("k","n")} }}\nchange("b", 2);\nconsole.log(show());\nchange("c", 3);\nconsole.log(show());\n'
    elif when=='loop':
        b=f'const names = ["b", "c", "d"];\nfor (let i = 0, end = names.length; i < end; i++) {{\n  const before = {L};\n  {A("names[i]","i + 2")}\n  console.log(before, "->", {L});\n}}\n'
    elif when=='method':
        b=f'class View {{\n  lines: string[] = [];\n  draw(): string {{ return {L}; }}\n  add(k: string, n: number): void {{ this.lines.push(this.draw()); {A("k","n")} this.lines.push(this.draw()); }}\n}}\nconst v = new View();\nfor (const k of ["b", "c"]) v.add(k, v.lines.length + 2);\nconsole.log(v.lines.join(" | "), v.draw());\n'
    else:
        b=f'async function later(): Promise<void> {{\n  const first = {L};\n  await null;\n  {A(chr(34)+"b"+chr(34),2)}\n  await Promise.resolve();\n  console.log(first, {L});\n}}\nlater().then(() => {{ {A(chr(34)+"c"+chr(34),3)} console.log({L}); }});\n'
    body=decl+'\n'+b
    rx=(REACT if react else PLAIN)
    if not react and when!='effect': rx=rx.split('\n')[-2]+'\n'
    return used(rx+body)+rx+body
os.makedirs(out,exist_ok=True)
n=0; index=open(out+'/index.txt','w')
combos=[('rec',)+c for c in itertools.product([1,0],RECS,ADDS,LISTS,WHENS)]+[('arr',)+c for c in itertools.product([1,0],ARRS,AADDS,ALISTS,WHENS)]
random.shuffle(combos)
N=int(sys.argv[3]) if len(sys.argv)>3 else 400
for c in combos[:N]:
    kind,react,s,a,l,w=c
    S,AD,LI=(RECS,ADDS,LISTS) if kind=='rec' else (ARRS,AADDS,ALISTS)
    t=prog(react,*S[s],AD[a],LI[l],w)
    nm=f'p{n:04d}'; n+=1
    for e in ('velt','mts'): open(f'{out}/{nm}.{e}','w').write(t)
    index.write(f'{nm} {"proxy" if react else "plain"} {s} {a} {l} {w}\n')
print(n)
