// Blocks: a render function runs again when a signal it read changes, and what it gives is
// compared value by value, never node by node. The same JSX place gives the same template, so
// only its holes can differ; a component whose props are the same isn't entered.

import { build, Effect } from "../../../ui/browser/signal";
import { owned, Owner, owner } from "../../../ui/browser/owner";
import { bindModel, Cursor, setAttr } from "../../../ui/browser/place";
import { order, type Row } from "../../../ui/browser/order";
import { Cx, late } from "./cx";

/** An element of a template: tag ("" for a fragment), fixed attributes, holes in attributes, children. */
type Spec = [tag: string, fixed: Record<string, string>, live: [name: string, hole: number][], children: (string | number | Spec)[]];
type Key = string | number | undefined;
declare const __DEV__: boolean;

const TEXT = 1, HANDLER = 3, MODEL = 4;

class Template {
  readonly still: Block;
  private made: Node | null = null;
  /** For each hole, the way to its node (its element, or the text that stands for it). */
  private ways: number[][] = [];
  readonly names: string[] = [];
  constructor(readonly spec: Spec, readonly kinds: number[]) {
    this.still = new Block(this, [], undefined);
    this.name(spec);
  }

  private name([, , live, children]: Spec): void {
    for (const [name, hole] of live) this.names[hole] = name;
    for (const c of children) if (typeof c === "object") this.name(c);
  }

  /** New nodes, and the node of each hole. */
  make(): { root: Node; at: Node[] } {
    if (this.made === null) this.made = this.first(this.spec, []);
    const root = this.made.cloneNode(true);
    return { root, at: this.ways.map((way) => { let n = root; for (const i of way) { n = n.firstChild!; for (let k = 0; k < i; k++) n = n.nextSibling!; } return n; }) };
  }

  private first([tag, fixed, live, children]: Spec, way: number[]): Node {
    const el = tag === "" ? document.createDocumentFragment() : document.createElement(tag);
    for (const name in fixed) (el as Element).setAttribute(name, fixed[name]);
    for (const [, hole] of live) this.ways[hole] = way;
    children.forEach((c, i) => {
      if (typeof c === "number") this.ways[c] = [...way, i];
      el.appendChild(typeof c === "object" ? this.first(c, [...way, i]) : new Text(typeof c === "string" ? c : ""));
    });
    return el;
  }
}

/** What JSX of elements gives: which template, and the values of its holes. */
export class Block {
  constructor(readonly t: Template, readonly values: unknown[], readonly key: Key) {}
}
/** What JSX of a component gives. */
export class Child {
  constructor(readonly c: (props: any) => any, readonly props: Record<string, unknown>, readonly key: Key) {}
}
export const template = (spec: Spec, kinds: number[]): Template => new Template(spec, kinds);
export const block = (t: Template, values: unknown[], key?: Key): Block => new Block(t, values, key);
export const child = (c: any, props: Record<string, unknown>, key?: Key): Child => new Child(c, props, key);

/** Something in the page: it has at least one node. */
interface Part extends Row {
  key: Key;
  /** Takes over `v` if it is the same kind of thing; false: put another in its place. */
  patch(v: unknown): boolean;
  /** Ends what is alive in it; its nodes are the caller's. */
  end(): void;
}

const isText = (v: unknown): boolean => typeof v === "string" || typeof v === "number";
const textOf = (v: unknown): string => (isText(v) ? String(v) : "");

class TextPart implements Part {
  key: Key = undefined;
  first: Text;
  constructor(node: Text, private now: unknown) {
    this.first = node;
  }
  get last(): Node {
    return this.first;
  }
  patch(v: unknown): boolean {
    if (typeof v === "object" && v !== null) return false;
    if (v !== this.now) {
      this.first.data = textOf(v);
      this.now = v;
    }
    return true;
  }
  end(): void {}
}

/** A handler that can change without touching the page. */
class Handler {
  constructor(public f: ((e: Event) => void) | null | undefined) {}
  handleEvent(e: Event): void {
    this.f?.(e);
  }
}

class BlockPart implements Part {
  key: Key;
  private t: Template;
  private values: unknown[];
  /** For each hole: its part, its handler, or its element. */
  private holes: any[];
  private one: Node | null = null;
  private edges: [Part | Node, Part | Node] | null = null;

  constructor(b: Block, at: Cursor) {
    this.t = b.t;
    this.key = b.key;
    this.values = b.values;
    this.holes = new Array(b.values.length);
    if (at.hydrate) this.take(b.t.spec, at, true);
    else this.make(at);
  }

  get first(): Node {
    return this.one ?? edge(this.edges![0], true);
  }
  get last(): Node {
    return this.one ?? edge(this.edges![1], false);
  }

