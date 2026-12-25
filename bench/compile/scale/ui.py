#!/usr/bin/env python3
"""Generate a program with the shape of a large user interface (#7053): N components over a reactive
core, written the way such applications are, whose check needs many rounds.

    ui.py <components> <out dir> [layers] [--settled]

app.py's service is checked in a round or two, as nothing in it changes what the program was checked
with. A user interface keeps closures in fields, and what they throw, freeze or see through `any` is
known only once every body was checked (velt_sema `rounds.rs`), so the check runs again:
- `core/reactive.velt`: objects behind a `Proxy`, signals, effects, a component's base class;
- `core/services.velt`: services held as `any`, called with and without a `catch`;
- `core/theme.velt`: themes, some of them frozen;
- `core/jobs.velt`: closures that run on worker threads;
- `core/parts.velt`: classes that never go behind a `Proxy`, taken by the methods of one that code
  casts an `unknown` to. Counted as if they might, each brings some 50 functions more;
- `data/layer<L>.velt`: layers of a data client. Each keeps the one below as an `async` function in
  a field and throws an error of its own for one of its: what a layer rejects with is known a round
  after the one below it. This is the depth of the program: the rounds grow with it;
- `ui/c<K>.velt`: a component with props, slots, handlers that throw, state behind a `Proxy`, a view
  model and a child;
- `main.velt`: mounts all of them, runs jobs on workers, and prints one line.
`--settled` leaves out the one thing that makes the check start over (`decorations`): 6 rounds in
place of 45.
The components are the width: they cost time for each round and add none. The output is the same on
every run. The generator is deterministic: the same arguments write the same files.
"""
import os
import sys

LAYERS = 10
PARTS = 10

REACTIVE = """\
// Objects behind a `Proxy`, signals and effects, as the frameworks of the web have them.

export type Effect = () => void;

let active: Effect | null = null;

export class DisposedError extends Error {
  constructor(name: string) {
    super(`${name} is disposed`);
  }
}

export class Signal<T> {
  private subs: Effect[] = [];

  constructor(private held: T) {}

  get value(): T {
    if (active !== null && !this.subs.includes(active)) {
      this.subs.push(active);
    }
    return this.held;
  }

  set value(next: T) {
    this.held = next;
    for (const run of this.subs.slice()) {
      run();
    }
  }
}

export function effect(run: Effect): void {
  const before = active;
  active = run;
  try {
    run();
  } finally {
    active = before;
  }
}

export function reactive<T extends object>(target: T, changed: (key: string) => void): T {
  return new Proxy(target, {
    get(t: any, key: string | symbol, self: any): any {
      if (key === "disposed") {
        throw new DisposedError("state");
      }
      return Reflect.get(t, key, self);
    },
    set(t: any, key: string | symbol, next: any, self: any): boolean {
      const done = Reflect.set(t, key, next, self);
      changed(String(key));
      return done;
    },
  });
}

export type Slot = () => string;
export type Handler<E> = (event: E) => void;

export interface Slots {
  default?: Slot;
  header?: Slot;
}

export interface Mountable {
  mount(): string;
  dispose(): void;
}

export abstract class Component<P extends object> implements Mountable {
  private cleanups: (() => void)[] = [];
  children: Mountable[] = [];
  mounted = false;

  constructor(readonly props: P, readonly slots: Slots) {}

  abstract render(): string;

  mount(): string {
    this.mounted = true;
    const inner = this.children.map((c) => c.mount()).join("");
    return this.render() + inner;
  }

  onCleanup(run: () => void): void {
    this.cleanups.push(run);
  }

  dispose(): void {
    for (const run of this.cleanups) {
      run();
    }
    for (const c of this.children) {
      c.dispose();
    }
    this.mounted = false;
  }
}

export class Emitter<E> {
  private handlers: Handler<E>[] = [];

  on(handler: Handler<E>): () => void {
    this.handlers.push(handler);
    return () => {
      this.handlers = this.handlers.filter((h) => h !== handler);
    };
  }

  emit(event: E): number {
    for (const h of this.handlers) {
      h(event);
    }
    return this.handlers.length;
  }
}
"""

