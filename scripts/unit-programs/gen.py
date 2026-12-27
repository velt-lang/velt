"""Programs in which the program's code replaces what a body of std is reading: gen.py <seed> <n> <dir>.
Each: a std class (plain, a subclass, a generic subclass, two down), who interrupts std (a callback, an override, a getter,
a listener, toString, toJSON, [Symbol.dispose]), what it does to what is read, how the object is held."""
import random,sys,os,json
from pathlib import Path
PRE='''let log: string[] = [];
let steps = 0;
const kept: (() => void)[] = [];
function mk(i: number): string { return "v".repeat(24) + String(i); }
function say(x: unknown): void { log.push(String(x)); }
function churn(): void { const t: string[] = []; for (let i = 0; i < 40; i++) t.push(mk(i + 100)); if (t.length === 1) say(t[0]); }
let spare: Held | null = null;
class Cell { constructor(public t: string) {} toString(): string { return this.t; } }
let dsp: (() => void) | null = null;
class Held { constructor(public t: string) {} [Symbol.dispose](): void { const h = dsp; dsp = null; if (h !== null) h(); churn(); } toString(): string { return this.t; } }
'''
# element types: how one is made, how it is said
ELS={"string":("mk(%s)","%s"),"Cell":("new Cell(mk(%s))","%s.t"),"Held":("new Held(mk(%s))","%s.t"),"string[]":("[mk(%s), mk(%s)]","%s.join('+')"),"{ a: string }":("{ a: mk(%s) }","%s.a"),"any":("(new Cell(mk(%s)) as any)","%s")}
def el(t,i): m=ELS[t][0]; return m.replace("%s",str(i))
def sayit(t,x): return ELS[t][1].replace("%s",x)
PEER="x"
DSP=False
DROP="spare = null;"
def tick(n,act):
    import re as _r
    act=_r.sub(r"(?<![\w.])x(?=[.\[])",PEER,act)
    if DSP: return "if (++steps === %d) { dsp = () => { %s }; %s churn(); }"%(n,act,DROP)
    return "if (++steps === %d) { %s churn(); }"%(n,act)

def shape(r,std,targs,body,extends_args="",kinds=("plain","sub","generic","two")):
    """The class X over std<targs>: (declarations, type, constructor name)."""
    k=r.choice([x for x in kinds if x!="plain" or not body]) if body else r.choice(kinds)
    t=", ".join(targs); a="<%s>"%t if targs else ""
    if k=="plain": return "",std+a,std+a,k
    if k=="sub" or not targs: 
        if k=="two": return "class M extends %s%s { tag = mk(9); }\nclass X extends M { %s }\n"%(std,a,body),"X","X",k
        return "class X extends %s%s { %s }\n"%(std,a,body),"X","X","sub"
    last=targs[-1]; pre=targs[:-1]; g="<%s>"%", ".join(pre+["T"])
    if k=="generic": return "class X<T extends %s = %s> extends %s%s { %s }\n"%(last,last,std,g,body.replace("ELT","T")),"X<%s>"%last,"X<%s>"%last,k
    return "class G<T> extends %s%s { tag = mk(8); }\nclass X extends G<%s> { %s }\n"%(std,g,last,body),"X","X",k

def hold(r,ty,made,use,plainty=None):
    """How the object is held while it is used: a variable, a field, an any, through a function, module state."""
    h=r.choice(["var","field","any","fn","state","closure"])
    if PEER!="x": use="peer = x; "+use; made=made
    pre="let peer: %s = null;\n"%("any" if "any" in PEER else ty+" | null") if PEER!="x" else ""
    m,h=hold0(r,ty,made,use,h); return pre+m,h+"/"+PEER
def hold0(r,ty,made,use,h):
    if h=="var": return "const x: %s = %s;\n%s"%(ty,made,use),h
    if h=="field": return "class Own { x: %s = %s; run(): void { const own = this; const x = this.x; %s } }\nnew Own().run();"%(ty,made,use),h
    if h=="any": return "function run(y: any): void { const x = y as %s; %s }\nrun(%s);"%(ty,use,made),h
    if h=="fn": return "function run(x: %s): void { %s }\nrun(%s);"%(ty,use,made),h
    if h=="state": return "let x: %s = %s;\nfunction run(): void { %s }\nrun();"%(ty,made,use),h
    return "function make(): () => void { const x: %s = %s; return () => { %s }; }\nmake()();"%(ty,made,use),h

