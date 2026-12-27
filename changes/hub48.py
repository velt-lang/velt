import sys
k=sys.argv[1]; n=int(sys.argv[2])
L=["class State { id = 0; names: string[] = [\"a\"]; }"]
if k=='hub':
    L.append("function hub(s: State, d: number): number { return s.id + d; }")
    for i in range(n): L.append(f"function g{i}(s: State, d: number): number {{ return hub(s, d) + {i}; }}")
else:
    for i in range(n): L.append(f"function g{i}(s: State, d: number): number {{ if (d <= 0) return s.id; return g{(i+1)%n}(s, d - 1); }}")
L.append("function main() {\n  const s = new State();\n  const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];")
for i in range(n): L.append(f"  list.push((k: number) => g{i}(s, k));")
L.append("  let sum = run(1);\n  for (const k of list) sum += k(3);\n  console.log(sum);\n}\nmain();")
print("\n".join(L))
