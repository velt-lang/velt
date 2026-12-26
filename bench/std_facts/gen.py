# Programs that mix a fact of the program (a subclass, a proxy, a method that throws, ...) with a use
# of std, both through `any`: 18 facts x 28 uses, four uses a program.
#   python3 gen.py <dir>          writes <dir>/<fact><n>.velt
#   run.sh <dir>/<fact><n>.velt   runs one whole, by the unit (kept answers checked) and in Node
import sys
V={
'sub':('class Bag extends Map<string, number> { override set(k: string, v: number): this { hits++; super.set(k, v + 1); return this; } override get(k: string): number | undefined { hits++; return super.get(k); } }','(() => { const b = new Bag(); b.set("a", 1); return b; })()'),
'subset':('class Tags extends Set<number> { override has(k: number): boolean { hits++; if (k > 90) { throw new RangeError("big"); } return super.has(k); } }','(() => { const b = new Tags(); b.add(3); return b; })()'),
'err':('class Oops extends Error { extra = 4; constructor(m: string) { super(m); this.name = "Oops"; } override toString(): string { hits++; return "oops:" + this.message; } }','new Oops("m")'),
'proxy':('','new Proxy({ a: 1, b: { c: 2 } } as any, { get(t: any, k: any) { hits++; return t[k]; }, has(t: any, k: any) { hits++; if (k === "zz") { throw new TypeError("no zz"); } return k in t; } })'),
'proxyset':('','new Proxy([3, 1, 2] as any, { set(t: any, k: any, v: any) { hits++; t[k] = v; return true; } })'),
'json':('class J { v = 2; toJSON(): any { hits++; return { v: this.v * 2 }; } }','new J()'),
'jsonthrow':('class T { v = 2; toJSON(): any { hits++; throw new RangeError("tj"); } toString(): string { throw new TypeError("ts"); } }','new T()'),
'valueof':('class N { v = 5; valueOf(): number { hits++; return this.v; } toString(): string { return "n" + this.v; } }','new N()'),
'frozen':('','Object.freeze({ a: 1, list: [1, 2] })'),
'iter':('class It { *[Symbol.iterator](): Generator<number> { hits++; yield 3; yield 1; } }','new It()'),
'iterthrow':('class Iu { *[Symbol.iterator](): Generator<number> { yield 3; hits++; throw new RangeError("it"); } }','new Iu()'),
'disp':('class D { n = 1; [Symbol.dispose](): void { hits++; if (this.n > 0) { throw new RangeError("disp"); } } }\nfunction useD(): void { using d = new D(); hits += d.n; }','(() => { try { useD(); } catch (e) { hits += 10; } const d = new D(); d.n = 0; return d; })()'),
'getter':('','({ get a(): number { hits++; return hits; }, b: 2 })'),
'getthrow':('','({ get a(): number { hits++; throw new RangeError("ga"); }, b: 2 })'),
'then':('class Th { then(ok: (v: number) => void, no: (e: any) => void): void { hits++; no(new RangeError("th")); } }','new Th()'),
'virt':('class Base { go(): string { return "b"; } toString(): string { return this.go(); } }\nclass Sub extends Base { override go(): string { hits++; throw new RangeError("go"); } }','new Sub()'),
'symprim':('class SP { [Symbol.toPrimitive](h: string): any { hits++; return h === "number" ? 4 : "p" + h; } }','new SP()'),
'fn':('','((x: number) => { hits++; if (x > 2) { throw new RangeError("f" + x); } return x; })'),
}
U={
'json':'JSON.stringify(v)','str':'String(v)','tmpl':'`${v}`','plus':'v + "!"','keys':'Object.keys(v).join()','entries':'JSON.stringify(Object.entries(v))',
'assign':'JSON.stringify(Object.assign({ z: 1 }, v))','from':'JSON.stringify(Array.from(v as Iterable<any>))','spread':'JSON.stringify([...v])','in':'String("zz" in v)','clone':'[v, [v]].join()',
'sort':'[5, 3, v].map(String).sort().join()','cb':'JSON.stringify([1, 2, 3].map((x): any => v(x)))','reflect':'String(Reflect.set(v, "a", 9)) + v.a','write':'(v.a = 7, String(v.a))','has':'String(v.has(95))','get':'String(v.get("a"))','set':'(v.set("q", 1), String(v.size))',
'eq':'String([v].includes(v)) + Object.prototype.toString.call(v)','num':'String(Number(v))','await':'JSON.stringify(await v)','all':'JSON.stringify(await Promise.all([v, 1]))','map':'String(new Map([[v, 1]]).get(v))','del':'String(delete v.b) + String("b" in v)','log':'(console.log([v instanceof Error ? 1 : v]), "")','push':'(v.push(4), v.join())','foreach':'(v.forEach((x: any, k: any) => { out += String(x) + k; }), out)','inst':'String(v instanceof Error) + String(v instanceof Map)',
}
import os; out = sys.argv[1]; os.makedirs(out, exist_ok=True)
n=0
for a,(d,e) in V.items():
    us=list(U)
    for g in range(0,len(us),4):
        body=''
        for u in us[g:g+4]:
            body+=f'  try {{ const v: any = {e}; let out = ""; const r = {U[u]}; console.log("{u}", r, hits); }} catch (e: any) {{ console.log("{u} !", e instanceof Error ? e.name : typeof e, hits); }}\n'
        open(f'{out}/{a}{g//4}.velt','w').write(f'let hits = 0;\n{d}\nasync function main() {{\n{body}}}\nawait main();\n'); n+=1
print(n)