def arr(r):
    t=r.choice(list(ELS)); n=r.randint(2,6); at=r.randint(1,n)
    acts=["x.length = 0;","x.splice(0, %d);"%r.randint(1,n),"for (let i = 0; i < 50; i++) x.push(%s);"%el(t,"i"),"x[%d] = %s;"%(r.randrange(n),el(t,77)),"x.pop();","x.shift();","x.reverse();","x.fill(%s);"%el(t,5),"x.length = 0; x.push(%s);"%el(t,6),"const o = x.splice(0, 1); kept.push(() => say(o.length));"]
    a=tick(at,r.choice(acts)); s=sayit(t,"e")
    use=r.choice(["x.forEach((e) => { @A say(@S); });","say(x.map((e) => { @A return @S; }).length);","say(x.filter((e) => { @A return @S.length > 3; }).length);","say(x.reduce((p, e) => { @A return p + @S.length; }, 0));","x.sort((e, f) => { @A return @S < %s ? -1 : 1; }); say(x.length);"%sayit(t,"f"),"say(x.toSorted((e, f) => { @A return @S < %s ? -1 : 1; }).length);"%sayit(t,"f"),"say(x.flatMap((e) => { @A return [@S, @S]; }).length);","say(x.find((e) => { @A return @S === 'no'; }) === undefined);","say(x.findLast((e) => { @A return @S === 'no'; }) === undefined);","say(x.some((e) => { @A return @S === 'no'; }));","say(x.every((e) => { @A return @S !== 'no'; }));","say(Array.from(x, (e) => { @A return @S; }).length);","say(x.values().map((e) => { @A return @S; }).toArray().length);","say(x.values().filter((e) => { @A return @S !== 'no'; }).toArray().length);","x.values().forEach((e) => { @A say(@S); });","say(Map.groupBy(x, (e) => { @A return @S; }) !== null);","say(x.findIndex((e) => { @A return @S === 'no'; }));","say(x.reduceRight((p, e) => { @A return p + @S.length; }, 0));","say(x.map((e) => { kept.push(() => say(@S)); @A return e; }).length);"]).replace("@A",a).replace("@S",s)
    body=""
    d,ty,ctor,k=shape(r,"Array",[t],body,kinds=("plain",))
    if k=="plain": ty=t+"[]" if t.isalpha() else "Array<%s>"%t; made="[%s]"%", ".join(el(t,i) for i in range(n)); made="(%s as %s)"%(made,ty)
    else: d+="function build(): %s { const b = new %s(); %s return b; }\n"%(ty,ctor," ".join("b.push(%s);"%el(t,i) for i in range(n))); made="build()"
    m,h=hold(r,ty,made,use); return d+m,("Array",k,h)

def setm(r):
    t=r.choice(["string","Cell","Held","any"]); n=r.randint(2,6); at=r.randint(1,n); isM=r.random()<.5
    e="e"; s=sayit(t,"e")
    if isM:
        acts=["x.clear();","x.delete('k%d');"%r.randrange(n),"for (let i = 0; i < 50; i++) x.set('n' + i, %s);"%el(t,"i"),"x.set('k%d', %s);"%(r.randrange(n),el(t,77)),"x.clear(); x.set('z', %s);"%el(t,5)]
        a=tick(at,r.choice(acts))
        use=r.choice(["x.forEach((e, k) => { @A say(k + @S); });","say(x.values().map((e) => { @A return @S; }).toArray().length);","say(x.entries().map((p) => { const e = p[1]; @A return p[0] + @S; }).toArray().join());","say(x.values().reduce((p, e) => { @A return p + @S.length; }, 0));","for (const [k, e] of x) { @A say(k + @S); }","say(x.values().some((e) => { @A return @S === 'no'; }));","say(x.values().find((e) => { @A return @S === 'no'; }) === undefined);","say(Array.from(x, ([k, e]) => { @A return k + @S; }).length);","say(x.keys().filter((k) => { @A return k !== 'q'; }).toArray().join());","x.values().forEach((e) => { kept.push(() => say(@S)); @A });","say(x.values().flatMap((e) => { @A return [@S]; }).toArray().length);"])
        body=r.choice(["","","override get(k: string): ELT | undefined { churn(); return super.get(k); }","override set(k: string, v: ELT): this { churn(); super.set(k, v); return this; }","extra = mk(3);"]).replace("ELT",t)
        d,ty,ctor,k=shape(r,"Map",["string",t],body,kinds=("sub","two") if "override" in body else ("plain","sub","generic","two"))
        d+="function build(): %s { const b = new %s(); %s return b; }\n"%(ty,ctor," ".join("b.set('k%d', %s);"%(i,el(t,i)) for i in range(n))); nm="Map"
    else:
        acts=["x.clear();","for (const e of [...x].slice(0, 1)) x.delete(e);","for (let i = 0; i < 50; i++) x.add(%s);"%el(t,"i + 200"),"x.clear(); x.add(%s);"%el(t,5)]
        a=tick(at,r.choice(acts))
        # A set-like of the program's, whose has() or keys() runs while std walks x.
        like="{ size: 9, has: (v: unknown): boolean => { @A say(v); return %s; }, keys: (): Iterator<%s> => { @A return new Set<%s>([%s]).values(); } }"%(r.choice(["true","false","steps %% 2 === 0".replace("%%","%")]),t,t,el(t,1))
        use=r.choice(["x.forEach((e) => { @A say(@S); });","say(x.values().map((e) => { @A return @S; }).toArray().length);","for (const e of x) { @A say(@S); }","say(x.values().every((e) => { @A return @S !== 'no'; }));","say(Array.from(x, (e) => { @A return @S; }).length);","x.values().forEach((e) => { kept.push(() => say(@S)); @A });"]+["say(x.%s(LIKE)%s);"%m for m in [("difference",".size"),("intersection",".size"),("isSubsetOf",""),("isDisjointFrom",""),("union",".size"),("symmetricDifference",".size"),("isSupersetOf","")]]).replace("LIKE",like)
        body=r.choice(["","","override has(v: ELT): boolean { churn(); return super.has(v); }","override add(v: ELT): this { churn(); super.add(v); return this; }","extra = mk(3);"]).replace("ELT",t)
        d,ty,ctor,k=shape(r,"Set",[t],body,kinds=("sub","two") if "override" in body else ("plain","sub","generic","two"))
        d+="function build(): %s { const b = new %s(); %s return b; }\n"%(ty,ctor," ".join("b.add(%s);"%el(t,i) for i in range(n))); nm="Set"
    use=use.replace("@A",a).replace("@S",s)
    m,h=hold(r,ty,"build()",use); return d+m,(nm,k,h)

