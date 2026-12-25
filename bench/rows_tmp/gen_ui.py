# a UI-like program: n component classes, each with ten handlers of a few shared types that capture `this`
import sys
n = int(sys.argv[1])
o = ["type Ev = { x: number; key: string };",
     "class Node2 { on: Map<string, (e: Ev) => void> = new Map(); kids: Node2[] = [];",
     "  listen(name: string, f: (e: Ev) => void): void { this.on.set(name, f); }",
     "  fire(name: string, e: Ev): void { this.on.get(name)?.(e); for (const k of this.kids) k.fire(name, e); } }"]
for i in range(n):
    hs = "\n".join(f"    this.root.listen(\"e{h}\", (e) => {{ this.count += e.x + {h}; if (e.key === \"k{h}\") this.done?.(this.count); }});" for h in range(10))
    o.append(f"class Comp{i} {{ root = new Node2(); count = {i}; done: ((n: number) => void) | null = null;\n  mount(parent: Node2, log: number[]): void {{\n    parent.kids.push(this.root);\n    this.done = (n) => {{ log.push(n + this.count); }};\n{hs}\n  }} }}")
o.append("function page(log: number[]): void {\n  const top = new Node2();")
for i in range(n):
    o.append(f"  new Comp{i}().mount(top, log);")
o.append("  for (let h = 0; h < 10; h++) top.fire(\"e\" + h, { x: 1, key: \"k\" + (h % 3) });\n}")
o.append("let sum = 0;\nfor (let r = 0; r < 200; r++) {\n  const log: number[] = [];\n  page(log);\n  sum += log.reduce((a, b) => a + b, 0);\n}\nconsole.log(sum);")
print("\n".join(o))
