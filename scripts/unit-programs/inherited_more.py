"""More shapes of inherited.py: getters, async, generators, casts, any: inherited_more.py <dir>."""
import sys
from pathlib import Path
exec((Path(__file__).resolve().parent/"inherited.py").read_text().split("D=Path")[0])
D=Path(sys.argv[1]); n=0
H2=H.replace("  after(f:","""  get peek(): V | null { return this.head; }
  viaGet(f: (v: V) => void): void { if (this.peek !== null) f(this.peek); }
  viaThis(f: (v: V) => void): void { const go = () => { for (let i = 0; i < this.vals.length; i++) f(this.vals[i]); }; go(); }
  async slow(f: (v: V) => void): Promise<void> { for (let i = 0; i < this.vals.length; i++) { await 0; f(this.vals[i]); } }
  async slow2(f: () => void): Promise<V | null> { const h = this.head; await 0; f(); await 0; return h; }
  *gen(): Generator<V> { for (let i = 0; i < this.vals.length; i++) yield this.vals[i]; }
  static run<U>(b: Bag<U>, f: (v: U) => void): void { for (let i = 0; i < b.vals.length; i++) f(b.vals[i]); }
  two(v: V | null, f: () => void): V | null { f(); return v; }
  pass(f: (a: V[], v: V) => void): void { f(this.vals, this.vals[0]); }
  cb: ((v: V) => string) | null = null;
  after(f:""",1)
I="interface Each { each(f: (v: Cell) => void): void; direct(f: (v: Cell) => void): void; }\n"
TE="(e) => { if (++n === 1) { @ churn(); } console.log(e.t); }"
M={"viaGet":"X.viaGet(%s);"%TE,"viaThis":"X.viaThis(%s);"%TE,"slow":"await X.slow(%s);"%TE,"slow2":"console.log((await X.slow2(() => { @ churn(); }))?.t);",
"gen":"for (const e of X.gen()) { if (++n === 1) { @ churn(); } console.log(e.t); }","static":"Bag.run(X, %s);"%TE,
"two":"console.log(X.two(X.head, () => { @ churn(); })?.t);","two2":"console.log(X.two(X.vals[1], () => { @ churn(); })?.t);",
"pass":"X.pass((a, v) => { @ churn(); console.log(v.t, a.length); });",
"castEach":"(X as Bag<Cell>).each(%s);"%TE,"castIdx":"console.log((X as Bag<Cell>).vals[idx()].t);","castPut":"(X as Bag<Cell>).vals[idx()] = new Cell('z'); console.log(X?.vals.length);",
"castHead":"use((X as Bag<Cell>).head!, () => { @ churn(); });","castVals":"use((X as Bag<Cell>).vals[0], () => { @ churn(); });","castNested":"use2((X as Bag<Cell>).vals, idx());",
"cb":"X.cb = (v) => { @ churn(); return v.t + big; }; console.log(X.cb(new Cell(mk(7))));",
"iface":"const q: Each = X; q.each(%s);"%TE,"ifaceD":"(X as Each).direct(%s);"%TE,"any":"const q: any = X; q.each(%s);"%TE.replace("(e)","(e: Cell)"),
"bound":"const g = (f: (v: Cell) => void) => X.each(f); g(%s);"%TE,"for":"for (const e of X.vals) { if (++n === 1) { @ churn(); } console.log(e.t); }",
"mapcb":"console.log(X.vals.map((e) => { if (++n === 1) { @ churn(); } return e.t; }).join());"}
for s,sd in SUB.items():
  for p,(d,x,r) in PL.items():
    for o,op in OP.items():
      if o=="both": continue
      act=(op%x if "%" in op else op).replace("@",r)
      for me,b in M.items():
        a="async " if "await" in b else ""
        body=b.replace("X.",x+".").replace("(X as","("+x+" as").replace("= X;","= "+x+";").replace("X?.",x.rstrip("!")+("?." if x.endswith("!") else ".")).replace("(X,","("+x+",").replace("@",act)
        idx=f"function idx(): number {{ {act} churn(); return 0; }}\n" if d else ""
        if "idx()" in b and not d: continue
        t=H2+I+sd+B+(d or "")+"let n = 0;\nconst big = mk(3);\nfunction use(c: Cell, f: () => void): void { f(); console.log(c.t); }\nfunction use2(v: Cell[], i: number): void { console.log(v[i].t); }\n"+idx+f"{a}function run() {{ {'let x: X = build(0); ' if d is None else ''}{body} }}\n{'await ' if a else ''}run();\nchurn();\nconsole.log(n);\n"
        q=D/f"{s}_{p}_{o}_{me}"; q.mkdir(parents=True,exist_ok=True); (q/"main.velt").write_text(t); n+=1
print(n)