def pairs(r):
    std=r.choice(["URLSearchParams","Headers","FormData"]); n=r.randint(2,5); at=r.randint(1,n)
    acts=["for (const k of ['ka', 'kb', 'kc', 'kd', 'ke']) x.delete(k);","x.delete('kb');","for (let i = 0; i < 40; i++) x.append('n' + i, mk(i));","x.set('ka', mk(70));","x.set('kc', mk(71)); x.delete('ka');"]
    a=tick(at,r.choice(acts))
    use=r.choice(["x.forEach((v, k) => { @A say(k + v); });","for (const [k, v] of x) { @A say(k + v); }","for (const v of x.values()) { @A say(v); }","for (const k of x.keys()) { @A say(k); }","say(Array.from(x.entries(), ([k, v]) => { @A return k + v; }).join());","say(x.entries().map(([k, v]) => { @A return k + v; }).toArray().length);","x.forEach((v, k) => { kept.push(() => say(k + v)); @A });"]).replace("@A",a)
    ov={"URLSearchParams":"override get(k: string): string | null { churn(); return super.get(k); }","Headers":"override get(k: string): string | null { churn(); return super.get(k); }","FormData":""}[std]
    d,ty,ctor,k=shape(r,std,[],r.choice(["","extra = mk(3);",ov]),kinds=("plain","sub","two"))
    d+="function build(): %s { const b = new %s(); %s return b; }\n"%(ty,ctor," ".join("b.append('k%s', mk(%d));"%("abcde"[i],i) for i in range(n)))
    m,h=hold(r,ty,"build()",use); return d+m,(std,k,h)

