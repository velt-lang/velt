import random, sys, os
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); os.makedirs(out,exist_ok=True)
B={ # boundary: (imports, module-level, in main)
"chanAny":("channel","const ch = channel<any>(4);","spawn(async () => { await ch.send({ id: 1, data: \"x\" }); });\n  const m = await ch.receive(); console.log(typeof m);"),
"chanMsg":("channel","interface Msg { id: number; data: any; }\nconst ch = channel<Msg>(4);","spawn(async () => { await ch.send({ id: 1, data: \"x\" }); });\n  const m = await ch.receive(); console.log(m?.id);"),
"chanUnk":("channel","interface Msg { id: number; data: unknown; }\nconst ch = channel<Msg>(4);\nfunction post(d: unknown): Msg { return { id: 1, data: d }; }","const s = ch.trySend(post({ a: 1 }));\n  const m = await ch.receive(); console.log(m?.id);"),
"chanFn":("channel","const ch = channel<() => void>(4);","await ch.send(() => { console.log(\"job\"); });\n  const m = await ch.receive(); if (m) m();"),
"chanObj":("channel","class Job { name = \"j\"; done: (() => void) | null = null; opts: { [k: string]: any } = {}; }\nconst ch = channel<Job>(4);","await ch.send(new Job());\n  const m = await ch.receive(); console.log(m?.name);"),
"loop":("ForeignLoop","","const r = await ForeignLoop.run(() => { return 1; }, ForeignLoopWake.none()); console.log(r);"),
"loopApp":("ForeignLoop","let ticks = 0;\nfunction tick(): number { ticks++; return ticks; }","const r = await ForeignLoop.run(() => tick(), ForeignLoopWake.none()); console.log(r);"),
"loopAny":("ForeignLoop","function run(root: any): number { return typeof root === \"object\" ? 1 : 0; }","const root: any = { a: 1 }; const r = await ForeignLoop.run(() => run(root), ForeignLoopWake.none()); console.log(r);"),
"spawnAny":("","async function work(o: any): Promise<number> { return o.n as number; }","console.log(await spawn(work({ n: 3 })));"),
"none":("","",""),
}
def prog(r):
    ks=r.sample(list(B),r.randint(1,2)); imp=set()
    for k in ks:
        if B[k][0]: imp.add(B[k][0])
    L=[]
    if "channel" in imp: L.append('import { channel } from "velt/sync";')
    if "ForeignLoop" in imp: L.append('import { ForeignLoop, ForeignLoopWake } from "velt/task";')
    lt=r.choice(["(() => void)[]","any[]","Set<() => void>","Map<string, () => void>"])
    init={"(() => void)[]":"[]","any[]":"[]","Set<() => void>":"new Set()","Map<string, () => void>":"new Map()"}[lt]
    add={"(":"unmounted.push(f)","a":"unmounted.push(f)","S":"unmounted.add(f)","M":"unmounted.set(\"k\", f)"}[lt[0]]
    run={"(":"for (const f of i.unmounted) f();","a":"for (const f of i.unmounted) f();","S":"i.unmounted.forEach((f) => f());","M":"for (const f of i.unmounted.values()) f();"}[lt[0]]
    el=r.choice(["any","unknown","object | null"])
    L.append(f"class Instance {{ unmounted: {lt} = {init}; el: {el} = null; props: {{ [k: string]: any }} = {{}}; }}")
    L.append("let current: Instance | null = null;")
    L.append(f"function atEnd(f: () => void): void {{ if (current !== null) current.{add}; }}")
    L.append("function atStart(f: () => void): void { f(); }")
    sig=r.choice([0,1,2])
    if sig==1: L.append("function signal<T extends object>(v: T): T { return new Proxy(v, { get: (t: any, k: string | symbol) => t[k as string], set: (t: any, k: string | symbol, x: any) => { t[k as string] = x; return true; } }) as T; }")
    if sig==2: L.append("const subs: (() => void)[] = [];\nfunction effect(f: () => void): () => void { subs.push(f); f(); return () => { subs.length = 0; }; }")
    dt=r.choice(["(() => void) | null","any","((n: number) => void)[]"])
    fields=[f"draw: {'(() => void) | null' if dt!='any' else 'any'} = null;"]
    L.append("class Drawn { frames = 0; scene: any = null; "+" ".join(fields)+" listeners: ((n: number) => void)[] = []; handlers = new Map<string, (e: any) => void>();\n  start(): void { let n = 0; this.draw = () => { n++; this.frames++; }; this.listeners.push((k) => { n += k; }); this.handlers.set(\"x\", (e) => { n += 1; this.scene = e; }); }\n  dispose(): void { this.draw = null; this.listeners = []; }\n}")
    for k in ks:
        if B[k][1]: L.append(B[k][1])
    body=["let count = 0;","const c = new Drawn(); c.start();"]
    if sig==1: body.append("const st = signal({ n: 1, on: false }); st.n = 2;")
    if sig==2: body.append("const stop = effect(() => { count += c.frames; });")
    body.append(r.choice(["atEnd(() => { count++; c.draw = null; });","atEnd(() => { c.dispose(); count++; });","let t: any = null; atStart(() => { t = { a: 1 }; }); atEnd(() => { t = null; c.dispose(); });"]))
    ret=r.choice(["c","{ canvas: c, n: count }","{ onClick: () => { count++; } }","null"])
    L.append("function Component(props: any): any { "+" ".join(body)+f" return {ret}; }}")
    L.append("function mount(comp: (p: any) => any): Instance { const i = new Instance(); const was = current; current = i; i.el = comp({ a: 1 }) as any; i.props[\"k\"] = i.el; current = was; return i; }")
    L.append(f"function unmount(i: Instance): void {{ {run} }}")
    if r.random()<.6: L.append("const cfg: any = { a: 1 };\ncfg.a = 2;")
    L.append("async function main() {\n  const i = mount(Component);")
    for k in ks:
        if B[k][2]: L.append("  { "+B[k][2]+" }")
    L.append("  unmount(i); console.log(\"end\");\n}\nmain();")
    return "// "+" ".join(ks)+"\n"+"\n".join(L)+"\n"
for i in range(n): open(f"{out}/p{i:04}.velt","w").write(prog(random.Random(seed+i)))
