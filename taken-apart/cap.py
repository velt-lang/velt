#!/usr/bin/env python3
"""cap.py <dir> <n> <seed>: an object's part is read, a callback that holds the object changes it, it is read again"""
import sys,random,os,itertools
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
ST={ # field declaration, change (o: the object), read
 'num':('n: number = 1;','{o}.n += 1;','{o}.n'),
 'arrnew':('n: Row[] = [row("a", 1)];','{o}.n = [...{o}.n, row("b", {o}.n.length)];','{o}.n.map((r) => r.name).join()'),
 'arrpush':('n: Row[] = [row("a", 1)];','{o}.n.push(row("b", {o}.n.length));','{o}.n.length'),
 'arrdestr':('n: Row[] = []; t: string = "t";','[{o}.t, {o}.n] = [{o}.t + "x", [...{o}.n, row("c", 2)]];','{o}.t + {o}.n.length'),
 'str':('n: string = "s";','{o}.n = {o}.n + "tail of a longer text than fits";','{o}.n.length'),
 'map':('n: Map<string, Row> = new Map<string, Row>();','{o}.n.set("k" + {o}.n.size, row("m", {o}.n.size));','[...{o}.n.keys()].join()'),
 'obj':('n: Row = row("a", 1);','{o}.n = row({o}.n.name + "z", {o}.n.size + 1);','{o}.n.name + {o}.n.size'),
 'objf':('n: { r: Row } = { r: row("a", 1) };','{o}.n.r = row({o}.n.r.name + "z", {o}.n.r.size + 1);','{o}.n.r.name'),
 'opt':('n: Row | null = null;','{o}.n ??= row("q", 4);','({o}.n?.name ?? "none")'),
 'any':('n: any[] = [];','{o}.n.push({o}.n.length % 2 == 0 ? new Named("x") : 3);','{o}.n.map((v) => v instanceof Named ? v.name : v).join()'),
}
USE={ # members of the class, how it is run. R: the read of this, C: the change through `self`
 'param':'  run(go: () => void): string { const a = {R}; go(); const b = {R}; return a + "/" + b; }\n  go(): string { return this.run(() => { {C} }); }\n',
 'last':'  run(go: (last: boolean) => boolean): string { let s = ""; for (const last of [false, true]) { s += {R} + ";"; if (go(last)) break; } return s + {R}; }\n  go(): string { let step: Step | null = null; return this.run((last) => { step ??= { show: () => { {C} } }; if (!last) return false; step.show(); return true; }); }\n',
 'step':'  run(step: Step): string { const a = {R}; step.show(); step.show(); return a + "/" + {R}; }\n  go(): string { return this.run({ show: () => { {C} } }); }\n',
 'held':'  steps: Step[] = [];\n  run(): string { const a = {R}; for (const s of this.steps) s.show(); return a + "/" + {R}; }\n  go(): string { this.steps.push({ show: () => { {C} } }); return this.run(); }\n',
 'loop':'  run(go: () => void): string { let s = ""; for (let i = 0; i < 3; i++) { s += {R} + ";"; go(); } return s + {R}; }\n  go(): string { return this.run(() => { {C} }); }\n',
 'mapped':'  run(go: () => void): string { return [1, 2, 3].map((k) => { const a = {R}; go(); return k + ":" + a + "," + {R}; }).join(" "); }\n  go(): string { return this.run(() => { {C} }); }\n',
 'getter':'  get now(): string { return "" + {R}; }\n  run(go: () => void): string { const { now } = this; go(); return now + "/" + this.now; }\n  go(): string { return this.run(() => { {C} }); }\n',
 'method':'  change(): void { {C} }\n  run(go: () => void): string { const a = {R}; go(); return a + "/" + {R}; }\n  go(): string { return this.run(() => this.change()); }\n',
}
FREE={
 'free':'function run(b: Box, go: () => void): string { const a = {R}; {X} go(); return a + "/" + {R}; }\nfunction go(b: Box): string { return run(b, () => { {C} }); }\n',
 'freeloop':'function run(b: Box, go: () => void): string { let s = ""; for (let i = 0; i < 3; i++) { s += {R} + ";"; {X} go(); } return s + {R}; }\nfunction go(b: Box): string { return run(b, () => { {C} }); }\n',
 'freestep':'function run(b: Box, step: Step): string { const a = {R}; {X} step.show(); return a + "/" + {R}; }\nfunction go(b: Box): string { return run(b, { show: () => { {C} } }); }\n',
}
HEAD='''type Row = { readonly name: string; readonly size: number };
type Step = { show: () => void };
function row(name: string, size: number): Row { return { name, size }; }
class Named { constructor(readonly name: string) {} }
'''
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
L=[(s,u,x,c) for s in ST for u in list(USE)+list(FREE) for x in('','w') for c in(1,3)]
random.shuffle(L)
for k,(s,u,x,c) in enumerate(L[:n]):
    d,ch,rd=ST[s]
    if u in USE:
        extra='  hits: number = 0;\n'
        body=USE[u]
        if x: body=body.replace('go(); ','this.hits += 1; go(); ',1)
        body=body.replace('{C}',ch.replace('{o}','this')).replace('{R}',rd.replace('{o}','this'))
        t=HEAD+'class Box {\n  '+d+'\n'+extra+body+'}\n'+'const b = new Box();\n'+'console.log(b.go());\n'*c+'console.log(b.hits);\n'
    else:
        X='b.hits += 1;' if x else ''
        body=FREE[u].replace('{X}',X).replace('{C}',ch.replace('{o}','b')).replace('{R}',rd.replace('{o}','b'))
        t=HEAD+'class Box {\n  '+d+'\n  hits: number = 0;\n}\n'+body+'const box = new Box();\n'+'console.log(go(box));\n'*c+'console.log(box.hits);\n'
    f=f'{out}/c{k:04d}'
    for e in('velt','mts'): open(f+'.'+e,'w').write(t)
    ix.write(f'c{k:04d} {s} {u} {x or "-"} {c}\n')
print(min(n,len(L)))
