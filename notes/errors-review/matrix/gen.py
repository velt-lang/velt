import os
O={ # name: (decls, expr)
"nullget":("const o: any = null;","o.x"),"undefcall":("const o: any = undefined;","o()"),"nocall":("const o: any = {};","o.nope()"),"deep":("const o: any = {};","o.a.b"),
"nullset":("const o: any = null;","(o.x = 1)"),"idxnull":("const o: any = null;",'o["k"]'),"spreadnum":("const o: any = 5;","[...o].length"),"destr":("const o: any = null;","(({ a }: any) => a)(o)"),
"newany":("const o: any = {};","new o()"),"inop":("const o: any = 5;",'"a" in o'),"instof":("const o: any = 5;","(({}) as any) instanceof o"),"keysnull":("const o: any = null;","Object.keys(o).length"),
"entriesnull":("const o: any = null;","Object.entries(o).length"),"jsonbig":("const o: any = { a: 1n };","JSON.stringify(o)"),"jsoncirc":("const o: any = {}; o.self = o;","JSON.stringify(o)"),
"frozen":("const o: any = Object.freeze({ a: 1 });","(o.a = 2)"),"bigmix":("const o: any = 1n;","o + 1"),"symstr":('const o: any = Symbol("q");','o + ""'),"castnum":('const o: any = "s";',"(o as number) + 1"),
"forof":("const o: any = 5;","(() => { let n = 0; for (const x of o) n++; return n; })()"),"parse":('const o: any = "{";',"JSON.parse(o)"),"trap":("const o: any = new Proxy({}, { get() { throw new RangeError(\"t\"); } });","o.x"),
"getter":('const o: any = { get x() { throw new RangeError("g"); } };',"o.x"),"tostr":('const o: any = { toString() { throw new RangeError("s"); } };',"`${o}`"),"held":('const o: any = { f() { throw new RangeError("h"); } };',"o.f()"),
"typed":('function b(): number { throw new RangeError("t"); }',"b()"),"fixed":("const o: any = 2.5;","o.toFixed(200)"),"idx":("const xs: number[] = [1];","xs.at(0)!.toFixed(200)"),"regex":('const o: any = "(";',"new RegExp(o).source"),
"delnull":("const o: any = null;","delete o.x"),"typedset":('class A { #v = 1; set v(x: number) { throw new RangeError("ts"); } get v(): number { return this.#v; } } const a = new A();',"(a.v = 2)"),
"assert":('type R = { k: "n"; n: number } | { k: "s" } | { k: "z" }; type N = { k: "s" } | { k: "z" }; const rs: R[] = [{ k: "n", n: 1 }];',None),
}
T={
"gen":"function* g(): Generator<unknown> {{ yield 1; yield {e}; }}\nfor (const x of g()) console.log(x === 1);\nconsole.log(\"after\");",
"genloop":"function* g(): Generator<number> {{ yield 1; const v: unknown = {e}; console.log(typeof v); }}\nconst it = g(); it.next(); it.next();\nconsole.log(\"after\");",
"rej":"async function f(): Promise<unknown> {{ return {e}; }}\nf().then(() => console.log(\"no\"), () => console.log(\"rej\"));",
"cb":"Promise.resolve(1).then(() => {{ const v: unknown = {e}; console.log(typeof v); }}).then(() => console.log(\"no\"), () => console.log(\"rej\"));",
"fin":"function f(): void {{ try {{ const v: unknown = {e}; console.log(typeof v); }} finally {{ console.log(\"fin\"); }} }}\nf();\nconsole.log(\"after\");",
"map":"async function f(): Promise<number> {{ return [1].map((x) => {{ const v: unknown = {e}; return typeof v === \"string\" ? 1 : x; }}).length; }}\nf().then(() => console.log(\"no\"), () => console.log(\"rej\"));",
"agen":"async function* g(): AsyncGenerator<number> {{ yield 1; const v: unknown = {e}; console.log(typeof v); }}\nasync function r(): Promise<void> {{ for await (const x of g()) console.log(x); console.log(\"after\"); }}\nr().then(() => console.log(\"no\"), () => console.log(\"rej\"));",
}
for on,(d,e) in O.items():
    if e is None: continue
    for tn,t in T.items():
        open(f"{on}-{tn}.velt","w").write(d+"\n"+t.format(e=e)+"\n")
