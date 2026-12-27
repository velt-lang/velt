"""An inherited method lends a part of its object while the program changes it: inherited.py <dir>."""
import itertools,sys
from pathlib import Path
H='''class Cell { constructor(public t: string) {} }
function mk(i: number): string { return "v".repeat(24) + String(i); }
function churn(): void { const t: string[] = []; for (let i = 0; i < 40; i++) t.push(mk(i + 100)); if (t.length === 1) console.log(t[0]); }
class Bag<V> {
  vals: V[] = []; head: V | null = null; m: Map<string, V> = new Map();
  put(v: V): void { this.vals.push(v); this.head = v; this.m.set(String(this.vals.length), v); }
  drop(): void { this.vals = []; this.head = null; this.m.clear(); }
  each(f: (v: V) => void): void { for (let i = 0; i < this.vals.length; i++) { f(this.vals[i]); } }
  top(f: (v: V) => void): void { const h = this.head; if (h !== null) f(h); }
  direct(f: (v: V) => void): void { if (this.head !== null) f(this.head); }
  of(f: (v: V) => void): void { for (const v of this.vals) f(v); }
  keyed(f: (v: V) => void): void { this.m.forEach((v) => f(v)); }
  after(f: () => void): number { f(); return this.vals.length; }
}
'''
SUB={"sub":"class X extends Bag<Cell> {}\n","two":"class W extends Bag<Cell> {}\nclass X extends W { more = 1; }\n","gen":"class Y<T> extends Bag<T> {}\nclass X extends Y<Cell> {}\n",
"sup":"class X extends Bag<Cell> { override each(f: (v: Cell) => void): void { super.each(f); } override direct(f: (v: Cell) => void): void { super.direct(f); } }\n",
"own":"class X extends Bag<Cell> { go(f: (v: Cell) => void): void { this.each(f); this.direct(f); } }\n"}
B="function build(k: number): X { const b = new X(); for (let i = 0; i < 4; i++) b.put(new Cell(mk(i + k))); return b; }\n"
# place: (declarations, expression, replace statement, wrapper params)
PL={"mod":("let x: X = build(0);\n","x","x = build(50);"),
"opt":("let x: X | null = build(0);\n","x!","x = null;"),
"field":("class Ho { x: X = build(0); }\nconst h = new Ho();\n","h.x","h.x = build(50);"),
"obj":("const h: { x: X } = { x: build(0) };\n","h.x","h.x = build(50);"),
"arr":("const a: X[] = [build(0)];\n","a[0]","a[0] = build(50);"),
"map":("const mm = new Map<string, X>([['k', build(0)]]);\n","mm.get('k')!","mm.set('k', build(50));"),
"stat":("class Ho { static x: X = build(0); }\n","Ho.x","Ho.x = build(50);"),
"base":("let x: Bag<Cell> = build(0);\n","x","x = build(50);"),
"local":(None,"x","x = build(50);"),}
OP={"drop":"%s.drop();","repl":"@","both":"%s.drop(); @"}
D=Path(sys.argv[1]);n=0
for (s,sd),(p,(d,x,r)),(o,op),me in itertools.product(SUB.items(),PL.items(),OP.items(),["each","top","direct","of","keyed","after","go"]):
    if me=="go" and (s!="own" or p=="base"): continue
    if o=="both" and s in("two","gen"): continue
    act=(op%x if "%" in op else op).replace("@",r)
    if me=="after": body=f"console.log({x}.after(() => {{ if (++n === 1) {{ {act} churn(); }} }}));"
    else: body=f"{x}.{me}((e) => {{ if (++n === 2 || '{me}' === 'top' || '{me}' === 'direct') {{ {act} churn(); }} console.log(e.t); }});"
    loc="let x: X = build(0); " if d is None else ""
    t=H+sd+B+(d or "")+f"let n = 0;\nfunction run(): void {{ {loc}{body} }}\nrun();\nchurn();\nconsole.log(n);\n"
    (D/f"{s}_{p}_{o}_{me}").mkdir(parents=True,exist_ok=True); (D/f"{s}_{p}_{o}_{me}"/"main.velt").write_text(t); n+=1
print(n)
