# a syntax tree of N kinds of node, each with fields of the union of all
import sys
n=int(sys.argv[1]); o=[]
for i in range(n): o.append(f"interface N{i} {{ kind: \"k{i}\"; a{i}: Node[]; b{i}: Node | null; c{i}: N{(i+1)%n} | N{(i+7)%n} | null; v{i}: number }}")
o.append("type Node = "+" | ".join(f"N{i}" for i in range(n))+";")
o.append("function count(x: Node): number { switch (x.kind) {")
for i in range(n): o.append(f"case \"k{i}\": {{ let s = x.v{i}; for (const y of x.a{i}) s += count(y); if (x.b{i} != null) s += count(x.b{i}); return s; }}")
o.append("} }")
o.append('const leaf: Node = { kind: "k0", a0: [], b0: null, c0: null, v0: 2 };')
o.append('console.log(count({ kind: "k1", a1: [leaf], b1: leaf, c1: null, v1: 3 }));')
open(f'tree{n}.velt','w').write('\n'.join(o)+'\n')
