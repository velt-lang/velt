import random,sys
n=int(sys.argv[1]);r=random.Random(5)
L=["class State { id = 0; names: string[] = [\"a\"]; }"]
for i in range(n):
    c=" + ".join(f"g{r.randrange(n)}(s, d - 1)" for _ in range(3))
    L.append(f"function g{i}(s: State, d: number): number {{ if (d <= 0) return s.id; return {c}; }}")
L.append("function main() {\n  const s = new State();\n  const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];")
for i in range(0,n,max(1,n//200)): L.append(f"  list.push((k: number) => g{i}(s, k));")
L.append("  let sum = run(1);\n  for (const k of list) sum += k(3);\n  console.log(sum);\n}\nmain();")
print("\n".join(L))
