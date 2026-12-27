# gen.py <seed> <n> : programs of an object captured by closures and changed afterwards
import random,sys,os
seed,n=int(sys.argv[1]),int(sys.argv[2]); R=random.Random(seed); D='/home/user/r7718/g'
HEAD='import { installOnWorkers } from "velt/task";\nclass B { id = 1; xs: number[] = []; tag = "a"; }\nfunction wr(x: B): void { x.id = 5; x.xs.push(7); }\nfunction wrl(x: { id: number; xs: number[]; tag: string }): void { x.id = 5; x.xs.push(7); }\nfunction call(f: () => number): number { return f(); }\nclass H { f: () => number = () => 0; }\n'
def prog():
    k=R.choice(['class','lit','null','held','param','elem'])
    decl={'class':'const b = new B();','lit':'const b: { id: number; xs: number[]; tag: string } = { id: 1, xs: [], tag: "a" };','null':'let b: B | null = new B();','held':'const h = { b: new B() };','param':'','elem':'const all = [new B(), new B()];'}[k]
    b={'class':'b','lit':'b','null':'b!','held':'h.b','param':'b','elem':'all[0]'}[k]
    r=R.choice([f'{b}.id',f'{b}.xs.length',f'{b}.id + {b}.xs.length * 10',f'({b}.id > 3 ? 1 : 0)'])
    w=R.choice([f'{b}.id = 5;',f'{b}.id += 4;',f'{b}.xs.push(1);',f'{b}.xs = [1, 2];',('wrl(' if k=='lit' else 'wr(')+f'{b});',f'{{ const c = {b}; c.id = 6; }}',f'(() => {{ {b}.id = 8; }})();',f'if ({b}.tag == "a") {{ {b}.id = 5; }}',f'for (let i = 0; i < 2; i++) {{ {b}.id++; }}',f'{b}.id = 5; {b}.id = 1; {b}.xs.push(3);',f'({{ id: {b}.id }} = {{ id: 5 }});',f'try {{ {b}.id = 7; throw new Error("x"); }} catch {{ }}']+(['b = new B(); b!.id = 9;'] if k=='null' else ['h.b = new B(); h.b.id = 9;'] if k=='held' else ['all[0] = new B(); all[0].id = 9;'] if k=='elem' else []))
    fk=R.choice(['direct','nested','factory','obj','arr','field','gen','map','param','deep','cond','block'])
    f={'direct':f'const f = () => {r};','nested':f'const g = () => {r};\n  const f = () => g();','factory':f'const mk = (): (() => number) => () => {r};\n  const f = mk();','obj':f'const o = {{ f: () => {r}, z: () => 1 }};\n  const f = () => o.f();','arr':f'const l: (() => number)[] = [() => 0, () => {r}];\n  const f = () => l[1]();','field':f'const hh = new H();\n  hh.f = () => {r};\n  const f = () => hh.f();','gen':f'const f = () => {{ let s = 0; for (const x of (function* () {{ yield {r}; }})()) s += x; return s; }};','map':f'const mm = new Map<string, () => number>([["a", () => {r}]]);\n  const f = () => mm.get("a")!();','param':f'const g = () => {r};\n  const f = () => call(g);','deep':f'const f = () => {{ const i = () => {{ const j = () => {r}; return j(); }}; return i(); }};','cond':f'const g = () => {r};\n  const f = () => {b}.tag == "a" ? g() : -1;','block':f'let f: () => number = () => 0;\n  {{ const q = () => {r}; f = q; }}'}[fk]
    uses={
     'sync':f'{f}\n  {w}\n  console.log(f());',
     'twice':f'{f}\n  console.log(f());\n  {w}\n  console.log(f());\n  {w}\n  console.log(f());',
     'spawn':f'{f}\n  const t = spawn(async () => {{ await sleep(5); return f(); }});\n  {w}\n  console.log(await t);',
     'spawnmaybe':f'{f}\n  const yes = Date.now() > 5;\n  const t = spawn(async () => {{ await sleep(5); return yes ? f() : 0; }});\n  {w}\n  console.log(await t);',
     'async':f'{f}\n  const t = (async () => {{ await sleep(2); return f(); }})();\n  {w}\n  console.log(await t);',
     'install':f'{f}\n  const inst = installOnWorkers(f);\n  {w}\n  console.log(await inst.spawnOn(1, async (g2) => g2()));',
     'installobj':f'{f}\n  const inst = installOnWorkers({{ run: f, other: () => 3 }});\n  {w}\n  console.log(await inst.spawnOn(1, async (o2) => o2.{R.choice(["run","run","other"])}()));',
     'installused':f'{f}\n  const inst = installOnWorkers(f);\n  console.log(await inst.spawnOn(0, async (g2) => g2()));\n  {w}\n  console.log(f());',
     'before':f'{f}\n  {w}\n  const inst = installOnWorkers(f);\n  console.log(await inst.spawnOn(1, async (g2) => g2()));',
     'beforespawn':f'{f}\n  {w}\n  const t = spawn(async () => f());\n  console.log(await t);',
     'timer':f'{f}\n  setTimeout(() => {{ console.log(f()); }}, 1);\n  {w}\n  await sleep(5);',
     'self':f'{f}\n  let run: () => number = () => 0;\n  run = () => {{ run = () => 99; {w} return f(); }};\n  console.log(run(), run(), f());',
     'loop':f'const fs: (() => number)[] = [];\n  for (let i = 0; i < 3; i++) {{\n  {decl if k!="param" else ""}\n  {f}\n  fs.push(f);\n  {w}\n  }}\n  console.log(fs.map((x) => x()).join());',
     'both':f'{f}\n  const ch = () => {{ {w} return {r}; }};\n  console.log(f(), ch(), f());\n  {w}\n  console.log(f(), {r});',
    }
    u=R.choice(list(uses)); body=uses[u]
    if u=='loop' and k!='param': decl=''
    if k=='param': return f'// {k} {fk} {u}\n'+HEAD+f'async function main(b: B): Promise<void> {{\n  {body}\n}}\nawait main(new B());\n'
    return f'// {k} {fk} {u}\n'+HEAD+f'async function main(): Promise<void> {{\n  {decl}\n  {body}\n}}\nawait main();\n'
for i in range(n): open(f'{D}/s{seed}_{i}.velt','w').write(prog())