def events(r):
    n=r.randint(2,5); at=r.randint(1,n); std="EventTarget"
    if std=="AbortSignal":
        a=tick(at,r.choice(["for (const l of ls) x.signal.removeEventListener('abort', l);","x.signal.addEventListener('abort', () => say('late'));","ls.length = 0;","ls.push(() => {});"]))
        use="const ls: (() => void)[] = []; x.signal.addEventListener('abort', () => { %s say('on'); }); for (let i = 0; i < %d; i++) { const t = mk(i); const l = (): void => { %s say(t); }; ls.push(l); x.signal.addEventListener('abort', l); } const both = AbortSignal.any([x.signal]); both.addEventListener('abort', () => { churn(); say('any'); }); x.abort(new Cell(mk(1))); say(x.signal.reason);"%(a,n,a)
        m,h=hold(r,"AbortController","new AbortController()",use); return m,(std,"plain",h)
    a=tick(at,r.choice(["for (const l of ls) x.removeEventListener('a', l);","x.addEventListener('a', () => say('late'));","ls.length = 0;","e.stopImmediatePropagation();","x.dispatchEvent(new Event('b'));","for (const l of ls) x.removeEventListener('a', l); ls.length = 0;"]))
    ev=r.choice(["new Event('a')","new CustomEvent('a', { detail: mk(4) })","new Ev(mk(5))"])
    use="const ls: ((e: Event) => void)[] = []; for (let i = 0; i < %d; i++) { const t = mk(i); const l = (e: Event): void => { %s kept.push(() => say(e.type)); say(t); }; ls.push(l); x.addEventListener('a', l%s); } say(x.dispatchEvent(%s)); say(x.dispatchEvent(%s));"%(n,a,r.choice(["",", { once: true }"]),ev,ev)
    d="class Ev extends Event { constructor(public t: string) { super('a'); } }\n"
    d2,ty,ctor,k=shape(r,"EventTarget",[],r.choice(["","held = mk(2);","override dispatchEvent(e: Event): boolean { churn(); const b = super.dispatchEvent(e); this.held = mk(6); return b; } held = mk(2);","override addEventListener(t: string, l: any, o?: any): void { churn(); super.addEventListener(t, l, o); }"]),kinds=("plain","sub","two"))
    m,h=hold(r,ty,"new %s()"%ctor,use); return d+d2+m,(std,k,h)

def jsons(r):
    n=r.randint(1,4)
    who=r.choice(["toJSON","getter","replacer","toString","valueOf","reviver"])
    acts=["this.a = [];","this.a = [mk(50)];","this.a.length = 0;","this.a.push(mk(51));","this.t = mk(52);","this.a = this.a.slice(1); this.t = mk(53);"]
    a=tick(r.randint(1,3),r.choice(acts)); base=r.choice(["","","class B0<T> { held: T[] = []; }\n"])
    ext="extends B0<string> " if base else ""
    fields="a: string[] = [%s]; t = mk(7); "%", ".join("mk(%d)"%i for i in range(n))
    if who=="toJSON": c="class X %s{ %stoJSON(): unknown { %s return { a: this.a, t: this.t }; } }"%(ext,fields,a); use="say(JSON.stringify([x, x, { x }]));"
    elif who=="getter": c="class X %s{ %sget g(): string[] { %s return this.a; } }"%(ext,fields,a); use=r.choice(["say(JSON.stringify(x)); say(x.g.length); say(x.g.length);","say(x.g.map((e) => { say(x.g.length); return e; }).length);","const { g } = x; say(x.g.length); say(g.join());","const o: any = x; say(o.g.length); say(o['g'].length); say(JSON.stringify(o));"])
    elif who=="replacer": c="class X %s{ %s swap(): void { %s } }"%(ext,fields,a); use="say(JSON.stringify(x, (k: string, v: JsonValue) => { x.swap(); return v; }));"
    elif who=="reviver": c="class X %s{ %s swap(): void { %s } }"%(ext,fields,a); use="say(JSON.stringify(JSON.parse(JSON.stringify(x), (k: string, v: any) => { x.swap(); if (typeof v === 'object') kept.push(() => say(JSON.stringify(v))); return v; })));"
    elif who=="toString": c="class X %s{ %soverride_ toString(): string { %s return this.a.join() + this.t; } }".replace("override_ ","")%(ext,fields,a); use=r.choice(["say(`${x}${x}`);","say([x, x, x].join());","say(String(x) + x);","say([[x], [x, x]].toString());","const m: Record<string, number> = {}; m[String(x)] = 1; say(Object.keys(m).join());","say(new Error(`${x}`).message);","const l: unknown[] = [x, x]; say(l.join('/'));"])
    else: c="class X %s{ %svalueOf(): number { %s return this.a.length; } }"%(ext,fields,a); use=r.choice(["const o: any = x; say(Number(o)); say(Number(o) + Number(o));","const l: any[] = [x, x]; say(l.map(Number).join());"])
    m,h=hold(r,"X","new X()",use); return base+c+"\n"+m,("own "+who,"sub" if base else "plain",h)

