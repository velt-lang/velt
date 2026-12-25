# growing programs for compile time: gen.py <kind> <n> > file
import sys
kind, n = sys.argv[1], int(sys.argv[2])
o = []
if kind == "arrays":  # n classes in a ring, each with a shared array of the next class
    for i in range(n):
        j = (i + 1) % n
        o.append(f"class C{i} {{ kids: C{j}[] = []; next: C{j} | null = null; id = {i}; }}")
    for i in range(n):
        j = (i + 1) % n
        o.append(f"function f{i}(a: C{i}, b: C{j}): number {{ const ks = a.kids; ks.push(b); a.next = b; return ks.length + a.kids.length; }}")
    o.append("function main(): void {\n  let t = 0;")
    for i in range(n):
        o.append(f"  const c{i} = new C{i}();")
    for i in range(n):
        o.append(f"  t += f{i}(c{i}, c{(i + 1) % n});")
elif kind == "closures":  # n classes, each with a handler of one type, and a closure each that captures it
    for i in range(n):
        o.append(f"class C{i} {{ on: ((k: number) => number) | null = null; id = {i};\n  wire(): void {{ this.on = (k) => k + this.id; }} }}")
    o.append("function main(): void {\n  let t = 0;")
    for i in range(n):
        o.append(f"  const c{i} = new C{i}(); c{i}.wire(); t += c{i}.on?.({i}) ?? 0;")
elif kind == "types":  # as closures, each with a function type of its own
    for i in range(n):
        o.append(f"type A{i} = {{ a{i}: number }};\nclass C{i} {{ on: ((k: A{i}) => number) | null = null; id = {i};\n  wire(): void {{ this.on = (k) => k.a{i} + this.id; }} }}")
    o.append("function main(): void {\n  let t = 0;")
    for i in range(n):
        o.append(f"  const c{i} = new C{i}(); c{i}.wire(); t += c{i}.on?.({{ a{i}: {i} }}) ?? 0;")
o.append("  console.log(t);\n}\nmain();")
print("\n".join(o))
