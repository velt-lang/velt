"""many.py's program of N components in model B (setup and render function). usage: many_b.py <N> <dir>"""
import os, sys
n, out = int(sys.argv[1]), sys.argv[2]; os.makedirs(out + "/src", exist_ok=True)
ui = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../b/ui"))
open(out + "/package.velt", "w").write(f'import type {{ Package }} from "velt/package";\nexport const pkg: Package = {{ name: "manyb", version: "0.1.0", entry: "src/main.tsx", dependencies: {{ ui: {{ path: "{ui}" }} }}, jsx: {{ importSource: "ui" }} }};\n')
s = 'import { component } from "ui";\nimport { Cx, renderNow } from "ui/render";\n'
for i in range(n):
    s += f'''const C{i} = component<{{ title: string; n: number }}>((props) => () => (
  <section class={{`c{i} n${{props.n}}`}} title={{props.title}}>
    <h2>{{props.title}}</h2>
    <p>Number <b>{{props.n}}</b> of {n}</p>
    {{props.n > {i} ? <ul>{{[1, 2, 3].map((k) => <li>{{k}}</li>)}}</ul> : null}}
  </section>
));
'''
s += "const All = component(() => () => (\n  <main>\n" + "".join(f'    <C{i} title="t{i}" n={{{i * 7 % n}}} />\n' for i in range(n)) + "  </main>\n));\nfunction main() {\n  console.log(renderNow(<All />, new Cx()));\n}\n"
open(out + "/src/main.tsx", "w").write(s)