  private make(at: Cursor): void {
    const { root, at: nodes } = this.t.make();
    const { values, holes, t } = this;
    const outer: Node[] | null = root.nodeType === 11 ? [root.firstChild!, root.lastChild!] : null;
    const parts: (Part | null)[] = [null, null];
    for (let i = 0; i < nodes.length; i++) {
      const v = values[i], node = nodes[i];
      if (t.kinds[i] > TEXT) this.attr(i, node as HTMLElement, false);
      else if (typeof v !== "object" || v === null) {
        const s = textOf(v);
        if (s !== "") (node as Text).data = s;
        holes[i] = new TextPart(node as Text, v);
      } else {
        const c = new Cursor(node.parentNode!, node.previousSibling, false);
        holes[i] = part(v, c);
        node.parentNode!.removeChild(node);
      }
      if (outer !== null) { if (node === outer[0]) parts[0] = holes[i]; if (node === outer[1]) parts[1] = holes[i]; }
    }
    if (outer === null) this.one = root;
    else this.edges = [parts[0] ?? outer[0], parts[1] ?? outer[1]];
    const end = outer === null ? root : root.lastChild!;
    at.parent.insertBefore(root, at.next);
    at.prev = end;
  }

  /** The server's nodes, in the order it wrote them. */
  private take([tag, fixed, live, children]: Spec, at: Cursor, top: boolean): void {
    let inner = at;
    if (tag !== "") {
      const { el, found } = at.element(tag);
      if (top) this.one = el;
      if (!found) for (const name in fixed) el.setAttribute(name, fixed[name]);
      inner = new Cursor(el, null, found);
      for (const [, hole] of live) this.attr(hole, el, found);
    }
    let from: Part | Node | null = null, to: Part | Node | null = null;
    for (const c of children) {
      if (typeof c === "object") this.take(c, inner, false);
      else if (typeof c === "string") inner.text(c);
      else this.holes[c] = part(this.values[c], inner);
      if (tag === "") {
        to = typeof c === "number" ? this.holes[c] : inner.prev!;
        from ??= to;
      }
    }
    if (tag === "") this.edges = [from!, to!];
  }

  private attr(i: number, el: HTMLElement, found: boolean): void {
    const v = this.values[i], kind = this.t.kinds[i];
    if (kind === HANDLER) el.addEventListener(this.t.names[i].slice(2).toLowerCase(), (this.holes[i] = new Handler(v as any)));
    else if (kind === MODEL) bindModel(el as HTMLInputElement, v as any, found);
    else {
      this.holes[i] = el;
      if (!found && v != null && v !== false) setAttr(el, this.t.names[i], v);
    }
  }

  patch(v: unknown): boolean {
    if (!(v instanceof Block) || v.t !== this.t || v.key !== this.key) return false;
    const old = this.values, now = v.values, { kinds, names } = this.t;
    if (old === now) return true;
    this.values = now;
    for (let i = 0; i < now.length; i++) {
      const v = now[i];
      if (v === old[i]) continue;
      const kind = kinds[i];
      if (kind <= TEXT) this.holes[i] = patched(this.holes[i], v);
      else if (kind === HANDLER) this.holes[i].f = v;
      else if (kind !== MODEL) setAttr(this.holes[i], names[i], v);
    }
    return true;
  }

  end(): void {
    const { kinds } = this.t;
    for (let i = 0; i < kinds.length; i++) if (kinds[i] === 0) this.holes[i].end();
  }
}

const edge = (p: Part | Node, first: boolean): Node => (p instanceof Node ? p : first ? p.first : p.last);

/** The live props of a component: one object, whose fields the parent's render changes. */
class ChildPart implements Part {
  key: Key;
  private c: (props: any) => any;
  private props: Record<string, unknown>;
  private inner: Part | null = null;
  private effect: Effect | null = null;
  readonly own: Owner;

  constructor(v: Child, private at: Cursor) {
    this.key = v.key;
    this.c = v.c;
    this.props = v.props;
    const own = (this.own = new Owner(owner));
    const cx = new Cx(own);
    const made = build(() => owned(own, () => v.c(v.props)));
    // A component made by `component`: its setup; any other function gives JSX itself.
    if (!(made instanceof Setup)) {
      this.show(made);
      return;
    }
    const render = build(() => owned(own, () => made.run(v.props, cx)));
    const mark = cx.late.length > 0 && at.hydrate && at.next instanceof Comment ? at.next : null;
    if (mark !== null) at.prev = mark;
    const run = () => {
      const v = cx.ready() ? render() : null;
      build(() => owned(own, () => this.show(v)));
    };
    this.effect = new Effect(run, own.depth, true);
    if (mark !== null) {
      const end = at.next as Comment;
      at.prev = end;
      if (end.data === `/${mark.data}` && !cx.late.every((l) => l.there)) {
        // The late content is in the page now: taken over as the rest was.
        late.set(mark.data, () => {
          this.inner!.end();
          this.inner = null;
          this.at = new Cursor(mark.parentNode!, mark, true);
          this.effect!.go();
        });
      }
    }
  }

  private show(v: unknown): void {
    this.inner = this.inner === null ? part(v, this.at) : patched(this.inner, v);
  }

