#!/usr/bin/env python3
"""Writes n components in four forms, native Velt: `again` (a render closure that makes a
description, compared with the last), `laid` (code laid out for each component) and `table` (a
constant shape and a table of holes, one loop). The first is what JSX lowers to today; the other
others are written by hand; `data` is the table as constant text and one method that reads a
hole. usage: gen.py <n> <folder>"""
import sys

n, out = int(sys.argv[1]), sys.argv[2]
words = "account address amount archive author balance basket board branch budget button calendar campaign card category channel city client color comment company contact contract country course customer delivery detail device discount document driver email entry event expense feature field filter folder gallery group guest history hotel image invoice island issue item journal label lesson letter library license limit location machine manager market member message method month network note number offer office option order owner page partner payment period person phone photo place plan player policy price product profile project quarter question rating reason receipt record region report request result review route sample schedule school season section service setting shop signal source stage station status store street student subject summary supplier table target task team ticket title topic total tour trade training transfer travel unit user value version video village visit voucher website week window worker".split()
seed = 11


def w():
    global seed
    seed = seed * 48271 % 2147483647
    return words[seed % len(words)]


LIB = '''// The small library all three forms use: elements, a queue, and the two ways to bring them up to date.
export class El {
  tag: string;
  text: string = "";
  names: string[] = [];
  values: string[] = [];
  kids: El[] = [];
  press: (() => void) | null = null;
  constructor(tag: string) {
    this.tag = tag;
  }
}
export function text(s: string): El {
  const e = new El("");
  e.text = s;
  return e;
}
export function setText(e: El, s: string): void {
  if (e.text !== s) {
    e.text = s;
  }
}
export function setAttr(e: El, name: string, value: string): void {
  const at = e.names.indexOf(name);
  if (at < 0) {
    e.names.push(name);
    e.values.push(value);
  } else if (e.values[at] !== value) {
    e.values[at] = value;
  }
}
export function print(e: El): string {
  if (e.tag === "") {
    return e.text;
  }
  let s = `<${e.tag}`;
  for (let i = 0; i < e.names.length; i++) {
    s += ` ${e.names[i]}="${e.values[i]}"`;
  }
  s += ">";
  for (const k of e.kids) {
    s += print(k);
  }
  return `${s}</${e.tag}>`;
}
export function pressAll(e: El): void {
  if (e.press !== null) {
    e.press();
  }
  for (const k of e.kids) {
    pressAll(k);
  }
}

export abstract class Instance {
  changed: i32 = 0;
  root: El = new El("");
  abstract patch(bits: i32): void;
}
class Queue {
  list: Instance[] = [];
}
const queue = new Queue();
export function mark(it: Instance, bits: i32): void {
  if (it.changed === 0) {
    queue.list.push(it);
  }
  it.changed |= bits;
}
export function flush(): void {
  while (queue.list.length > 0) {
    const it = queue.list.pop()!;
    const bits = it.changed;
    it.changed = 0;
    it.patch(bits);
  }
}

// again: descriptions, compared.
export type Child = Desc | string | null;
export class Desc {
  tag: string;
  names: string[];
  values: string[];
  kids: Child[];
  press: (() => void) | null;
  constructor(tag: string, names: string[], values: string[], press: (() => void) | null, kids: Child[]) {
    this.tag = tag;
    this.names = names;
    this.values = values;
    this.press = press;
    this.kids = kids;
  }
}
export class Cell<T> {
  now: T;
  owner: Again | null = null;
  constructor(now: T) {
    this.now = now;
  }
  get value(): T {
    this.owner = running.it;
    return this.now;
  }
  set value(next: T) {
    this.now = next;
    if (this.owner !== null) {
      mark(this.owner, 1);
    }
  }
}
class Running {
  it: Again | null = null;
}
const running = new Running();
function made(d: Child): El {
  if (d === null) {
    return text("");
  }
  if (typeof d === "string") {
    return text(d);
  }
  const e = new El(d.tag);
  for (let i = 0; i < d.names.length; i++) {
    setAttr(e, d.names[i], d.values[i]);
  }
  e.press = d.press;
  for (const k of d.kids) {
    e.kids.push(made(k));
  }
  return e;
}
function compared(e: El, a: Child, b: Child): El {
  if (typeof a === "string" && typeof b === "string") {
    setText(e, b);
    return e;
  }
  if (a === null || b === null || typeof a === "string" || typeof b === "string" || a.tag !== b.tag) {
    return made(b);
  }
  for (let i = 0; i < b.names.length; i++) {
    setAttr(e, b.names[i], b.values[i]);
  }
  e.press = b.press;
  for (let i = 0; i < b.kids.length; i++) {
    if (i < a.kids.length) {
      e.kids[i] = compared(e.kids[i], a.kids[i], b.kids[i]);
    } else {
      e.kids.push(made(b.kids[i]));
    }
  }
  while (e.kids.length > b.kids.length) {
    e.kids.pop();
  }
  return e;
}
export class Again extends Instance {
  render: () => Desc;
  last: Desc;
  constructor(render: () => Desc) {
    super();
    this.render = render;
    this.last = new Desc("", [], [], null, []);
    this.last = this.run();
    this.root = made(this.last);
  }
  run(): Desc {
    running.it = this;
    const d = this.render();
    running.it = null;
    return d;
  }
  patch(bits: i32): void {
    const d = this.run();
    this.root = compared(this.root, this.last, d);
    this.last = d;
  }
}

// table: a shape and holes.
export type Shape = { tag: string; attrs?: string[]; kids?: Shape[] };
export function build(s: Shape): El {
  if (s.tag === "") {
    return text("");
  }
  const e = new El(s.tag);
  const attrs = s.attrs ?? [];
  for (let i = 0; i < attrs.length; i += 2) {
    setAttr(e, attrs[i], attrs[i + 1]);
  }
  for (const k of s.kids ?? []) {
    e.kids.push(build(k));
  }
  return e;
}
export function at(e: El, way: string): El {
  let n = e;
  for (let i = 0; i < way.length; i++) {
    n = n.kids[way.charCodeAt(i) - 48];
  }
  return n;
}
export type Hole = { kind: i32; way: string; bits: i32; name?: string; read?: (it: Instance) => string; press?: (it: Instance) => void; many?: (it: Instance) => string[]; when?: (it: Instance) => boolean; shape?: () => Shape };
export function fill(it: Instance, holes: Hole[], bits: i32): void {
  for (const h of holes) {
    if ((h.bits & bits) === 0) {
      continue;
    }
    const e = at(it.root, h.way);
    if (h.kind === 0) {
      setText(e, h.read!(it));
    } else if (h.kind === 1) {
      setAttr(e, h.name!, h.read!(it));
    } else if (h.kind === 2) {
      const list = h.many!(it);
      while (e.kids.length > list.length) {
        e.kids.pop();
      }
      for (let i = 0; i < list.length; i++) {
        if (i >= e.kids.length) {
          e.kids.push(build(h.shape!()));
        }
        setText(e.kids[i].kids[0], list[i]);
      }
    } else {
      const there = e.kids.length > 0;
      if (h.when!(it)) {
        if (!there) {
          e.kids.push(build(h.shape!()));
        }
        setText(e.kids[0].kids[0], h.read!(it));
      } else if (there) {
        e.kids.pop();
      }
    }
  }
}
export function listen(it: Instance, holes: Hole[]): void {
  for (const h of holes) {
    if (h.kind === 4) {
      const press = h.press!;
      at(it.root, h.way).press = () => press(it);
    }
  }
}

// data: the shape as text, `tag.class(child child)`, `_` a text; the table as text, `kind way bits class`.
class Reader {
  s: string;
  i: i64 = 0;
  constructor(s: string) {
    this.s = s;
  }
  word(): string {
    const from = this.i;
    while (this.i < this.s.length && !"( )".includes(this.s[this.i])) {
      this.i++;
    }
    return this.s.slice(from, this.i);
  }
  el(): El {
    const w = this.word();
    if (w === "_") {
      return text("");
    }
    const dot = w.indexOf(".");
    const e = new El(dot < 0 ? w : w.slice(0, dot));
    if (dot >= 0) {
      setAttr(e, "class", w.slice(dot + 1));
    }
    if (this.i < this.s.length && this.s[this.i] === "(") {
      do {
        this.i++;
        e.kids.push(this.el());
      } while (this.s[this.i] === " ");
      this.i++;
    }
    return e;
  }
}
export function shaped(s: string): El {
  return new Reader(s).el();
}
export class Row {
  kind: i32;
  bits: i32;
  at: El;
  shape: string;
  constructor(kind: i32, bits: i32, at: El, shape: string) {
    this.kind = kind;
    this.bits = bits;
    this.at = at;
    this.shape = shape;
  }
}
export abstract class Data extends Instance {
  rows: Row[] = [];
  abstract read(hole: i64): string;
  many(hole: i64): string[] {
    return [];
  }
  press(): void {}
  start(shape: string, table: string): void {
    this.root = shaped(shape);
    for (const line of table.split(";")) {
      const [kind, way, bits, more] = line.split(",");
      const row = new Row(parseInt(kind, 10) as i32, parseInt(bits, 10) as i32, at(this.root, way), more);
      if (row.kind === 4) {
        row.at.press = () => this.press();
      } else {
        this.rows.push(row);
      }
    }
    this.patch(-1);
  }
  patch(bits: i32): void {
    for (let i: i64 = 0; i < this.rows.length; i++) {
      const h = this.rows[i];
      const e = h.at;
      if ((h.bits & bits) === 0) {
        continue;
      }
      if (h.kind === 0) {
        setText(e, this.read(i));
      } else if (h.kind === 1) {
        setAttr(e, "class", this.read(i));
      } else {
        const list = this.many(i);
        while (e.kids.length > list.length) {
          e.kids.pop();
        }
        for (let k = 0; k < list.length; k++) {
          if (k >= e.kids.length) {
            e.kids.push(shaped(h.shape));
          }
          setText(e.kids[k].kids[0], list[k]);
        }
      }
    }
  }
}
'''


