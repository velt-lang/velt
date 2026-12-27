# gen3.py <seed> <n>: rows of a module constant, taken apart in loops and parameters, then read again
import random,sys
seed,n=int(sys.argv[1]),int(sys.argv[2]); R=random.Random(seed)
def prog(f):
    ro='readonly ' if R.random()<.6 else ''
    H=f'''type A = {{ {ro}name: string; {ro}first: (t: string) => string; {ro}texts: boolean }};
const S = "style.";
const lines: string[] = [];
function say(s: string): void {{ lines.push(`[${{s}}]`); }}
function word(i: number): string {{ return ["al", "be", "ga"][i % 3]! + "pha" + i.toString(); }}
const later: (() => void)[] = [];
function run(f: () => void): void {{ f(); }}
async function wait(s: string): Promise<string> {{ await Promise.resolve(); return s; }}
class Box {{ s = ""; keep: string[] = []; #do(f: () => string | null): void {{ const x = f(); say(x ?? "null"); }} add({{ name, first }}: A): void {{ const [field, key] = [`${{S}}${{name}}`, `k ${{S}}${{name}}`]; say(key); this.#do(() => (field === "" ? null : name + first("t") + key)); }} }}
const box = new Box();
'''
    out=[H]; calls=[]
    for i in range(10):
        asy=R.random()<.4
        lit=R.random()<.6
        arr=f'const ROWS{i}: A[] = [{{ name: "back{i}", first: (t) => (t === "" ? "g" : `${{t}}.s`), texts: true }}, {{ name: {"word(%d)"%i if not lit else chr(34)+"pad"+str(i)+chr(34)}, first: () => "8", texts: false }}, {{ name: "rad{i}", first: (t) => t + "r", texts: true }}];'
        out.append(arr); b=[]
        for j in range(R.randrange(2,5)):
            src=R.choice([f'ROWS{i}',f'ROWS{i}.filter((a) => a.texts)',f'ROWS{i}.slice()',f'[...ROWS{i}]',f'all',f'rows()'])
            pat=R.choice(['{ name, first }','{ name, first }','{ name }','{ first, name }','{ name, first, texts }','{ name, ...rest }'])
            hf='first' in pat; 
            bs=[]
            for q in range(R.randrange(1,4)):
                ch=['say(name);','say(`${S}${name}`);','const z%d%d = name; say(z%d%d);'%(j,q,j,q),'later.push(() => { say(name); });','run(() => { say(name); });','names.push(name);','box.s = name;','box.keep.push(name);','if (name === "x") { continue; }','const [a%d%d, b%d%d] = [`${S}${name}`, `m ${name}`]; say(a%d%d + b%d%d);'%((j,q)*4),'const o%d%d = { name, k: 1 }; say(o%d%d.name);'%((j,q)*2),'say([name, "q"].join());','m.set(name, name + "v");']
                if hf: ch+=['say(name + first("u"));','box.add({ name, first, texts: true });','run(() => { say(first(name)); });']
                if asy: ch+=['say(await wait(name));','await Promise.resolve(); say(name);','const p%d%d = (async () => { await Promise.resolve(); return name; })(); say(await p%d%d);'%((j,q)*2)]
                bs.append(R.choice(ch))
            loop=R.choice([f'for (const {pat} of {src}) {{ {" ".join(bs)} }}']*4+[f'for (const row of {src}) {{ const {pat} = row; {" ".join(bs)} }}',f'for (let q = 0; q < all.length; q++) {{ const {pat} = all[q]!; {" ".join(bs)} }}'])
            if not asy and R.random()<.2 and 'continue' not in loop: loop=f'{src}.forEach(({pat}) => {{ {" ".join(bs)} }});'
            b.append(loop)
        b.append(f'for (const a of all) box.add(a); for (const a of all) {{ box.add(a); say(a.name); }} say(ROWS{i}.map((r) => r.name + r.first("")).join()); say(names.join()); for (const [k, v] of m) say(k + v);')
        out.append(f'{"async " if asy else ""}function u{i}(): {"Promise<void>" if asy else "void"} {{ const all = ROWS{i}; const rows = () => ROWS{i}; const names: string[] = []; const m = new Map<string, string>(); {" ".join(b)} }}')
        calls.append(f'{"await " if asy else ""}u{i}();')
    return '\n'.join(out)+'\n'+'\n'.join(calls)+'\n'+'\n'.join(calls)+'\nfor (const f of later) f();\nsay(box.s + box.keep.join());\nconsole.log(lines.join("\\n"));\n'
for f in range(n): open(f'g/{seed}_{f}.velt','w').write(prog(f))
