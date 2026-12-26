import random,sys
VAL={'number':['1','2.5','-3','40'],'string':['"s"','"long text for the heap, really"','""'],'boolean':['true','false'],'number[]':['[1, 2]','[]'],'{ k: number }':['{ k: 7 }','{ k: 8 }'],'string | null':['null','"n"'],'Date':['new Date(0)']}
def prog(seed):
    r=random.Random(seed); o=[]
    names=['a','b','c','d','e','f','g','h']; r.shuffle(names)
    pf=[]; 
    for n in names[:r.randint(1,4)]: pf.append((n,r.choice(list(VAL)),r.choice(['','','private ','protected ','readonly ','#','opt'])))
    if not any(m in('','readonly ') for _,_,m in pf): pf.append(('y','number',''))
    def field(n,t,m):
        v=r.choice(VAL[t])
        if m=='#': return f'  #{n}: {t} = {v};\n  peek{n}(): {t} {{ return this.#{n}; }}'
        if m=='opt': return f'  {n}?: {t}'+(f' = {v}' if r.random()<.5 else '')+';'
        return f'  {m}{n}: {t} = {v};'
    use=[f'    if (this.{n} === undefined) throw new Error("no");' for n,t,m in pf if m=='private ']
    o.append('class P {\n'+'\n'.join(field(*f) for f in pf)+'\n  m(): number {\n'+'\n'.join(use)+'\n    return 1; }\n  get acc(): number { return 5; }\n  static st = 3;\n}')
    subs=['P']
    used=[f[0] for f in pf]
    for s in ['Q','R','S'][:r.randint(1,3)]:
        base=r.choice(subs)
        fs=[(n,r.choice(list(VAL)),r.choice(['','','private ','protected ','#','opt'])) for n in [s.lower()+x for x in ('x','y','z')][:r.randint(0,3)]]
        ov=[f for f in pf if f[2]=='' ]
        body=[field(*f) for f in fs]
        if ov and r.random()<.4: n,t,m=r.choice(ov); body.append(f'  override {n}: {t} = {r.choice(VAL[t])};')
        if r.random()<.3: body.append(f'  fn{s} = (): number => 4;')
        u=[f'    if (this.{n} === undefined) return 0;' for n,t,m in fs if m=='private ']
        o.append(f'class {s} extends {base} {{\n'+'\n'.join(body)+f'\n  own{s}(): number {{\n'+'\n'.join(u)+'\n    return 2; }\n}')
        subs.append(s); used+= [f[0] for f in fs if f[2]!='#']
    pub=[(n,t) for n,t,m in pf if m in('','readonly ')]
    w=[(n,t) for n,t,m in pf if m=='']
    o.append('function pick(i: number): P { switch (i %% %d) { %s } return new P(); }'%(len(subs),' '.join(f'case {i}: return new {s}();' for i,s in enumerate(subs))))
    shows=['console.log(c);','console.log(JSON.stringify(c));','console.log(Object.keys(c).join());','for (const k in c) console.log(k);','const an: any = c; console.log(an.%s);'%r.choice(used),'console.log("%s" in c);'%r.choice(used),'console.log([c]);','console.log(Object.entries(c).length);','console.log({ ...c });','console.log(`${JSON.stringify({ in: c })}`);','console.log(Object.keys({ z: 1, ...c }).join());','const { %s: gone, ...left } = c; console.log(left);'%pub[0][0],'const n2: any = { ...c, extra: 1 }; console.log(n2);','console.log(JSON.parse(JSON.stringify(c)));']
    edits=['',''] + ([f'c.{n} = {r.choice(VAL[t])};' for n,t in w]) + ['const q: any = c; delete q.%s;'%r.choice(used), 'const q: any = c; q.%s = null as any;'%r.choice(used) if False else '']
    for i in range(r.randint(2,5)):
        lead=r.choice(['','','zz: 1, ']); 
        way=r.choice([f'const c = {{ {lead}...p }};',f'const c = {{ ...p, {w[0][0]}: {r.choice(VAL[w[0][1]])} }};' if w else 'const c = { ...p };','const c = Object.assign({}, p);',f'const {{ {pub[0][0]}: first, ...c }} = p; console.log(first);','const mk = () => ({ ...p }); const c = mk();','const list = [p, pick(i + 1)].map((v) => ({ ...v })); const c = list[1];','const c = i % 2 === 0 ? { ...p } : { ...pick(i + 2) };','let c = { ...p }; c = { ...pick(i + 1) };','const h = { v: { ...p } }; const c = h.v;','const c = { ...{ ...p } };'])
        e=r.choice(edits)
        o.append(f'function t{i}(p: P, i: number): void {{ {way} {e} {r.choice(shows)} {{ {r.choice(shows)} }} p.m(); }}')
        o.append(f'for (let i = 0; i < {len(subs)+1}; i++) t{i}(pick(i), i);')
    if r.random()<.4:
        o.append('async function later(p: P): Promise<void> { const c = { ...p }; await Promise.resolve(); console.log(c); }\nawait later(pick(1));')
    if r.random()<.3:
        o.append('class Holder { copy = { ...pick(1) }; static s = { ...pick(1) }; }\nconsole.log(new Holder().copy, Holder.s);')
    return '\n'.join(o)+'\n'
for i in range(int(sys.argv[1]),int(sys.argv[2])): open(f'p{i}.velt','w').write(prog(i))
