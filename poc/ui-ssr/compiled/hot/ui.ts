// The library in development: `component` and `signal` with one thing more. When a module is loaded
// again, the components in it that are shown run their new setup in place, and a signal of the
// same name takes over the one that was there. A component that is made anew because the elements
// around it changed takes over from the one it replaces: the one with the same props, else the next
// in order. Nothing else in the library knows of it.
export * from "../../b/ui/browser/index";
import * as ui from "../../b/ui/browser/index";
import type { Cx } from "../../b/ui/browser/cx";

let named: string | null = null;
/** The writer says before a call whose result gets a name: `const count = (_n("src/App.tsx#count"), signal(0))`. */
export const _n = (name: string): void => void (named = name);
const taken = (): string | null => {
  const n = named;
  named = null;
  return n;
};

class Definition {
  readonly shown = new Set<Shown>();
  made: any;
  constructor(public setup: any) {}
}
const known = new Map<string, Definition>();
let running: Shown | null = null;

/** What was shown when the save came, by definition, and not taken over yet; null: no save is being shown. */
let before: Map<Definition, Shown[]> | null = null;
function saving(): void {
  if (before !== null) return;
  before = new Map([...known.values()].map((of) => [of, [...of.shown]]));
  const focused = document.activeElement, all = () => [...document.querySelectorAll("input, textarea, select, button, a")];
  const at = focused === null ? -1 : all().indexOf(focused), range = focused instanceof HTMLInputElement ? [focused.selectionStart, focused.selectionEnd] : null;
  // The page is as new once what waits now has run.
  setTimeout(() => {
    before = null;
    if (at < 0 || focused!.isConnected) return;
    const el = all()[at] as HTMLInputElement;
    if (el?.localName !== focused!.localName) return;
    el.focus();
    if (range !== null) el.setSelectionRange(range[0], range[1]);
  });
}
const same = (a: unknown, b: unknown): boolean => {
  try { return JSON.stringify(a) === JSON.stringify(b); } catch { return false; }
};

/** One place a component stands in. */
class Shown {
  private version = ui.signal(0);
  private cells = new Map<string, { first: unknown; cell: unknown }>();
  private met = new Set<string>();
  private ends: (() => void)[] = [];
  private cx: Cx;
  private render!: () => unknown;

  constructor(private of: Definition, private props: unknown, cx: Cx) {
    const own = Object.create(cx);
    own.ended = (run: () => void) => this.ends.push(run);
    // What was loaded isn't asked for again.
    for (const load of ["load", "loadLate"] as const) own[load] = (key: string, start: any) => this.kept(`${load} ${key}`, key, () => (cx as any)[load](key, start));
    cx.ended(() => (of.shown.delete(this), this.over()));
    this.cx = own;
    const old = before?.get(of);
    if (old !== undefined && old.length > 0) {
      const i = old.findIndex((o) => same(o.props, props));
      this.cells = new Map(old.splice(Math.max(i, 0), 1)[0].cells);
    }
    of.shown.add(this);
    this.run();
  }

  kept(name: string, first: unknown, make: () => unknown): unknown {
    const old = this.cells.get(name);
    this.met.add(name);
    // Another first value in the source is meant to be seen.
    if (old !== undefined && (old.first === first || JSON.stringify(old.first) === JSON.stringify(first))) return old.cell;
    const cell = make();
    this.cells.set(name, { first, cell });
    return cell;
  }

  private over(): void {
    for (const end of this.ends.splice(0)) end();
  }

  private run(): void {
    const outer = running;
    running = this;
    this.met.clear();
    try {
      this.render = this.of.setup(this.props, this.cx);
    } finally {
      running = outer;
    }
    for (const name of this.cells.keys()) if (!this.met.has(name)) this.cells.delete(name);
  }

  again(): void {
    this.over();
    this.run();
    this.version.value += 1;
  }

  show(): unknown {
    this.version.value;
    return this.render();
  }
}

export function component(setup: any): any {
  const name = taken();
  const old = name === null ? undefined : known.get(name);
  if (old !== undefined) {
    saving();
    old.setup = setup;
    for (const it of [...old.shown]) it.again();
    return old.made;
  }
  const of = new Definition(setup);
  of.made = ui.component((props: any, cx: Cx) => {
    const it = new Shown(of, props, cx);
    return () => it.show() as any;
  });
  if (name !== null) known.set(name, of);
  return of.made;
}

export function signal<T>(first: T): any {
  const name = taken();
  return running === null || name === null ? ui.signal(first) : running.kept(name, first, () => ui.signal(first));
}
