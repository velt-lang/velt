# A project whose app depends on N packages (`package_imports.py <dir> <n>`): each has three modules, and
# the app has a module for each that imports it and `velt/path`. package_imports.sh measures it.
import os, sys
root, n = sys.argv[1], int(sys.argv[2])
def w(p, t):
    p = os.path.join(root, p); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "w").write(t)
deps = ", ".join(f'"dep-{i}": {{ path: "../dep{i}" }}' for i in range(n))
w("app/package.velt", f'export const pkg: Package = {{ name: "app", version: "0.1.0", dependencies: {{ {deps} }} }};\n')
for i in range(n):
    w(f"dep{i}/package.velt", f'export const pkg: Package = {{ name: "dep-{i}", version: "0.1.0" }};\n')
    w(f"dep{i}/src/lib.velt", f'import {{ a }} from "./a";\nexport function f{i}(): i64 {{\n  return a() + {i};\n}}\n')
    w(f"dep{i}/src/a.velt", 'import { b } from "./b";\nexport function a(): i64 {\n  return b();\n}\n')
    w(f"dep{i}/src/b.velt", 'export function b(): i64 {\n  return 1;\n}\n')
    w(f"app/src/use{i}.velt", f'import {{ f{i} }} from "dep-{i}";\nimport {{ join }} from "velt/path";\nexport function u{i}(): string {{\n  return join("a", `${{f{i}()}}`);\n}}\n')
imports = "".join(f'import {{ u{i} }} from "./use{i}";\n' for i in range(n))
w("app/src/main.velt", imports + "function main() {\n" + "".join(f"  console.log(u{i}());\n" for i in range(n)) + "}\n")