SERVICES = """\
// Services that plugins register, held as `any`.

export class ServiceError extends Error {
  constructor(readonly service: string) {
    super(`no service ${service}`);
  }
}

const registry = new Map<string, any>();

export function provide(name: string, service: any): void {
  registry.set(name, service);
}

export function service(name: string): any {
  const found = registry.get(name);
  if (found === undefined) {
    throw new ServiceError(name);
  }
  return found;
}

export function measure(text: string): number {
  if (text.length > 1000) {
    throw new RangeError("too long to measure");
  }
  return text.length * 8;
}

provide("log", {
  lines: 0,
  write(line: string): number {
    return line.length;
  },
});
provide("measure", measure);

@DECOR@export function widthOf(text: string): number {
  try {
    return service("measure")(text) as number;
  } catch (e) {
    return 0;
  }
}
"""

# A table whose type names one error, and an entry that calls a service held as `any` in a
# constructor: the check follows the errors of such calls, finds that they don't fit, gives them up
# step by step, and starts over each time.
DECOR = """\
// A badge measures its text when it is made, by the service.
class Badge {
  readonly width: number;

  constructor(readonly text: string) {
    this.width = service("measure")(text) as number;
  }
}

function newBadge(): string {
  const b = new Badge("new");
  return `${b.text}:${b.width}`;
}

export type Decorate = () => string throws ServiceError;

/** What a component may put beside its title; a plugin adds to it. */
export const decorations: Decorate[] = [newBadge];

"""

THEME = """\
export interface Theme {
  name: string;
  space: number;
  tags: string[];
}

export const plain: Theme = Object.freeze({ name: "plain", space: 1, tags: ["base"] });

export function wider(t: Theme): Theme {
  const own: Theme = { ...t, tags: t.tags.slice() };
  own.space += 1;
  return own;
}

export function relax(t: Theme): boolean {
  try {
    t.space += 1;
    return true;
  } catch (e) {
    return false;
  }
}
"""

JOBS = """\
// Work for other threads: a closure goes to a worker with what it holds.

import { installOnWorkers } from "velt/task";

export class JobError extends Error {}

const workers = installOnWorkers({ scale: 8 });

export interface Job {
  name: string;
  run: (scale: number) => Promise<number>;
}

/** Runs a job on a worker; what it was given goes with it. */
export function runJob(job: Job): Promise<number> {
  return workers.spawnOn(0, async (tools) => await job.run(tools.scale));
}

function average(points: number[]): number {
  if (points.length === 0) {
    throw new JobError("no points");
  }
  return points.reduce((a, b) => a + b, 0) / points.length;
}

export function chart(points: number[]): Job {
  return {
    name: "chart",
    run: async (scale) => {
      try {
        return average(points) * scale;
      } catch (e) {
        return e instanceof JobError ? -1 : -2;
      }
    },
  };
}
"""

LAYER0 = """\
export class LayerError0 extends Error {
  readonly at = 0;
}

export type Load0 = (key: string) => Promise<string>;

export class Layer0 {
  load: Load0 = async (key) => key;

  async get(key: string): Promise<string> {
    return await this.load(key);
  }
}

export function open0(): Layer0 {
  const layer = new Layer0();
  layer.load = async (key) => {
    if (key === "") {
      throw new LayerError0("no key");
    }
    return `0:${key}`;
  };
  return layer;
}
"""

PART = """\
class Part@I@ {
  size = @I@;
  next: Part@I@ | null = null;

  total(): number {
    return this.size + (this.next?.total() ?? 0);
  }
}

"""

PUT = """\

  put@I@(p: Part@I@): void {
    if (p.size < 0) {
      throw new Error("size @I@");
    }
    this.sum += p.total();
  }
"""


def parts():
    """`core/parts.velt`."""
    def each(text):
        return "".join(text.replace("@I@", str(i)) for i in range(PARTS))
    return ("// Parts of a board, which nothing puts behind a `Proxy`.\n\n" + each(PART)
            + "class Board {\n  sum = 0;\n" + each(PUT) + "}\n\n"
            + "function board(v: unknown): Board {\n  return v as Board;\n}\n\n"
            + "export function placed(): number {\n  const b = board(new Board());\n"
            + each("  const p@I@ = new Part@I@();\n  p@I@.next = new Part@I@();\n"
                   "  b.put@I@(p@I@);\n")
            + "  return b.sum;\n}\n")