def texts(r):
    n=r.randint(1,4); a=tick(r.randint(1,3),r.choice(["o.t = mk(60);","o.parts.length = 0;","o.parts = [mk(61)];","o.t = '';"]))
    use=r.choice(["say(o.t.replace(/v{3}/g, (m) => { @A return m + o.parts.length; }));","say(o.t.replaceAll('vv', (m) => { @A return o.parts.join('') + m; }));","for (const m of o.t.matchAll(/v(v)/g)) { @A kept.push(() => say(m[1])); say(m.index); }","say(o.parts.map((p) => p.replace(/v/g, () => { @A return o.t.slice(0, 1); })).join());","say(o.t.split('').map((c) => { @A return c; }).length);","for (const c of o.t) { @A if (c === '0') say(o.t); }","say([...o.t].filter((c) => { @A return c === 'v'; }).length);","say(o.parts.concat(o.t).toSorted((p, q) => { @A return p < q ? -1 : 1; }).join());"]).replace("@A",a)
    return "class O { t = mk(1); parts: string[] = [%s]; }\n"%", ".join("mk(%d)"%i for i in range(n))+hold(r,"O","new O()",use.replace("o.","x."))[0],("String","plain","-")

def streams(r):
    n=r.randint(1,4); at=r.randint(1,3)
    k=r.choice(["pull","kept","cancel"]); el_=r.choice(["mk(%s)","mk(%s)"])
    if k=="pull": b="let src = [%s];\nconst s = new ReadableStream<string>({ pull(c) { %s const v = src.shift(); if (v === undefined) c.close(); else c.enqueue(v); } });\nfor await (const v of s) say(v);"%(", ".join("mk(%d)"%i for i in range(n)),tick(at,r.choice(["src = [];","src = [mk(80), mk(81)];","src.push(mk(82));"])))
    elif k=="kept": b="let ctl: ReadableStreamDefaultController<string> | null = null;\nconst s = new ReadableStream<string>({ start(c) { ctl = c; c.enqueue(mk(1)); } });\nconst rd = s.getReader();\nsay((await rd.read()).value);\nchurn();\nfor (let i = 0; i < %d; i++) ctl!.enqueue(mk(i));\nctl!.close();\nctl = null;\nchurn();\nwhile (true) { const v = await rd.read(); if (v.done) break; say(v.value); }"%n
    elif k=="transform": b="let hold: string[] = [];\nconst t = new TransformStream<string, string>({ transform(v, c) { hold.push(v); %s c.enqueue(v + hold.length); }, flush(c) { c.enqueue(hold.join()); hold = []; } });\nconst w = t.writable.getWriter();\nconst all = Array.fromAsync(t.readable);\nfor (let i = 0; i < %d; i++) await w.write(mk(i));\nawait w.close();\nsay((await all).join());"%(tick(at,"hold = [];"),n)
    elif k=="sink": b="let got: string[] = [];\nconst w = new WritableStream<string>({ write(v) { %s got.push(v); kept.push(() => say(v)); }, close() { say(got.join()); got = []; } });\nconst wr = w.getWriter();\nfor (let i = 0; i < %d; i++) await wr.write(mk(i));\nawait wr.close();"%(tick(at,"got = [mk(90)];"),n)
    else: b="let held: string[] = [mk(1)];\nconst s = new ReadableStream<string>({ pull(c) { c.enqueue(held[0] ?? 'none'); held = [mk(2)]; }, cancel(e) { kept.push(() => say(e)); held.length = 0; } });\nconst rd = s.getReader();\nsay((await rd.read()).value);\nawait rd.cancel(mk(3));\nsay(held.length);"
    return b,("stream",k,"-")

def iters(r):
    n=r.randint(2,6); at=r.randint(1,n); act=r.choice(["this.src = [];","this.src = [mk(40), mk(41)];","this.src.length = 0;","this.src.push(mk(42));"])
    d="class X%s implements Iterator<string> { src: string[] = [%s]; i = 0; next(): IteratorResult<string> { %s const v = this.src[this.i++]; return v === undefined ? { done: true, value: undefined } : { done: false, value: v }; } }\n"%("",", ".join("mk(%d)"%i for i in range(n)),tick(at,act))
    ty="X"
    if r.random()<.4: d+="class Y extends X { tag = mk(9); }\n"; ty="Y"
    use="const it = Iterator.from(x); "+r.choice(["say(it.map((e) => e + 1).toArray().length);","say([...it].join());","say(it.take(3).toArray().join());","say(it.flatMap((e) => [e, e]).toArray().length);","say(new Set(it).size);","say(Array.from(it).join());","say(it.filter((e) => { x.src = [mk(3)]; return e.length > 2; }).toArray().length);","for (const e of it) { say(e); if (steps === 2) x.src = []; }","const h = it.map((e) => { kept.push(() => say(e)); return e; }); say(h.next().value); say(h.next().done);","say(it.reduce((p, e) => { x.src.length = 1; return p + e.length; }, 0));"])
    m,h=hold(r,ty,"new %s()"%ty,use); return d+m,("Iterator","two" if ty=="Y" else "sub",h)