  get first(): Node {
    return this.inner!.first;
  }
  get last(): Node {
    return this.inner!.last;
  }

  patch(v: unknown): boolean {
    if (!(v instanceof Child) || v.c !== this.c || v.key !== this.key) return false;
    let same = true;
    for (const name in v.props) if (v.props[name] !== this.props[name]) { same = false; break; }
    if (same) return true;
    Object.assign(this.props, v.props);
    if (this.effect !== null) this.effect.go();
    else this.show(this.c(this.props));
    return true;
  }

  end(): void {
    this.own.end();
    this.effect?.end();
    this.inner!.end();
  }
}

class ListPart implements Part {
  key: Key = undefined;
  private rows: Part[];
  private old: unknown;
  constructor(v: unknown[], at: Cursor) {
    this.old = v;
    this.rows = v.map((x) => part(x, at));
    if (this.rows.length === 0) this.rows.push(new TextPart(at.put(new Text("")), null));
    check(v);
  }

  get first(): Node {
    return this.rows[0].first;
  }
  get last(): Node {
    return this.rows[this.rows.length - 1].last;
  }

  patch(v: unknown): boolean {
    if (!Array.isArray(v)) return false;
    if (v === this.old) return true;
    this.old = v;
    check(v);
    const old = this.rows;
    // The usual cases first: the same rows, more or fewer at the end.
    let same = 0;
    const both = Math.min(old.length, v.length);
    while (same < both && old[same].key === keyOf(v[same]) && old[same].patch(v[same])) same++;
    if (same === v.length && same === old.length) return true;
    const parent = old[0].first.parentNode!, end = this.last.nextSibling;
    const next = old.slice(0, same), was: number[] = [];
    const byKey = new Map<Key, number>();
    for (let i = same; i < old.length; i++) if (old[i].key !== undefined) byKey.set(old[i].key, i);
    const used = new Set<number>();
    const wanted: unknown[] = [];
    for (let i = same; i < v.length; i++) {
      const at = byKey.get(keyOf(v[i]));
      const row = at !== undefined && !used.has(at) && old[at].patch(v[i]) ? old[at] : null;
      if (row !== null) used.add(at!);
      was.push(row === null ? -1 : at!);
      next.push(row ?? (null as any));
      wanted.push(v[i]);
    }
    if (next.length === 0) {
      const only = this.first.previousSibling === null && end === null;
      for (const row of old) { row.end(); if (!only) removeNodes(row); }
      const empty = new Text("");
      if (only) parent.textContent = "";
      parent.insertBefore(empty, end);
      next.push(new TextPart(empty, null));
    } else {
      const gone: Part[] = [];
      for (let i = same; i < old.length; i++) if (!used.has(i)) gone.push(old[i]);
      const rows = next.slice(same);
      const seat = rows.map((r, i) => r ?? ({ first: null, last: null, i } as any));
      order(seat, was, parent, end, (s: any, i, before) => {
        const made = part(wanted[i], new Cursor(parent, before === null ? parent.lastChild : before.previousSibling, false));
        next[same + i] = made;
        s.first = made.first;
      });
      for (const row of gone) { row.end(); removeNodes(row); }
    }
    this.rows = next;
    return true;
  }

  end(): void {
    for (const row of this.rows) row.end();
  }
}

const keyOf = (v: unknown): Key => (v instanceof Block || v instanceof Child ? v.key : undefined);

function check(v: unknown[]): void {
  if (!__DEV__) return;
  const seen = new Set<Key>();
  for (const x of v) {
    const key = keyOf(x);
    if (x instanceof Block || x instanceof Child) {
      if (key === undefined) return console.error(new Error("A list has rows without a key: a row that moves is made anew and loses its state. Write <Row key={…} …/>."));
      if (seen.has(key)) return console.error(new Error(`Two rows of a list have the key ${key}.`));
      seen.add(key);
    }
  }
}

/** Puts `v` into the page. */
export function part(v: unknown, at: Cursor): Part {
  if (v instanceof Block) return new BlockPart(v, at);
  if (v instanceof Child) return new ChildPart(v, at);
  if (Array.isArray(v)) return new ListPart(v, at);
  return new TextPart(at.text(textOf(v)), v);
}

/** `p` showing `v`, or another part in its place. */
function patched(p: Part, v: unknown): Part {
  if (p.patch(v)) return p;
  const { first } = p;
  const made = part(v, new Cursor(first.parentNode!, first.previousSibling, false));
  p.end();
  removeNodes(p);
  return made;
}

function removeNodes(p: Row): void {
  const { last } = p, parent = last.parentNode!;
  for (let n = p.first; ; ) {
    const next = n.nextSibling!;
    parent.removeChild(n);
    if (n === last) return;
    n = next;
  }
}

/** What a component made by `component` gives where it stands: its setup, not run yet. */
export class Setup {
  constructor(readonly run: (props: any, cx: Cx) => () => unknown) {}
}