LAYER = """\
import { Layer@P@, LayerError@P@, open@P@ } from "./layer@P@";

export class LayerError@L@ extends Error {
  readonly at = @L@;
}

export type Load@L@ = (key: string) => Promise<string>;

export class Layer@L@ {
  load: Load@L@ = async (key) => key;
  hits = 0;
  private kept = new Map<string, string>();

  async get(key: string): Promise<string> {
    const held = this.kept.get(key);
    if (held !== undefined) {
      this.hits += 1;
      return held;
    }
    try {
      const text = await this.load(key);
      this.kept.set(key, text);
      return text;
    } catch (e) {
      if (e instanceof LayerError@P@) {
        throw new LayerError@L@(`layer @L@: ${e.message}`);
      }
      throw e;
    }
  }
}

export function open@L@(): Layer@L@ {
  const below: Layer@P@ = open@P@();
  const layer = new Layer@L@();
  layer.load = async (key) => await below.get(key);
  return layer;
}
"""

COMPONENT = """\
import { Component, Emitter, Handler, Signal, Slots, effect, reactive } from "../core/reactive";
import { service, widthOf } from "../core/services";
import { Theme, plain, relax, wider } from "../core/theme";

export interface Item@K@ {
  id: number;
  label: string;
  done: boolean;
  weight?: number;
}

export interface Select@K@ {
  item: Item@K@;
  index: number;
}

export interface Props@K@ {
  title: string;
  items: Item@K@[];
  theme: Theme;
  onSelect: Handler<Select@K@>;
  format?: (item: Item@K@) => string;
}

export class SelectError@K@ extends Error {
  constructor(readonly index: number) {
    super(`c@K@ has no item ${index}`);
  }
}

interface State@K@ {
  open: boolean;
  chosen: number;
  filter: string;
  changes: number;
}

export class Model@K@ {
  readonly query = new Signal("");
  readonly count = new Signal(0);
  readonly picked = new Emitter<Select@K@>();
  private order: (a: Item@K@, b: Item@K@) => number = (a, b) => a.id - b.id;

  constructor(readonly items: Item@K@[]) {
    effect(() => {
      this.count.value = this.visible().length;
    });
  }

  visible(): Item@K@[] {
    const q = this.query.value;
    return this.items.filter((it) => q === "" || it.label.includes(q)).sort(this.order);
  }

  sortBy(order: (a: Item@K@, b: Item@K@) => number): void {
    this.order = order;
  }

  pick(index: number): Item@K@ {
    const list = this.visible();
    if (index < 0 || index >= list.length) {
      throw new SelectError@K@(index);
    }
    const item = list[index];
    this.picked.emit({ item, index });
    return item;
  }
}

export class Row@K@ extends Component<{ item: Item@K@; press: () => void }> {
  render(): string {
    const { item } = this.props;
    return `<li>${item.done ? "x" : "-"}${this.slots.default?.() ?? item.label}</li>`;
  }

  press(): void {
    this.props.press();
  }
}

export class List@K@ extends Component<Props@K@> {
  private state: State@K@;
  private model: Model@K@;
  private rows: Row@K@[] = [];
  private keys: Record<string, () => void> = {};

  constructor(props: Props@K@, slots: Slots) {
    super(props, slots);
    this.model = new Model@K@(props.items);
    const raw: State@K@ = { open: true, chosen: -1, filter: "", changes: 0 };
    this.state = reactive(raw, (key) => {
      if (key !== "changes") {
        raw.changes += 1;
      }
    });
    this.onCleanup(this.model.picked.on((e) => props.onSelect(e)));
    this.keys["Enter"] = () => {
      this.select(this.state.chosen);
    };
    this.keys["Escape"] = () => {
      this.state.open = false;
    };
    const visible = this.model.visible();
    this.rows = visible.map((item, i) => {
      const text = (): string => (props.format === undefined ? item.label : props.format(item));
      return new Row@K@({ item, press: () => this.select(i) }, { default: text });
    });
    for (const row of this.rows) {
      this.children.push(row);
    }
  }

  select(index: number): void {
    const item = this.model.pick(index);
    item.done = !item.done;
    this.state.chosen = index;
  }

  key(name: string): boolean {
    const run = this.keys[name];
    if (run === undefined) {
      return false;
    }
    try {
      run();
      return true;
    } catch (e) {
      if (e instanceof SelectError@K@) {
        this.state.filter = String(e.index);
        return false;
      }
      throw e;
    }
  }

  press(index: number): void {
    this.rows[index].press();
  }

  changes(): number {
    return this.state.changes;
  }

  render(): string {
    const wide = widthOf(this.props.title) * this.props.theme.space;
    const head = this.slots.header?.() ?? this.props.title;
    return `<ul w=${wide} n=${this.model.count.value} o=${this.state.open}>${head}</ul>`;
  }
}

export function demo@K@(log: string[]): number {
  const items: Item@K@[] = [
    { id: 2, label: "b@K@", done: false },
    { id: 1, label: "a@K@", done: true, weight: 2 },
    { id: 3, label: "c@K@", done: false },
  ];
  const theme = @K@ % 2 === 0 ? plain : wider(plain);
  const list = new List@K@(
    {
      title: "list @K@",
      items,
      theme,
      onSelect: (e) => {
        if (e.index > 1) {
          throw new RangeError(`c@K@ takes no item ${e.item.label}`);
        }
        log.push(e.item.label);
      },
      format: (it) => `${it.label}*${it.weight ?? 1}`,
    },
    { header: () => `<h1>${theme.name}</h1>` },
  );
  let score = list.mount().length;
  list.press(0);
  list.key("Enter");
  try {
    list.press(2);
  } catch (e) {
    score += e instanceof RangeError ? 1 : 100;
  }
  score += list.key("Escape") ? 1 : 0;
  score += (service("log").write(`c@K@ ${list.changes()}`) as number) + (relax(theme) ? 1 : 0);
  list.dispose();
  return score;
}
"""