def proms(r):
    k=r.choice(["thenable","resolvers","then","all"]); 
    if k=="thenable": b="class X { t = mk(1); then(ok: (v: string) => void): void { kept.push(() => ok(mk(2))); const o = this.t; this.t = mk(3); ok(o); } }\nconst p: any = new X();\nsay(await p); say(await p);"
    elif k=="resolvers": b="let fs: ((v: string) => void)[] = [];\nconst ps = [1, 2, 3].map(() => { const r = Promise.withResolvers<string>(); fs.push(r.resolve); return r.promise.then((v) => { fs = []; churn(); return v; }); });\nfor (const f of fs) f(mk(4));\nsay((await Promise.all(ps)).join());"
    elif k=="then": b="let held = [mk(1), mk(2)];\nconst p = Promise.resolve(held).then((h) => { held = []; churn(); return h.map((e) => { h.length = 0; return e; }); });\nsay((await p).length); say(held.length);"
    else: b="class X { l = [mk(1), mk(2)]; *[Symbol.iterator](): Generator<Promise<string>> { for (const v of this.l) { %s yield Promise.resolve(v); } } }\nconst x = new X();\nsay((await Promise.all(x)).join()); say((await Promise.race(x)));"%tick(r.randint(1,3),r.choice(["this.l = [];","this.l = [mk(5)];"]))
    return b,("Promise",k,"-")


