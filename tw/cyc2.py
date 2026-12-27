import subprocess,os,sys,tempfile,re,shutil
V,STD,SUP=sys.argv[1:4]; only=sys.argv[4:] 
D=lambda body,decl='':decl+body
P={
'default_param':'class Bus { on: ((n: number) => void)[] = []; n = 0; }\nfunction mk() { const b = new Bus(); b.on.push((n: number, by = 1) => { b.n += n + by; }); for (const f of b.on) f(2); return b.n; }',
'default_only':'class Bus { on: () => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (by = 1) => { b.n += by; }; b.on(); return b.n; }',
'default_text':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (by = "x") => by + b.n; b.on(); return b.n; }',
'destructured':'class Bus { on: (p: { a: number }) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = ({ a }) => { b.n += a; }; b.on({ a: 2 }); return b.n; }',
'tuple_rest':'class Bus { on: (...a: [number, string]) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (x, y) => { b.n += x + y.length; }; b.on(1, "a"); return b.n; }',
'iface_method':'interface Fire { fire(n: number): void; }\nclass Bus { on: (n: number) => void = () => {}; n = 0; }\nclass K implements Fire { constructor(public b: Bus) {} fire(n: number): void { this.b.n += n; } }\nfunction mk() { const b = new Bus(); const k: Fire = new K(b); b.on = (n) => k.fire(n); b.on(1); return b.n; }',
'method_bound':'class Bus { on: (n: number) => void = () => {}; n = 0; add(n: number): void { this.n += n; } }\nfunction mk() { const b = new Bus(); b.on = b.add.bind(b); b.on(1); return b.n; }',
'any_write':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); const a: any = b; a.on = () => "s" + b.n; b.on(); return b.n; }',
'any_write_other':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); const a: any = b; a.on = (n?: number, m?: number): string => "s" + b.n + (n ?? 0); b.on(); return b.n; }',
'any_write_ret':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); const a: any = b; a.on = (): any => "s" + b.n; b.on(); return b.n; }',
'any_param':'class Bus { on: () => string = () => ""; n = 0; }\nfunction set(b: Bus, f: any): void { b.on = f; }\nfunction mk() { const b = new Bus(); set(b, () => "s" + b.n); b.on(); return b.n; }',
'any_array':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); const l: any[] = [() => "s" + b.n]; b.on = l[0]; b.on(); return b.n; }',
'unknown_narrow':'class Bus { on: Function | null = null; n = 0; }\nfunction mk() { const b = new Bus(); const u: unknown = () => { b.n++; }; if (typeof u === "function") b.on = u; b.on?.(); return b.n; }',
'assign':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); Object.assign(b, { on: () => "s" + b.n }); b.on(); return b.n; }',
'assign_num':'class Bus { on: () => any = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); Object.assign(b, { on: (x?: string) => 1 + b.n }); b.on(); return b.n; }',
'reflect_set':'class Bus { on: () => string = () => ""; n = 0; }\nfunction mk() { const b = new Bus(); Reflect.set(b, "on", () => "s" + b.n); b.on(); return b.n; }',
'generic_class':'class Sig<A, R> { fs: ((a: A) => R)[] = []; hit(a: A): void { for (const f of this.fs) f(a); } }\nclass Bus { s = new Sig<number, string>(); n = 0; }\nfunction mk() { const b = new Bus(); b.s.fs.push((a) => "x" + (b.n += a)); b.s.hit(2); return b.n; }',
'generic_add':'class Sig<A> { fs: ((a: A) => void)[] = []; add(f: (a: A) => void): this { this.fs.push(f); return this; } }\nclass Bus { s = new Sig<string>(); n = 0; }\nfunction mk() { const b = new Bus(); b.s.add(() => { b.n++; }).add((a) => { b.n += a.length; }); for (const f of b.s.fs) f("ab"); return b.n; }',
'wider_array':'class Bus { on: ((n: number | string) => void)[] = []; n = 0; }\nfunction mk() { const b = new Bus(); const f = (n: number | string | boolean) => { b.n += String(n).length; }; b.on.push(f); for (const g of b.on) g(2); return b.n; }',
'bool_union':'class Bus { on: (v: boolean) => number | string = () => 1; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (v) => v ? b.n : "x"; b.on(true); return b.n; }',
'ret_undefined':'class Bus { on: () => number | undefined = () => undefined; n = 0; }\nfunction mk() { const b = new Bus(); b.on = () => b.n; b.on(); return b.n; }',
'void_ret':'class Bus { on: () => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = () => b.n++; b.on(); return b.n; }',
'async_cb':'class Bus { on: (n: number) => Promise<number> = async () => 0; n = 0; }\nfunction mk() { const b = new Bus(); b.on = async (n) => b.n + n; return b.n; }',
'async_void':'class Bus { on: () => void | Promise<void> = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = async () => { b.n++; }; return b.n; }',
'gen_cb':'class Bus { on: () => Generator<number> = function* () {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = function* () { yield b.n; }; let s = 0; for (const x of b.on()) s += x; return s; }',
'int_float':'class Bus { on: (n: i32) => i64 = () => 0; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (n) => { b.n += 1; return 3; }; b.on(2); return b.n; }',
'enum_param':'enum E { A, B }\nclass Bus { on: (e: E) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); const f = (n: number) => { b.n += n; }; b.on = f; b.on(E.B); return b.n; }',
'str_enum':'enum E { A = "a", B = "b" }\nclass Bus { on: (e: E) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); const f = (n: string) => { b.n += n.length; }; b.on = f; b.on(E.B); return b.n; }',
'literal_union':'class Bus { on: (e: "x" | "y") => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); const f = (n: string) => { b.n += n.length; }; b.on = f; b.on("x"); return b.n; }',
'num_literal':'class Bus { on: () => number = () => 1; n = 0; }\nfunction mk() { const b = new Bus(); const f = (): 0 | 1 => b.n > 3 ? 0 : 1; b.on = f; b.on(); return b.n; }',
'guard':'class Bus { on: (v: unknown) => boolean = () => false; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (v): v is string => typeof v === "string" && b.n === 0; b.on(1); return b.n; }',
'fn_returns_fn':'class Bus { on: () => () => void = () => () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = () => () => { b.n++; }; b.on()(); return b.n; }',
'map_of_fn':'class Bus { on = new Map<string, (...a: any[]) => void>(); n = 0; }\nfunction mk() { const b = new Bus(); b.on.set("a", (x: number, y: string) => { b.n += x; }); b.on.get("a")!(1, "b"); return b.n; }',
'object_lit':'interface H { ok: (n: number) => void; bad?: (e: Error) => void }\nclass Bus { h: H | null = null; n = 0; }\nfunction mk() { const b = new Bus(); b.h = { ok: () => { b.n++; }, bad: (e) => { b.n--; } }; b.h.ok(1); return b.n; }',
'iface_generic':'interface Ob<T> { next(v: T): void }\nclass Sub { obs: Ob<number>[] = []; n = 0; }\nfunction mk() { const s = new Sub(); s.obs.push({ next: (v) => { s.n += v; } }); for (const o of s.obs) o.next(2); return s.n; }',
'conditional':'class Bus { on: (n: number) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); const f = b.n ? (n: number) => { b.n += n; } : (a: number) => { b.n -= a; }; b.on = f; b.on(1); return b.n; }',
'spread_obj':'type O = { on: () => void };\nclass Bus { o: O = { on: () => {} }; n = 0; }\nfunction mk() { const b = new Bus(); const x = { on: () => { b.n++; }, z: 1 }; b.o = { ...x }; b.o.on(); return b.n; }',
'opt_this':'class Bus { on?: (this: Bus, n?: number) => void; n = 0; }\nfunction mk() { const b = new Bus(); b.on = () => { b.n++; }; return b.n; }',
'array_param':'class Bus { on: (xs: number[]) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (xs) => { b.n += xs.length; }; b.on([1]); return b.n; }',
'array_two':'class Bus { on: (n: number, xs: number[]) => void = () => {}; n = 0; }\nfunction mk() { const b = new Bus(); b.on = (n, xs) => { b.n += xs.length + n; }; b.on(1, [1]); return b.n; }',
'json_view':'class Bus { on: any[] = []; n = 0; }\nfunction mk() { const b = new Bus(); b.on.push({ f: (q: string, z: number) => { b.n++; } }); return b.n; }',
'const_view':'type V = { on: (s: string) => number };\nclass Bus { v: V | null = null; n = 0; }\nfunction mk() { const b = new Bus(); const o: any = { on: (s: any, t: any, u: any) => b.n }; b.v = o as V; b.v.on("a"); return b.n; }',
'abort':'class Bus { c = new AbortController(); n = 0; }\nfunction mk() { const b = new Bus(); b.c.signal.addEventListener("abort", () => { b.n++; }); return b.n; }',
'promise_then':'class Bus { p: Promise<number> | null = null; n = 0; }\nfunction mk() { const b = new Bus(); b.p = Promise.resolve(1).then((v) => v + b.n); return b.n; }',
'accessor':'class Bus { #on: (n: number) => void = () => {}; n = 0; set on(f: (n: number) => void) { this.#on = f; } hit(): void { this.#on(1); } }\nfunction mk() { const b = new Bus(); b.on = () => { b.n++; }; b.hit(); return b.n; }',
}
TAIL='\nfunction main() {\n  let s = 0;\n  const n = Number(process.argv[2]);\n  for (let i = 0; i < n; i++) s += Number(mk());\n  console.log(typeof s);\n}\n'
e=dict(os.environ,VELT_STD=STD,VELT_SUPPORT_LIB=SUP,VELT_ZIG=open('/home/user/b/zigpath').read().strip())
d=tempfile.mkdtemp(dir='/home/user/b/r10/f2'); e['VELT_BUILD_CACHE']=d+'/c'; e['VELT_HOME']=d
def rss(n):
    q=subprocess.Popen([d+'/x',str(n)],stdout=subprocess.DEVNULL,stderr=open(d+'/err','w'),env=e); _,st,ru=os.wait4(q.pid,0); q.returncode=0; return os.waitstatus_to_exitcode(st),ru.ru_maxrss,open(d+'/err').read()[:200]