def main():
    args = [a for a in sys.argv[1:] if a != "--settled"]
    settled = len(args) < len(sys.argv) - 1
    if len(args) not in (2, 3):
        sys.exit("usage: ui.py <components> <out dir> [layers] [--settled]")
    n, out = int(args[0]), args[1]
    layers = int(args[2]) if len(args) == 3 else LAYERS
    total = 0

    def write(name, text):
        nonlocal total
        path = os.path.join(out, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", newline="\n") as f:
            f.write(text)
        total += text.count("\n")

    write("core/reactive.velt", REACTIVE)
    write("core/services.velt", SERVICES.replace("@DECOR@", "" if settled else DECOR))
    write("core/theme.velt", THEME)
    write("core/jobs.velt", JOBS)
    write("core/parts.velt", parts())
    write("data/layer0.velt", LAYER0)
    for i in range(1, layers):
        write(f"data/layer{i}.velt", LAYER.replace("@L@", str(i)).replace("@P@", str(i - 1)))
    for k in range(n):
        write(f"ui/c{k}.velt", COMPONENT.replace("@K@", str(k)))
    top = layers - 1
    src = [f'import {{ demo{k} }} from "./ui/c{k}";\n' for k in range(n)]
    src.append(f'import {{ open{top} }} from "./data/layer{top}";\n')
    src.append('import { chart, runJob } from "./core/jobs";\n')
    src.append('import { placed } from "./core/parts";\n')
    if not settled:
        src.append('import { decorations } from "./core/services";\n')
    start = "0" if settled else "decorations.map((d) => d()).join().length"
    src.append("\nasync function main(): Promise<void> {\n  const log: string[] = [];\n"
               f"  let sum = {start};\n")
    src += [f"  sum += demo{k}(log);\n" for k in range(n)]
    src.append(f"""\
  const data = open{top}();
  const first = await data.get("a");
  await data.get("a");
  let failed = "";
  try {{
    await data.get("");
  }} catch (e) {{
    failed = (e as Error).message;
  }}
  sum += await runJob(chart(log.map((text) => text.length)));
  sum += await runJob(chart([])) + placed();
  console.log(sum, log.length, first, data.hits, failed.length);
}}

main();
""")
    write("main.velt", "".join(src))
    print(f"{n} components, {layers} layers, {total} lines")


if __name__ == "__main__":
    main()