# Real classes whose own bodies call a method that a subclass overrides, or a comparison that the program gives: the override
# replaces what the object holds, or keeps what it was handed and uses it after std's body has returned.
def over(r):
    t=r.choice(["string","Cell","{ a: string }"]); s=lambda x: sayit(t,x); n=r.randint(2,6)
    own=r.choice(["this.held = [mk(30)];","this.held.length = 0;","this.held = []; churn();","this.held.push(mk(31));"])
    late=r.choice(["","const h = this.held; kept.push(() => say(h.join()));","kept.push(() => say(this.held.length));"])
    P=PEER
    def act(clear): 
        a=r.choice([clear,own,own+" "+clear,late+" "+own]); return "if (++steps === %d) { %s churn(); }"%(r.randint(1,3),a)
    k=r.choice(["btree","btree","pq","pq","sorted","deque","regexp","regexp","stream","set","map","date","bytes","response","event","iter"])
    F="held: string[] = [mk(1), mk(2)]; "; imp=""
    if k=="btree":
        imp='import { BTreeMap } from "velt/collections";\n'; std,targs="BTreeMap",["string",t]
        m=r.choice(["override first(): string | undefined { ACT const v = super.first(); return v; }","override last(): string | undefined { const v = super.last(); ACT return v; }","override entries(): [string, ELT][] { const v = super.entries(); ACT kept.push(() => say(v.length)); return v; }","override get(k: string): ELT | undefined { const v = super.get(k); ACT return v; }"]).replace("ACT",act("this.clear();"))
        use=r.choice(["say(x.floorKey('zz')); say(x.floorKey('a'));","say(x.ceilingKey('')); say(x.ceilingKey('zz'));","for (const [k, e] of x) { say(k + @S); }","x.forEach((e, k) => { @A say(k + @S); });","say(x.range('a', 'z').length); say([...x].length);","say(x.getMany(['k0', 'k1']).length); say(x.get('k0') !== undefined);"]).replace("@A",tick(r.randint(1,n),r.choice(["x.clear();","x.delete('k1');","for (let i = 0; i < 60; i++) x.set('m' + i, %s);"%el(t,"i")]))).replace("@S",s("e"))
        fill=" ".join("b.set('k%d', %s);"%(i,el(t,i)) for i in range(n)); new="new X()"
    elif k=="pq":
        imp='import { PriorityQueue } from "velt/collections";\n'
        a=tick(r.randint(1,2*n),r.choice(["x.clear();","x.push(%s);"%el(t,60),"x.pop();","x.clear(); x.push(%s);"%el(t,61)]))
        pd="let peer: any = null;\n" if "any" in P else "let peer: PriorityQueue<%s> | null = null;\n"%t; q=P if P!="x" else "peer!"; a=a.replace(P+".",q+"?." if False else q+".")
        cmp="(a: %s, b: %s): i64 => { if (peer !== null) { %s kept.push(() => say(%s)); } return %s < %s ? -1 : 1; }"%(t,t,a,s("a"),s("a"),s("b"))
        return imp+pd+"const x = new PriorityQueue<%s>(%s);\n%s\npeer = x;\nsay(x.toSortedArray().length);\nx.push(%s);\nconst p = x.pop(); say(p === undefined ? 'none' : %s);\nsay(x.toArray().length);"%(t,cmp," ".join("x.push(%s);"%el(t,i) for i in range(n)),el(t,20),s("p")),("PriorityQueue","plain","state")
    elif k in ("sorted","deque"):
        N="SortedMap" if k=="sorted" else "Deque"; imp='import { %s } from "velt/collections";\n'%N; std=N; targs=["string",t] if k=="sorted" else [t]; m=""
        a=tick(r.randint(1,n),r.choice(["x.clear();"]+(["x.delete('k1');","x.set('a', %s);"%el(t,40)] if k=="sorted" else ["x.popFront();","x.pushBack(%s);"%el(t,41),"x.pushFront(%s);"%el(t,42)])))
        use="x.forEach((e) => { %s say(%s); });"%(a,s("e")) ; new="new X()"
        fill=" ".join(("b.set('k%d', %s);"%(i,el(t,i))) if k=="sorted" else "b.pushBack(%s);"%el(t,i) for i in range(n))
    elif k=="regexp":
        m="override exec(s: string, from?: usize): RegExpMatch | null { %s const v = super.exec(s, from); kept.push(() => say(v === null ? 'none' : String(v[0]))); return v; }"%act("this.lastIndex = 0;")
        use=r.choice(["say(x.test(mk(1)));","say(mk(1).replace(x, 'w'));","say(mk(1).split(x).length);","say(x.matchAll(mk(2)).length);","say(mk(3).match(x) !== null);","say(x.replaceWith(mk(1), (m) => { x.held = []; churn(); return m[0] + '!'; }));","say(x.exec(mk(1)) !== null); say(String(x));"])
        d="class X extends RegExp { %sconstructor() { super('v{2}', '%s'); } %s }\n"%(F,r.choice(["","g"]),m)
        mm,h=hold(r,"X","new X()",use); return 'import { RegExpMatch } from "velt/text";\n'+d+mm,("RegExp","sub",h)
    elif k=="stream":
        m="rds: ReadableStreamDefaultReader<string>[] = []; override getReader(): ReadableStreamDefaultReader<string> { %s const v = super.getReader(); this.rds.push(v); return v; }"%act("this.held = [];")
        d="class X extends ReadableStream<string> { %s%s }\n"%(F,m); two=r.random()<.4
        if two: d+="class Y extends X { tag = mk(9); }\n"
        C="Y" if two else "X"
        return d+"let src = [mk(1), mk(2), mk(3)];\nconst x = new %s({ pull(c) { const v = src.shift(); if (v === undefined) c.close(); else { %s c.enqueue(v); } } });\n%s"%(C,"if (++steps === 2) { src = [mk(4)]; churn(); }",r.choice(["for await (const v of x) say(v);","say((await Array.fromAsync(x)).join());","say(await new Response(x.pipeThrough(new TextEncoderStream())).text());","const [a, b] = x.tee(); for await (const v of a) say(v); for await (const v of b) say(v);","for await (const v of x) { say(v); break; } say(x.locked);"])),("ReadableStream","two" if two else "sub","state")
    elif k in ("set","map"):
        std="Set" if k=="set" else "Map"; e=r.choice(["add","has"]) if k=="set" else r.choice(["set","get"])
        arg="v: string" if k=="set" else ("k: string, v: string" if e=="set" else "k: string"); pas=arg.replace(": string","")
        ret={"add":"this","set":"this","has":"boolean","get":"string | undefined"}[e]
        m="override %s(%s): %s { %s const o = super.%s(%s); return o; }"%(e,arg,ret,act("this.clear();"),e,pas)
        ps=", ".join("mk(%d)"%i if k=="set" else "['k%d', mk(%d)]"%(i,i) for i in range(n)); gs="string" if k=="set" else "string, string"
        d="class X extends %s<%s> { %s%s }\n"%(std,gs,F,m); C="X"
        if r.random()<.5: d+="class Y extends X { tag = mk(9); }\n"; C="Y"
        use=("say(x.union(new Set([mk(1)])).size); say(x.isSubsetOf(x)); say(new Set(x).size); say([...x].join());" if k=="set" else "say(new Map(x).size); say([...x.values()].join()); say(JSON.stringify([...x]));")
        mm,h=hold(r,C,"new %s([%s])"%(C,ps),use); return d+mm,(std+"!","two" if C=="Y" else "sub",h)
    elif k=="date":
        m=r.choice(["override toISOString(): string { ACT return super.toISOString() + this.held.join(); }","override toString(): string { ACT return this.held.join(); }","override valueOf(): number { ACT return this.held.length; }"]).replace("ACT",act("this.setTime(5);"))
        mm,h=hold(r,"X","new X(0)",r.choice(["say(JSON.stringify([x, x]));","say(`${x} ${x}`);","say(x.getTime()); say(x > new Date(1));","say(x.toJSON());","say(String(x)); say(x.toJSON());"])); return "class X extends Date { %s%s }\n"%(F,m)+mm,("Date","sub",h)
    elif k=="bytes":
        m="override join(s?: string): string { %s return super.join(s) + this.held.length; }"%act("this.fill(0);")
        mm,h=hold(r,"X","new X([3, 1, 2])","say(String(x)); say(`${x}`); say(x.toString()); say(x.map((b) => { x.held = []; churn(); return b + 1; }).length);"); return "class X extends Uint8Array { %s%s }\n"%(F,m)+mm,("Uint8Array","sub",h)
    elif k=="response":
        m="override async text(): Promise<string> { %s const v = await super.text(); kept.push(() => say(v)); return v; }"%act("this.held = [];")
        return "class X extends Response { %s%s }\nconst x = new X('{\"a\":\"' + mk(1) + '\"}');\nsay(JSON.stringify(await x.json())); say(x.held.length);"%(F,m),("Response","sub","state")
    elif k=="event":
        m="override stopPropagation(): void { %s super.stopPropagation(); }"%act("this.held = [];")
        return "class X extends Event { %s%s }\nconst t = new EventTarget();\nconst x = new X('a');\nt.addEventListener('a', (e) => { e.stopImmediatePropagation(); kept.push(() => say(e.type)); });\nt.addEventListener('a', () => say('no'));\nsay(t.dispatchEvent(x)); say(x.held.length);"%(F,m),("Event","sub","state")
    else:
        d="class X<T> implements Iterable<T>, Iterator<T> { %ssrc: T[]; i = 0; constructor(src: T[]) { this.src = src; } [Symbol.iterator](): Iterator<T> { return this; } next(): IteratorResult<T> { %s const v = this.src.at(this.i++); return v === undefined ? { done: true, value: undefined } : { done: false, value: v }; } }\n"%(F,act(r.choice(["this.src = [];","this.src.length = 0;","this.src = this.src.slice(0, 1);"])))
        use=r.choice(["say([...x].length);","say(new Set(x).size);","say(Array.from(x).length);","for (const e of x) say(%s);"%s("e"),"say(Array.from(x, (e) => { churn(); return %s; }).join());"%s("e"),"const q: string[] = []; for (const e of x) { q.push(%s); if (q.length === 2) x.src = []; } say(q.join());"%s("e")])
        mm,h=hold(r,"X<%s>"%t,"new X<%s>([%s])"%(t,", ".join(el(t,i) for i in range(n))),use); return d+mm,("Iterable","generic",h)
    d,ty,ctor,kk=shape(r,std,targs,(F+m) if m else r.choice(["",F]),kinds=("plain","sub","generic","two") if not m else ("sub","generic","two"))
    if "ELT" in d: d=d.replace("ELT","T" if kk=="generic" else t)
    d+="function build(): %s { const b = new %s(); %s return b; }\n"%(ty,ctor,fill)
    mm,h=hold(r,ty,"build()",use); return imp+d+mm,(std,kk,h)

