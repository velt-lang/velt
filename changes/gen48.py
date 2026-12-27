# Programs whose closures capture values of many types and call the same functions with them.
import random, sys, os
out, n, seed0 = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
os.makedirs(out, exist_ok=True)
def prog(rng):
    plain = rng.random() < .6
    nc = rng.randint(3, 6); nf = rng.randint(4, 9)
    L = ["class Leaf { n = 0; tag = \"t\"; }", "class Other { m = 1; list: number[] = [1]; }",
         "class State { id = 0; names: string[] = [\"a\"]; leaf = new Leaf(); }",
         "const logs: State[] = [new State()];",
         "function logOf(s: State): State { return logs[s.id]; }"]
    kinds = []
    for i in range(nc):
        k = rng.randint(0, 6)
        ext = f" extends C{rng.randrange(i)}" if i and rng.random() < .3 else ""
        body = ["s = new State();", f"v{i} = {i};"]
        if ext: body = [f"v{i} = {i};"]
        extra = ["leaf%d = new Leaf();", "o%d = new Other();", "any%d: any = new Leaf();", "f%d: () => number = () => 1;",
                 "m%d: Map<string, Leaf> = new Map();", "u%d: Leaf | Other = new Leaf();", "q%d?: Other;"][k] % i
        L.append(f"class C{i}{ext} {{ {' '.join(body)} {extra} {'override ' if ext else ''}touch(): void {{ {rng.choice(['this.v%d++;' % i, 'const z = this.v%d;' % i])} }} }}")
        L.append(f"class H{i} {{ s: State; mine = new {rng.choice(['Leaf','Other'])}(); c: C{i} | null = null; constructor(s: State) {{ this.s = s; }} }}")
    L.append("class Box<T> { v: T; k = 0; constructor(v: T) { this.v = v; } get(): T { return this.v; } }")
    L.append("function hand(s: State, f: (l: Leaf) => void): void { f(s.leaf); }")
    L.append("function handO(s: State, f: (o: Other) => void): void { f(new Other()); }")
    L.append("function idg<T>(x: T): T { return x; }")
    def stmt(i):
        r = rng.randint(0, 15); h = rng.randrange(nc)
        nx = rng.randrange(nf)
        return [
          f"r += s.names.length;",
          f"if (d > 0) r += f{nx}(s, d - 1);",
          f"if (d > 0) r += f{nx}(s, d - 1);",
          f"if (d > 1) r += f{(i+1)%nf}(s, d - 2);",
          f"{{ const h = new H{h}(s); {rng.choice(['h.mine = new %s();' % 'Leaf' if False else 'r += h.s.id;', 'const w = h.s; w.id = 0;', 'h.c = null;'])} }}",
          f"{{ const b = new Box(s); b.k = d; {rng.choice(['', 'b.get().id = 0;', 'r += b.v.id;'])} }}",
          f"hand(s, (l) => {{ {rng.choice(['r += l.n;', 'l.n = l.n;'])} }});",
          f"handO(s, (o) => {{ {rng.choice(['r += o.m;', 'o.m = 2;', 'o.list.push(1);'])} }});",
          f"{{ const l = logOf(s); {rng.choice(['r += l.id;', 'l.names.push(\"x\"); l.names.pop();'])} }}",
          f"{{ const a: any = s; r += a.id as number; {rng.choice(['', 'a.id = 0;'])} }}",
          f"{{ const c = [s, new State()]; r += c.length; {rng.choice(['', 'c[1].id = 0;'])} }}",
          f"r += idg(s).id;",
          f"{{ const g = () => {rng.choice(['s.id', 's.leaf.n++', 'f%d(s, 0)' % nx])}; r += d > 0 ? g() : 0; }}",
          f"{{ const o = {{ s, n: 1 }}; o.n = 2; {rng.choice(['', 'o.s.leaf.n = 0;', 'r += o.s.id;'])} }}",
          f"for (const n of s.names) r += n.length;",
          f"{{ const p = new C{h}(); p.touch(); r += p.v{h}; }}",
        ][r]
    for i in range(nf):
        ss = " ".join(stmt(i) for _ in range(rng.randint(1, 3)))
        L.append(f"function f{i}(s: State, d: number): number {{ let r = 0; {ss} return r; }}")
    # the same over each class as a whole
    L.append(f"function gen<T extends {{ s: State }}>(x: T, d: number): number {{ {rng.choice(['', 'x.s.id = 0;'])} return f0(x.s, d); }}")
    M = ["  const run = shared((x: number) => x + 1);", "  const list: ((k: number) => number)[] = [];"]
    for i in range(nc):
        M.append(f"  const c{i} = new C{i}();")
        for _ in range(rng.randint(1, 3)):
            a = rng.randint(0, 3); f = rng.randrange(nf)
            e = [f"f{f}(c{i}.s, k)", f"gen(c{i}, k)", f"f{f}(c{i}.s, k) + c{i}.v{i}", f"c{i}.v{i} + gen(c{i}, k)"][a]
            w = rng.random() * (.7 if plain else 1)
            if w >= .7:
                own = f'c{i}_{len(M)}'; M.append(f'  const {own} = new C{i}();'); e = e.replace(f'c{i}.', own + '.').replace(f'c{i},', own + ',')
            if w < .7: M.append(f"  list.push((k: number) => {e});")
            elif w < .85: M.append(f"  const w{i}_{len(M)} = shared((k: number) => {e});\n  list.push((k: number) => w{i}_{len(M)}(k));")
            else: M.append(f"  const t{i}_{len(M)} = spawn(async () => {e.replace(', k)', ', 2)')});\n  sum0 += await t{i}_{len(M)};")
    main = "async function main() {\n  let sum0 = 0;\n" + "\n".join(M) + "\n  let sum = run(1) + sum0;\n  for (const k of list) { try { sum += k(2); } catch (e) { sum += 1000; console.log((e as Error).message); } }\n  console.log(sum);\n}\nawait main();\n"
    return "\n".join(L) + "\n" + main
for i in range(n):
    open(f"{out}/p{i:04}.velt", "w").write(prog(random.Random(seed0 + i)))