def comp(i):
    N, cls, y, z, t = f"C{i}", w(), w().title(), w().title(), w()
    k = i % 4
    q = lambda s: '"' + s + '"'
    if k == 0:  # shows its props
        again = f'''export function {N}(a: string, b: string): Again {{
  return new Again(() => new Desc("article", ["class"], ["{cls}-card"], null, [new Desc("h3", [], [], null, [a]), new Desc("p", ["class"], ["{t}"], null, [b]), new Desc("footer", [], [], null, [`{y} ${{a}} {z}`])]));
}}'''
        shape = f'{{ tag: "article", attrs: ["class", "{cls}-card"], kids: [{{ tag: "h3", kids: [{{ tag: "" }}] }}, {{ tag: "p", attrs: ["class", "{t}"], kids: [{{ tag: "" }}] }}, {{ tag: "footer", kids: [{{ tag: "" }}] }}] }}'
        fields, init = "", ""
        holes = [("0", "00", 1, "it.a"), ("0", "10", 2, "it.b"), ("0", "20", 1, f"`{y} ${{it.a}} {z}`")]
        laid = f'''    if ((c & 1) !== 0) {{
      setText(this.root.kids[0].kids[0], this.a);
      setText(this.root.kids[2].kids[0], `{y} ${{this.a}} {z}`);
    }}
    if ((c & 2) !== 0) {{
      setText(this.root.kids[1].kids[0], this.b);
    }}'''
        press = None
    elif k == 1:  # counts
        again = f'''export function {N}(a: string, b: string): Again {{
  const n = new Cell<number>(a.length);
  return new Again(() => new Desc("div", ["class"], ["{cls}"], null, [new Desc("span", [], [], null, [`{y}: ${{n.value}}`]), new Desc("button", [], [], () => {{
    n.value = n.now + 1;
  }}, ["{z}"])]));
}}'''
        shape = f'{{ tag: "div", attrs: ["class", "{cls}"], kids: [{{ tag: "span", kids: [{{ tag: "" }}] }}, {{ tag: "button", kids: [{{ tag: "" }}] }}] }}'
        fields, init = "  n: number = 0;\n", "    this.n = a.length;\n"
        holes = [("0", "00", 4, f"`{y}: ${{it.n}}`"), ("0", "10", 1, q(z))]
        laid = f'''    if ((c & 4) !== 0) {{
      setText(this.root.kids[0].kids[0], `{y}: ${{this.n}}`);
    }}
    if (c === -1) {{
      setText(this.root.kids[1].kids[0], "{z}");
    }}'''
        press = ("1", "it.n += 1;")
    elif k == 2:  # opens and closes
        again = f'''export function {N}(a: string, b: string): Again {{
  const n = new Cell<boolean>(false);
  return new Again(() => new Desc("section", ["class"], [n.value ? "{cls} open" : "{cls}"], null, [new Desc("h2", [], [], () => {{
    n.value = !n.now;
  }}, [a]), new Desc("div", [], [], null, n.value ? [new Desc("p", ["class"], ["{t}"], null, [b])] : [])]));
}}'''
        shape = f'{{ tag: "section", kids: [{{ tag: "h2", kids: [{{ tag: "" }}] }}, {{ tag: "div" }}] }}'
        fields, init = "  n: boolean = false;\n", ""
        holes = [("1", "", 4, f'(it.n ? "{cls} open" : "{cls}")'), ("0", "00", 1, "it.a"),
                 ("3", "1", 6, "it.b", "it.n", f'{{ tag: "p", attrs: ["class", "{t}"], kids: [{{ tag: "" }}] }}')]
        laid = f'''    if ((c & 4) !== 0) {{
      setAttr(this.root, "class", this.n ? "{cls} open" : "{cls}");
    }}
    if ((c & 1) !== 0) {{
      setText(this.root.kids[0].kids[0], this.a);
    }}
    if ((c & 6) !== 0) {{
      const at = this.root.kids[1];
      if (this.n) {{
        if (at.kids.length === 0) {{
          const p = new El("p");
          setAttr(p, "class", "{t}");
          p.kids.push(text(""));
          at.kids.push(p);
        }}
        setText(at.kids[0].kids[0], this.b);
      }} else if (at.kids.length > 0) {{
        at.kids.pop();
      }}
    }}'''
        press = ("0", "it.n = !it.n;")
    else:  # a list
        again = f'''export function {N}(a: string, b: string): Again {{
  const n = new Cell<string[]>([a, b]);
  return new Again(() => new Desc("ul", ["class"], ["{cls}"], () => {{
    n.value = [...n.now, "{y}"];
  }}, n.value.map((x) => new Desc("li", ["class"], ["{t}"], null, [x]))));
}}'''
        shape = f'{{ tag: "ul", attrs: ["class", "{cls}"] }}'
        fields, init = "  n: string[] = [];\n", "    this.n = [a, b];\n"
        holes = [("2", "", 4, "it.n", None, f'{{ tag: "li", attrs: ["class", "{t}"], kids: [{{ tag: "" }}] }}')]
        laid = f'''    if ((c & 4) !== 0) {{
      const at = this.root;
      while (at.kids.length > this.n.length) {{
        at.kids.pop();
      }}
      for (let i = 0; i < this.n.length; i++) {{
        if (i >= at.kids.length) {{
          const li = new El("li");
          setAttr(li, "class", "{t}");
          li.kids.push(text(""));
          at.kids.push(li);
        }}
        setText(at.kids[i].kids[0], this.n[i]);
      }}
    }}'''
        press = ("", f'it.n = [...it.n, "{y}"];')

    def make(s):
        return s

    rows = []
    for h in holes:
        extra = ""
        body = f"(x) => {{ const it = x as {N}; return {h[3]}; }}"
        if h[0] == "1":
            extra = ', name: "class"'
        if h[0] == "2":
            rows.append(f'{{ kind: 2, way: "{h[1]}", bits: {h[2]}, many: {body}, shape: () => ({h[5]}) }}')
            continue
        if h[0] == "3":
            extra = f', when: (x) => (x as {N}).n, shape: () => ({h[5]})'
        rows.append(f'{{ kind: {h[0]}, way: "{h[1]}", bits: {h[2]}{extra}, read: {body} }}')
    if press:
        rows.append(f'{{ kind: 4, way: "{press[0]}", bits: 0, press: (x) => {{ const it = x as {N}; {press[1]} mark(it, 4); }} }}')
    head = f'''export class {N} extends Instance {{
  a: string;
  b: string;
{fields}  constructor(a: string, b: string) {{
    super();
    this.a = a;
    this.b = b;
{init}'''
    table = f'''function holes{i}(): Hole[] {{
  return [{", ".join(rows)}];
}}
{head}    this.root = build({shape});
    listen(this, holes{i}());
    this.patch(-1);
  }}
  patch(bits: i32): void {{
    fill(this, holes{i}(), bits);
  }}
}}'''

    def els(s):  # laid out: the shape as code
        lines, count = [], [0]

        def go(node):
            name = f"e{count[0]}"
            count[0] += 1
            tag, attrs, kids = node
            lines.append(f'    const {name} = {"text" if tag == "" else "new El"}("{tag}");')
            if attrs:
                lines.append(f'    setAttr({name}, "{attrs[0]}", "{attrs[1]}");')
            for kid in kids:
                lines.append(f"    {name}.kids.push({go(kid)});")
            return name
        go(s)
        return "\n".join(lines)
    T = ("", None, [])
    tree = {0: ("article", ("class", f"{cls}-card"), [("h3", None, [T]), ("p", ("class", t), [T]), ("footer", None, [T])]),
            1: ("div", ("class", cls), [("span", None, [T]), ("button", None, [T])]),
            2: ("section", None, [("h2", None, [T]), ("div", None, [])]),
            3: ("ul", ("class", cls), [])}[k]
    way = "".join(f".kids[{c}]" for c in (press[0] if press else ""))
    listen = f'''    this.root{way}.press = () => {{
      {press[1].replace("it.", "this.")}
      mark(this, 4);
    }};
''' if press else ""
    laid_out = f'''{head}{els(tree)}
    this.root = e0;
{listen}    this.patch(-1);
  }}
  patch(c: i32): void {{
{laid}
  }}
}}'''

    def flat(node):
        tag, attrs, kids = node
        me = "_" if tag == "" else tag + ("." + attrs[1] if attrs else "")
        return me + ("(" + " ".join(flat(x) for x in kids) + ")" if kids else "")
    rows, cases, many = [], [], ""
    for h in holes:
        if h[0] == "2":
            rows.append(f"2,{h[1]},{h[2]},li.{t}(_)")
            many = "return this.n;"
        elif h[0] == "3":  # one or none is a list of one or none
            rows.append(f"2,{h[1]},{h[2]},p.{t}(_)")
            many = "return this.n ? [this.b] : [];"
        else:
            cases.append((len(rows), h[3].replace("it.", "this.")))
            rows.append(f"{h[0]},{h[1]},{h[2]},")
    if press:
        rows.append(f"4,{press[0]},0,")
    if len(cases) == 0:
        read = '    return "";'
    elif len(cases) == 1:
        read = f"    return {cases[0][1]};"
    else:
        read = "    switch (hole) {\n" + "".join(f"      case {c}: return {e};\n" for c, e in cases[:-1]) + f"      default: return {cases[-1][1]};\n    }}"
    more = f"  override many(hole: i64): string[] {{\n    {many}\n  }}\n" if many else ""
    if press:
        more += f"  override press(): void {{\n    {press[1].replace('it.', 'this.')}\n    mark(this, 4);\n  }}\n"
    data = f'''{head.replace("extends Instance", "extends Data")}    this.start("{flat(tree)}", "{";".join(rows)}");
  }}
  read(hole: i64): string {{
{read}
  }}
{more}}}'''
    return again, laid_out, table, data