KINDS=[(arr,22),(setm,34),(pairs,12),(events,12),(jsons,14),(texts,6),(streams,8),(iters,2),(proms,3),(over,60)]
def program(r):
    global PEER,DSP
    DSP=r.random()<.25
    PEER=r.choice(['x','peer!','peer!','(peer as any)','(peer as any)'])
    f=r.choices([k for k,_ in KINDS],[w for _,w in KINDS])[0]; body,what=f(r)
    im="".join(l+"\n" for l in body.split("\n") if l.startswith("import ")); body="\n".join(l for l in body.split("\n") if not l.startswith("import "))
    return im+PRE+"spare = new Held(mk(99));\n"+body+"\nchurn();\nfor (const k of kept.slice()) k();\nconsole.log(steps, log.length, log.join('|'));\n",what
if __name__=="__main__":
    seed,n,d=int(sys.argv[1]),int(sys.argv[2]),Path(sys.argv[3]); d.mkdir(parents=True,exist_ok=True)
    seen=set(); i=0; r=random.Random(seed)
    while i<n:
        t,w=program(r)
        if t in seen: continue
        seen.add(t); (d/("p%05d"%i)).mkdir(exist_ok=True); (d/("p%05d"%i)/"main.velt").write_text("// %s\n"%" ".join(w)+t); i+=1
    print("seed",seed,"programs",n)
