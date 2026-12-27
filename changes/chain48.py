# chain48.py <n> <shape> : a chain (or a graph, two calls each) of n functions, closures into each k-th
import sys
n=int(sys.argv[1]); shape=sys.argv[2]; last=sys.argv[3]=='w'; every=int(sys.argv[4])
L=["class State { id = 0; names: string[] = [\"a\"]; }"]
for i in range(n):
    a=f"g{i+1}(s, d - 1)" if i+1<n else "0"
    b=f" + g{i+2}(s, d - 2)" if shape=='graph' and i+2<n else ""
    w="s.id = d; " if last and i==n-1 else ""
    L.append(f"function g{i}(s: State, d: number): number {{ {w}if (d <= 0) return s.id; return {a}{b}; }}")
L.append("function main() {\n  const s = new State();\n  const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];")
for i in range(0,n,every): L.append(f"  list.push((k: number) => g{i}(s, k));")
L.append("  let sum = run(1);\n  for (const k of list) sum += k(3);\n  console.log(sum);\n}\nmain();")
print("\n".join(L))
