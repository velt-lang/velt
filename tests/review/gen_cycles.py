import random,sys
def prog(seed,threads):
    r=random.Random(seed); o=[]
    wmap=r.random()<.5; wrec=r.random()<.4; tup=r.random()<.4; anyf=r.random()<.3; uni=r.random()<.4; fn=r.random()<.35; opt=r.random()<.5; cls=r.random()<.2; iface=r.random()<.5
    o.append('import { cycles } from "velt/mem";')
    af=['id: number','name: string','next: A | null','kids: A[]','b: B | null']
    if opt: af.append('o?: A')
    if tup: af.append('pair: [A | null, number]')
    if anyf: af.append('x: any')
    if uni: af.append('u: Leaf | Inner')
    if fn: af.append('f: () => number')
    if cls: af.append('c: C | null')
    bf=['items: A[]','grid: A[][]','tag: string']
    if wmap: bf.append('m: Map<string, A>')
    if wrec: bf.append('rec: Record<string, A>')
    o.append(('interface A { %s }' if iface else 'type A = { %s };')%'; '.join(af))
    o.append('type B = { %s };'%'; '.join(bf))
    if uni: o.append('type Leaf = { kind: "leaf"; v: number };\ntype Inner = { kind: "inner"; to: A };')
    if cls: o.append('class C { n = 1; own: A[]; constructor(own: A[]) { this.own = own; } }')
    lit='id, name: "node " + id, next: null, kids: [], b: null'
    if tup: lit+=', pair: [null, id]'
    if anyf: lit+=', x: null'
    if uni: lit+=', u: { kind: "leaf", v: id }'
    if fn: lit+=', f: () => id'
    if cls: lit+=', c: null'
    o.append('function mk(id: number): A { return { %s }; }'%lit)
    blit='items: [], grid: [], tag: "b" + t'
    if wmap: blit+=', m: new Map()'
    if wrec: blit+=', rec: {}'
    o.append('function mb(t: number): B { return { %s }; }'%blit)
    ops=['a.next = b;','b.next = a;','a.kids.push(b);','a.kids.push(a, b);','a.kids = [b, ...a.kids.slice(0, 3)];','if (a.kids.length > 2) a.kids.splice(0, 2);','a.kids = b.kids;','a.next = a;',
     'a.b = mb(k); a.b.items.push(a);','if (a.b) { a.b.grid.push(a.kids, [b]); }','if (b.b) b.b.items = a.kids;','a.b = b.b;','const t = a.kids.pop(); if (t) b.next = t;','a.kids.sort((p, q) => p.id - q.id);','const c: A = { ...a }; c.next = c; b.kids.push(c);',
     'const { next, ...rest } = a; if (next) next.kids = rest.kids;','a.kids = a.kids.filter((q) => q.id % 2 === 0); a.kids.push(a);','a.kids = a.kids.map((q) => q.next ?? q);','[a.next, b.next] = [b.next, a.next];','const x = a.next; a.next = null; if (x) x.next = b;','a.kids.length = Math.min(a.kids.length, 1);',
     'Object.assign(a, { next: b });','a.kids.reverse(); a.kids.unshift(b);','pool[k % pool.length] = mk(k);','pool[k % pool.length] = a.next ?? b;','cycles.collect();','for (const q of [...a.kids]) q.next = a;','a.kids = a.kids.concat(b.kids).slice(0, 5);','let q = a.next; let n = 0; while (q && n < 4) { s += q.id; q = q.next; n++; }','const h = () => { a.next = b; return b.id; }; s += h();','a.next ??= b;','s += a.kids.reduce((z, q) => z + q.id, 0);']
    if opt: ops+=['a.o = b;','a.o = undefined;','a.o = a; b.o = a.o;','delete a.o;']
    if tup: ops+=['a.pair[0] = b;','a.pair = [a, k];','const [p0, p1] = a.pair; if (p0) p0.next = a; s += p1;']
    if anyf: ops+=['a.x = b;','a.x = [a, b];','a.x = { a: a };','a.x = null;','const y: any = a; y.next = b;']
    if uni: ops+=['a.u = { kind: "inner", to: b };','if (a.u.kind === "inner") a.u.to = a;','a.u = b.u;','if (a.u.kind === "inner") s += a.u.to.id; else s += a.u.v;']
    if fn: ops+=['a.f = () => b.id;','a.f = () => { a.next = b; return a.id; };','s += a.f();']
    if cls: ops+=['a.c = new C(a.kids);','if (a.c) a.c.own.push(b);','b.c = a.c;']
    if wmap: ops+=['if (a.b) a.b.m.set("k" + k % 3, a);','if (b.b) { const v = b.b.m.get("k1"); if (v) v.next = a; }','if (a.b) a.b.m.delete("k0");']
    if wrec: ops+=['if (a.b) a.b.rec["r" + k % 3] = b;','if (b.b) { const v = b.b.rec["r1"]; if (v) v.next = a; }']
    n=r.randint(4,12)
    for i in range(n):
        body=' '.join('{ %s }'%x for x in r.choices(ops,k=r.randint(1,4)))
        o.append('function op%d(pool: A[], a: A, b: A, k: number): number { let s = 0; %s return s; }'%(i,body))
    o.append('''function sum(pool: A[]): string { const seen = new Set<A>(); const todo = [...pool]; let s = 0; let e = 0;
  while (todo.length > 0 && seen.size < 60) { const q = todo.shift()!; if (seen.has(q)) { e++; continue; } seen.add(q); s = (s * 31 + q.id + q.name.length) % 1000003; if (q.next) todo.push(q.next); for (const c of q.kids.slice(0, 8)) todo.push(c); if (q.b) { for (const c of q.b.items.slice(0, 8)) todo.push(c); s += q.b.tag.length + q.b.grid.length; } }
  return seen.size + ":" + e + ":" + s; }''')
    o.append('function step(pool: A[], k: number): number { const a = pool[(k * 7) %% pool.length]; const b = pool[(k * 3 + 1) %% pool.length]; for (const q of pool) if (q.kids.length > 12) q.kids = q.kids.slice(0, 3);\n switch (k %% %d) {'%n)
    for i in range(n): o.append('  case %d: return op%d(pool, a, b, k);'%(i,i))
    o.append(' } return 0; }')
    N=r.choice([300,900])
    o.append('function run(seed: number): string { const pool: A[] = []; for (let i = 0; i < 6; i++) pool.push(mk(i + seed)); let s = 0; for (let k = 0; k < %d; k++) { s = (s + step(pool, k * (1 + seed %% 5) + seed)) %% 1000003; if (k %% 97 === 0) { const z = sum(pool); s += z.length; } } return s + " " + sum(pool); }'%N)
    if not threads:
        o.append('function main() { for (let i = 0; i < 3; i++) console.log(run(i)); }\nmain();')
    else:
        send='' if (fn or anyf or cls) else 'S'
        o.append('''async function task(m: shared<Mutex<A[]>>, l: shared<Mutex<B>>, k: number): Promise<string> { let bad = 0; const own: A[] = [mk(1), mk(2), mk(3)];
  for (let i = 0; i < 250; i++) { step(own, i + k); m.with((d) => { if (d.length < 4) d.push(mk(i)); d.push(mk(i)); step(d, i * 5 + k); if (d.length > 9) d.splice(0, 5); });
    l.with((d) => { const a = mk(i); a.next = a; a.kids.push(a); d.items.push(a); if (d.items.length > 6) d.items = d.items.slice(3); d.grid.push(d.items); if (d.grid.length > 4) d.grid = []; for (const q of d.items) if (q.next !== q || q.kids[0] !== q) bad++; });
    if (i % 5 === 0) cycles.collect(); if (i % 11 === 0) await Promise.resolve(); }
  return bad + " " + run(k); }''')
        o.append('async function main() { const m = shared(new Mutex<A[]>([])); const l = shared(new Mutex<B>(mb(1))); const ts: Promise<string>[] = []; for (let k = 0; k < 8; k++) ts.push(spawn(task(m, l, k %% 3))); for (const t of ts) console.log(await t); }\nawait main();'.replace('%%','%'))
    return '\n'.join(o)+'\n'
a,b,t=int(sys.argv[1]),int(sys.argv[2]),sys.argv[3]=='t'
for i in range(a,b): open('g%s%d.velt'%('t' if t else 's',i),'w').write(prog(i,t))