all_ = [comp(i) for i in range(n)]
IMPORTS = {"again": "Again, Cell, Desc", "laid": "El, Instance, mark, setAttr, setText, text",
           "table": "build, fill, Instance, listen, mark, type Hole", "data": "Data, mark"}
for f, form in enumerate(["again", "laid", "table", "data"]):
    new = "" if form == "again" else "new "
    main = "\n".join(f'  all.push({new}C{i}("name {i}", "text {i}"));' for i in range(n))
    # One function for each hundred, so that main isn't what is measured.
    parts = [f"function more{p}(all: Instance[]): void {{\n" + "\n".join(f'  all.push({new}C{i}("name {i}", "text {i}"));' for i in range(p, min(n, p + 100))) + "\n}" for p in range(0, n, 100)]
    src = f'import {{ {IMPORTS[form]} }} from "./lib";\nimport {{ flush, pressAll, print{", Instance" if form in ("again", "data") else ""} }} from "./lib";\n\n' + "\n".join(c[f] for c in all_) + "\n" + "\n".join(parts) + f'''
function main() {{
  const all: Instance[] = [];
{chr(10).join(f"  more{p}(all);" for p in range(0, n, 100))}
  for (let k = 0; k < 20; k++) {{
    for (const it of all) {{
      pressAll(it.root);
    }}
    flush();
  }}
  for (const it of all) {{
    console.log(print(it.root));
  }}
}}
main();
'''
    open(f"{out}/{form}.velt", "w").write(src)
open(f"{out}/lib.velt", "w").write(LIB)
