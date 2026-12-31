"""A program of N components, each used in written JSX and (with 'both') as a value too. usage: many.py <N> <written|both> <dir>"""
import os, sys
n, kind, out = int(sys.argv[1]), sys.argv[2], sys.argv[3]
os.makedirs(out + "/src", exist_ok=True)
here = os.path.dirname(os.path.abspath(__file__))
open(out + "/package.velt", "w").write(f'''import type {{ Package }} from "velt/package";
export const pkg: Package = {{ name: "many", version: "0.1.0", entry: "src/main.tsx",
  dependencies: {{ ui: {{ path: "{os.environ.get('UI') or os.path.join(here, '../ui')}" }} }}, jsx: {{ importSource: "ui" }} }};
''')
s = 'import { component, type Element } from "ui";\nimport { Cx, renderNow } from "ui/render";\n'
s += "function Box(props: { children: Element }) {\n  return <div class=\"box\">{props.children}</div>;\n}\n"
for i in range(n):
    s += f'''function C{i}({{ title, n }}: {{ title: string; n: number }}) {{
  return (
    <section class={{`c{i} n${{n}}`}} title={{title}}>
      <h2>{{title}}</h2>
      <p>Number <b>{{n}}</b> of {n}</p>
      {{n > {i} ? <ul>{{[1, 2, 3].map((k) => <li>{{k}}</li>)}}</ul> : null}}
    </section>
  );
}}
'''
s += "function All() {\n  return (\n    <main>\n"
for i in range(n):
    s += f'      <C{i} title="t{i}" n={{{i * 7 % n}}} />\n'
    if kind == "both": s += f'      <Box><C{i} title="v{i}" n={{{i * 5 % n}}} /></Box>\n'
s += "    </main>\n  );\n}\nfunction main() {\n  console.log(renderNow(component((cx) => <All />), new Cx()));\n}\n"
open(out + "/src/main.tsx", "w").write(s)