import re as _r
MORE={}
for n,p in list(P.items()):
    MORE[n]=_r.sub(r'(const (\w) = new (\w+)\(\);)',r'\1 const also = \2; if (also.n > 1e15) console.log(also.n);',p,count=1)
P=MORE
P['none']='class Leaf { n = 1; }\nclass Bus { on: (n: number) => void = () => {}; n = 0; }\nfunction mk() { const l = new Leaf(); const also = l; const b = new Bus(); const c = b; b.on = (k) => { l.n += k; }; b.on(1); return c.n + also.n; }'
for n,p in P.items():
    if only and n not in only: continue
    open(d+'/m.velt','w').write(p+TAIL); r=subprocess.run([V,'build',d+'/m.velt','-o',d+'/x'],capture_output=True,text=True,env=e); o=r.stderr+r.stdout
    if r.returncode: print(f'{n:18}','BUILD','ICE' if 'ICE' in o or 'internal' in o else '',o.strip()[:400].replace('\n',' | ')); continue
    a=rss(100000); b=rss(600000); c=subprocess.run(['nm',d+'/x'],capture_output=True,text=True).stdout; print(f'{n:18}','collector' if 'cycleCollectDue' in c else '-        ',a[:2],b[:2],'GROWS' if b[1]>a[1]*1.8 else 'ok',b[2] if b[0] else '',flush=True)
shutil.rmtree(d)
