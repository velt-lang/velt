"""Std code whose conclusions a program's class may make untrue: genstd.py <seed> <n> <std dir> <programs dir>.
Writes the module velt/gen of n classes into the copy of std, and n programs that extend them. Each class reads
something of its own (READ), then something happens that may run the program (EVENT: an object that disposes is
dropped, an overridable method, a closure handed on through a private one), then it reads on."""
import random,sys,itertools
from pathlib import Path
R=random.Random(int(sys.argv[1])); n=int(sys.argv[2]); S=Path(sys.argv[3])/"gen"; D=Path(sys.argv[4]); OUT={int(x) for x in sys.argv[5].split(",") if x} if len(sys.argv)>5 else set()  # classes the checker refuses
MOD='''// velt/gen: written by genstd.py
export class Item { name: string; up: Item | null = null; constructor(name: string) { this.name = name; } }
'''
# what is read, before and after the event: @ is the event
READ={
"field":"const c = this.cur; if (c === null) return 'none'; @ return c.name;",
"text":"const c = this.cur; if (c === null) return 'none'; const t = c.name; @ return t;",
"up":"const c = this.cur; if (c === null || c.up === null) return 'none'; const u = c.up; @ return u.name;",
"elem":"const c = this.items[0]; @ return c.name;",
"elemName":"const t = this.items[0].name; @ return t;",
"word":"const t = this.words[0]; @ return t;",
"loop":"let out = ''; for (const c of this.items) { @ out += c.name; } return out;",
"index":"let out = ''; for (let i = 0; i < this.items.length; i++) { const c = this.items[i]; @ out += c.name; } return out;",
"map":"const c = this.by.get('k'); if (c === undefined) return 'none'; @ return c.name;",
"key":"let out = ''; for (const k of this.words) { @ out += k; } return out;",
"local":"const ws: Item[] = []; for (const x of this.items) ws.push(x); let out = ''; for (const c of ws) { @ out += c.name; } return out;",
"walk":"let c = this.cur; let out = ''; while (c !== null) { @ out += c.name; c = c.up; } return out;",
"arg":"return this.#join(this.items[0], () => { @ });",
}
EVENT={
"dropField":"this.other = null;",
"dropHeld":"hold = null;",
"mapDelete":"this.held.delete('k');",
"mapHas":"if (this.held.has('none')) return 'has';",
"mapSet":"this.held.set('k', new Item('new'));",
"dropPop":"this.others.pop();",
"dropLength":"this.others.length = 0;",
"dropSet":"this.others[0] = new Item('new');",
"dropMap":"this.held.delete('k');",
"dropLocal":"{ let l: Item | null = this.others.pop() ?? null; if (l !== null && l.name === '') return 'no name'; l = null; }",
"hook":"this.hook();",
"hookPrivate":"this.#run();",
"each":"{ let k: number = 0; this.#all((x) => { k += x.length as number; }); if (k === 0) return 'none'; }",
"eachList":"{ const got: string[] = []; this.#all((x) => { got.push(x); }); if (got.length > 9) return 'many'; }",
"getter":"if (this.size < 0) return 'less';",
}
BODY='''export class G%d {
  cur: Item | null = null; other: Item | null = null; items: Item[] = []; others: Item[] = []; words: string[] = [];
  by: Map<string, Item> = new Map(); held: Map<string, Item> = new Map();
  hook(): void {}
  get size(): number { return this.words.length as number; }
  each(f: (x: string) => void): void { f("a" + String(this.words.length)); }
  #all(f: (x: string) => void): void { this.each(f); }
  #run(): void { this.hook(); }
  #join(c: Item, f: () => void): string { f(); return c.name; }
  go(): string { %s }
}
'''
PRE='''import { G%d, Item } from "velt/gen";
function mk(s: string): string { return s + ".".repeat(24); }
function churn(): void { const t: string[] = []; for (let i = 0; i < 60; i++) t.push(mk("junk" + String(i))); const u: Item[] = []; for (let i = 0; i < 60; i++) u.push(new Item(mk("x" + String(i)))); if (t.length === 1) console.log(t, u.length); }
let hit: (() => void) | null = null;
class Loud extends Item { [Symbol.dispose](): void { const h = hit; hit = null; if (h !== null) h(); churn(); } }
'''
ACT={"field":"b.cur = null;","text":"b.cur = null;","up":"if (b.cur !== null) b.cur.up = null;","elem":"b.items.length = 0;","elemName":"b.items.length = 0;","word":"b.words.length = 0;","loop":"b.items.length = 0;","index":"b.items.length = 0;","map":"b.by.clear();","key":"b.words.length = 0;","local":"b.items.length = 0;","walk":"b.cur = null;","arg":"b.items.length = 0;"}
pairs=list(itertools.product(READ,EVENT)); R.shuffle(pairs)
mod=MOD
for i in range(n):
    r,e=pairs[i%len(pairs)]; mod+=BODY%(i,"return 'left out';" if i in OUT else ("let hold: Item | null = this.other; this.other = null; if (hold !== null && hold.name === '') return 'no name'; " if e=="dropHeld" else "")+READ[r].replace("@",EVENT[e]))
    act=ACT[r]; loud=e.startswith("drop"); keep=R.random()<.5; plain=R.random()<.2
    over=""
    if e in("hook","hookPrivate"): over=f"override hook(): void {{ const h = hit; hit = null; if (h !== null) h(); churn(); }}"
    if e in("each","eachList"): over=f"got: ((x: string) => void) | null = null; override each(f: (x: string) => void): void {{ f(mk('k')); {'this.got = f; ' if keep else ''}const h = hit; hit = null; if (h !== null) h(); churn(); }}"
    own=""
    if e.startswith("map"):
        m={"mapDelete":"override delete(k: string): boolean { const r = super.delete(k); @ return r; }","mapHas":"override has(k: string): boolean { @ return super.has(k); }","mapSet":"override set(k: string, v: Item): this { @ return super.set(k, v); }"}[e]
        own="class M extends Map<string, Item> { "+m.replace("@","const h = hit; hit = null; if (h !== null) h(); churn();")+" }\n"
    if e=="getter": over="override get size(): number { const h = hit; hit = null; if (h !== null) h(); churn(); return 2; }"
    X=f"class X extends G{i} {{ {over} }}\n" if over or not plain else ""
    T="X" if X else f"G{i}"; I=R.choice(["Item","Loud"]) if loud else "Item"
    t=f"// {r} {e} {'keep' if keep and 'each' in e else ''}\n"+PRE%i+own+X
    t+=f"const b = new {T}();\nfunction fill(): void {{ const c = new Item(mk('cur')); c.up = new Item(mk('up')); b.cur = c; b.items = [new {'Item'}(mk('i0')), new Item(mk('i1'))]; b.words = [mk('w0'), mk('w1')]; b.by.set('k', new Item(mk('by'))); b.other = new Loud(mk('o')); b.others = [new Loud(mk('p'))]; {'b.held = new M(); ' if own else ''}b.held.set('k', new {'Item' if own else 'Loud'}(mk('h'))); }}\n"
    t+=f"fill(); hit = () => {{ {act} churn(); }};\nconsole.log(b.go());\n"
    if keep and "each" in e: t+="if (b.got !== null) b.got(mk('later')); console.log(b.words.length);\n" if X else ""
    t+="hit = null; fill(); console.log(b.go());\n"
    if i in OUT: continue
    p=D/f"p{i:04}"; p.mkdir(parents=True,exist_ok=True); (p/"main.velt").write_text(t)
S.mkdir(exist_ok=True); (S/"index.velt").write_text(mod)
