// Blocks: a render function runs again when a signal it read changes, and what it gives is
// compared value by value, never node by node. The same JSX place gives the same template, so
// only its holes can differ; a component whose props are the same isn't entered.

import { build, Effect, inBuild, readerNow, tell, track, type Readers } from "../../../ui/browser/signal";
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
  constructor(readonly spec: Spec, readonly kinds: number[], readonly live: readonly number[]) {
    this.still = new Block(this, [], undefined);
    this.name(spec);
  }

  private name([, , live, children]: Spec): void {
    for (const [name, hole] of live) this.names[hole] = name;
    for (const c of children) if (typeof c === "object") this.name(c);
  }

  /** For a hole without a text to stand for it: how many nodes are before it in its parent. */
  private before: number[] = [];

  /**
   * New nodes, and for each hole its element, the text that stands for it, or (`next` not
   * `undefined`) its parent and the node it comes before.
   */
  make(values: unknown[]): { root: Node; at: Node[]; next: (Node | null | undefined)[] } {
    if (this.made === null) this.made = this.first(this.spec, [], values);
    const root = this.made.cloneNode(true), next: (Node | null | undefined)[] = [];
    const at = this.ways.map((way) => { let n = root; for (const i of way) n = child_(n, i)!; return n; });
    for (let i = 0; i < at.length; i++) next.push(this.before[i] === undefined ? undefined : child_(at[i], this.before[i]));
    return { root, at, next };
  }

  // A hole that holds a text in the first block made gets a text node of the template; one that
  // holds elements gets none.
  private first([tag, fixed, live, children]: Spec, way: number[], values: unknown[]): Node {
    const el = tag === "" ? document.createDocumentFragment() : document.createElement(tag);
    for (const name in fixed) (el as Element).setAttribute(name, fixed[name]);
    for (const [, hole] of live) this.ways[hole] = way;
    let n = 0;
    for (const c of children) {
      if (typeof c === "number" && typeof values[c] === "object" && values[c] !== null) {
        this.ways[c] = way;
        this.before[c] = n;
        continue;
      }
      if (typeof c === "number") this.ways[c] = [...way, n];
      el.appendChild(typeof c === "object" ? this.first(c, [...way, n], values) : new Text(typeof c === "string" ? c : ""));
      n++;
    }
    return el;
  }
}

function child_(parent: Node, i: number): Node | null {
  let n = parent.firstChild;
  while (i-- > 0) n = n!.nextSibling;
  return n;
}

/** What JSX of elements gives: which template, and the values of its holes. */
export class Block {
  constructor(readonly t: Template, readonly values: unknown[], readonly key: Key) {}
}
/** What JSX of a component gives. */
export class Child {
  constructor(readonly c: (props: any) => any, readonly props: Record<string, unknown>, readonly key: Key) {}
}
export const template = (spec: Spec, kinds: number[], live: number[] = none): Template => new Template(spec, kinds, live);
const none: number[] = [];
export const block = (t: Template, values: unknown[], key?: Key): Block => new Block(t, values, key);
export const child = (c: any, props: Record<string, unknown>, key?: Key): Child => new Child(c, props, key);

/** A list whose rows are made one by one, when they are needed (transform.mjs `each`). */
class Each {
  constructor(readonly items: readonly any[], readonly keyOf: (x: any) => Key, readonly rowOf: (x: any) => unknown, readonly deps: unknown[]) {}
}
export function each(items: any, keyOf: (x: any) => Key, rowOf: (x: any) => unknown, deps: unknown[]): unknown {
  return Array.isArray(items) ? new Each(items, keyOf, rowOf, deps) : items.map(rowOf);
}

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
    if (b.t.live.length > 0) this.start(b);
    if (at.hydrate) this.take(b.t.spec, at, true);
    else this.make(at);
  }

  /** The live holes: each value is read by an effect of its own, which shows it again. */
  private lives: Effect[] | null = null;
  private start(b: Block): void {
    this.values = b.values.slice();
    this.reads = b.values;
    this.lives = b.t.live.map((i) => {
      let shown = false;
      return new Effect(() => {
        const v = (this.reads![i] as () => unknown)();
        if (shown && v !== this.values[i]) this.set(i, v);
        this.values[i] = v;
        shown = true;
      }, owner.depth + 1, true);
    });
  }
  private reads: unknown[] | null = null;

  private set(i: number, v: unknown): void {
    const kind = this.t.kinds[i];
    if (kind <= TEXT) this.holes[i] = build(() => patched(this.holes[i], v));
    else setAttr(this.holes[i], this.t.names[i], v);
  }

  get first(): Node {
    return this.one ?? edge(this.edges![0], true);
  }
  get last(): Node {
    return this.one ?? edge(this.edges![1], false);
  }

  private make(at: Cursor): void {
    const { values, holes, t } = this;
    const { root, at: nodes, next } = t.make(values);
    const whole = root.nodeType !== 11;
    // The edges of a fragment, before the page takes its nodes out of it.
    const [from, to] = [root.firstChild, root.lastChild];
    let inner = false;
    for (let i = 0; i < nodes.length; i++) {
      const v = values[i], node = nodes[i];
      if (t.kinds[i] > TEXT) this.attr(i, node as HTMLElement, false);
      else if (typeof v !== "object" || v === null) {
        const text = next[i] === undefined ? (node as Text) : node.insertBefore(new Text(""), next[i]!);
        const s = textOf(v);
        if (s !== "") text.data = s;
        holes[i] = new TextPart(text, v);
      } else inner = true;
    }
    // First into the page, then what is inside it: a tree that is put in whole is walked again at
    // every level above it.
    const parent = at.parent;
    if (whole) parent.insertBefore(root, at.next);
    const stay = whole ? null : at.next;
    if (!whole) parent.insertBefore(root, stay);
    if (inner) {
      for (let i = 0; i < nodes.length; i++) {
        const v = values[i], node = nodes[i];
        if (holes[i] !== undefined || t.kinds[i] > TEXT) continue;
        const next_ = next[i];
        // What stood in the fragment itself stands in the page's parent now.
        const own = node === root && !whole ? parent : next_ === undefined ? node.parentNode! : node;
        if (next_ !== undefined) {
          const end = next_ ?? (own === parent && !whole ? stay : null);
          holes[i] = part(v, new Cursor(own, end === null ? own.lastChild : end.previousSibling, false));
        } else {
          holes[i] = part(v, new Cursor(own, node.previousSibling, false));
          own.removeChild(node);
        }
      }
    }
    if (whole) this.one = at.prev = root;
    else {
      const kids = t.spec[3], a = kids[0], b = kids[kids.length - 1];
      this.edges = [typeof a === "number" ? holes[a] : from!, typeof b === "number" ? holes[b] : to!];
      at.prev = stay === null ? parent.lastChild : stay.previousSibling;
    }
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
    if (this.lives !== null) return this.again(now);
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

  private again(now: unknown[]): boolean {
    this.reads = now;
    const { live, kinds } = this.t;
    let k = 0;
    for (let i = 0; i < now.length; i++) {
      if (live[k] === i) this.lives![k++].go();
      else if (now[i] !== this.values[i]) {
        if (kinds[i] === HANDLER) this.holes[i].f = now[i];
        else if (kinds[i] !== MODEL) this.set(i, now[i]);
        this.values[i] = now[i];
      }
    }
    return true;
  }

  end(): void {
    if (this.lives !== null) for (const e of this.lives) e.end();
    const { kinds } = this.t;
    for (let i = 0; i < kinds.length; i++) if (kinds[i] === 0) this.holes[i].end();
  }
}

const edge = (p: Part | Node, first: boolean): Node => (p instanceof Node ? p : first ? p.first : p.last);

/**
 * The props a component sees: one object for its whole life, whose fields are what the parent's
 * last render gave. The render function runs anyway when one changes; a `computed` or an effect
 * made in setup that reads one is told too.
 */
class Props {
  readers: Readers | null = null;
  /** In development: what setup took out, and whether it was said. */
  taken: Set<string> | null = null;
  constructor(public now: Record<string, unknown>, public render: Effect | null) {}
}
type PropsClass = { new (now: Record<string, unknown>): Props; names: Set<string> };

function propsClass(): PropsClass {
  return class extends Props {
    static names = new Set<string>();
    constructor(now: Record<string, unknown>) {
      super(now, null);
    }
  };
}

function fieldsOf(c: PropsClass, props: Record<string, unknown>): void {
  for (const name in props) {
    if (c.names.has(name)) continue;
    c.names.add(name);
    Object.defineProperty(c.prototype, name, {
      get(this: Props) {
        const who = readerNow();
        if (who !== null && who !== this.render) this.readers = track(this.readers);
        if (__DEV__ && inBuild()) (this.taken ??= new Set()).add(name);
        return this.now[name];
      },
    });
  }
}

/** A component in the page: made by `component` (setup and render function) or a plain function. */
class ChildPart implements Part {
  key: Key;
  private c: any;
  private props: Props;
  private inner: Part | null = null;
  private effect: Effect;
  private own: Owner;

  constructor(v: Child, private at: Cursor) {
    const c = (this.c = v.c as any);
    this.key = v.key;
    const Class: PropsClass = (c.props ??= propsClass());
    fieldsOf(Class, v.props);
    const props = (this.props = new Class(v.props));
    const setup = c.setup as ((props: any, cx: Cx) => () => unknown) | undefined;
    if (setup === undefined) {
      this.own = owner;
      this.effect = new Effect(() => {
        const v = c(props);
        build(() => owned(this.own, () => this.show(v)));
      }, owner.depth, true, (e) => (props.render = e));
      return;
    }
    const own = (this.own = new Owner(owner));
    const cx = new Cx(own);
    const render = build(() => owned(own, () => setup(props, cx)));
    const mark = cx.late.length > 0 && at.hydrate && at.next instanceof Comment ? at.next : null;
    if (mark !== null) at.prev = mark;
    this.effect = new Effect(() => {
      const v = cx.ready() ? render() : null;
      build(() => owned(own, () => this.show(v)));
    }, own.depth, true, (e) => (props.render = e));
    if (mark !== null) {
      const end = at.next as Comment;
      at.prev = end;
      if (end.data === `/${mark.data}` && !cx.late.every((l) => l.there)) {
        // The late content is in the page now: taken over as the rest was.
        late.set(mark.data, () => {
          this.inner!.end();
          this.inner = null;
          this.at = new Cursor(mark.parentNode!, mark, true);
          this.effect.go();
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
    if (v instanceof Stands) return v.row === this;
    if (!(v instanceof Child) || v.c !== this.c || v.key !== this.key) return false;
    const { props } = this, old = props.now, now = v.props;
    let same = true;
    for (const name in now) if (now[name] !== old[name]) { same = false; if (__DEV__) this.tookOut(name); else break; }
    if (same) return true;
    fieldsOf(this.c.props, now);
    props.now = now;
    tell(props.readers);
    this.effect.go();
    return true;
  }

  private tookOut(name: string): void {
    if (!this.props.taken?.delete(name)) return;
    console.error(new Error(`The prop "${name}" of ${this.c.name || "a component"} has changed, but its setup read it once and keeps the first value. Read props.${name} in the render function or in a computed(); if the first value is meant, write first(() => props.${name}).`));
  }

  end(): void {
    if (this.c.setup !== undefined) this.own.end();
    this.effect.end();
    this.inner!.end();
  }
}

class ListPart implements Part {
  key: Key = undefined;
  private rows: Part[];
  constructor(private old: unknown[] | Each, at: Cursor) {
    const v = old instanceof Each ? old.items.map(old.rowOf) : old;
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
    if (v === this.old) return true;
    if (v instanceof Each) return this.old instanceof Each && this.patchEach(v, this.old);
    if (!Array.isArray(v) || this.old instanceof Each) return false;
    this.old = v;
    check(v);
    return this.to(v);
  }

  /** Rows whose item is the same object stand as they are, and only the others are made. */
  private patchEach(v: Each, was: Each): boolean {
    this.old = v;
    let same = v.deps.length === was.deps.length;
    for (let i = 0; same && i < v.deps.length; i++) same = v.deps[i] === was.deps[i];
    const a = was.items, b = v.items, rows = this.rows;
    if (same && a.length === b.length && b.length > 0) {
      // The usual change: some items are others, all rows stay in place.
      let moved = false;
      for (let i = 0; i < b.length; i++) {
        if (a[i] === b[i]) continue;
        if (rows[i].key !== v.keyOf(b[i]) || !rows[i].patch(v.rowOf(b[i]))) { moved = true; break; }
      }
      if (!moved) return true;
    }
    // A row that stands is told apart by itself: nothing is made for it.
    const kept = new Map<Key, number>();
    let first = 0;
    while (same && first < a.length && first < b.length && a[first] === b[first]) first++;
    for (let i = first; i < a.length; i++) kept.set(rows[i].key, i);
    const next: unknown[] = new Array(b.length);
    for (let i = 0; i < b.length; i++) {
      const at = i < first ? i : same ? kept.get(v.keyOf(b[i])) : undefined;
      next[i] = at !== undefined && a[at] === b[i] ? new Stands(rows[at]) : v.rowOf(b[i]);
    }
    check(next);
    return this.to(next);
  }

  private to(v: unknown[]): boolean {
    const old = this.rows;
    // The usual cases first: the same rows, more or fewer at the end.
    let same = 0;
    const both = Math.min(old.length, v.length);
    while (same < both && old[same].key === keyOf(v[same]) && old[same].patch(v[same])) same++;
    if (same === v.length && same === old.length) return true;
    const parent = old[0].first.parentNode!, end = this.last.nextSibling;
    // And the same at the end.
    let tail = 0;
    while (tail < both - same && old[old.length - 1 - tail].key === keyOf(v[v.length - 1 - tail]) && old[old.length - 1 - tail].patch(v[v.length - 1 - tail])) tail++;
    const next = old.slice(0, same), was: number[] = [];
    const wanted = v.slice(same, v.length - tail), stop = old.length - tail;
    const used = new Uint8Array(old.length);
    let byKey: Map<Key, number> | null = null;
    for (let i = 0; i < wanted.length; i++) {
      const key = keyOf(wanted[i]);
      // Most rows are where they were.
      let at: number | undefined = same + i;
      if (at >= stop || old[at].key !== key) {
        if (byKey === null) {
          byKey = new Map();
          for (let k = same; k < stop; k++) if (old[k].key !== undefined && (k - same >= wanted.length || old[k].key !== keyOf(wanted[k - same]))) byKey.set(old[k].key, k);
        }
        at = byKey.get(key);
      }
      const row = at !== undefined && used[at] === 0 && old[at].patch(wanted[i]) ? old[at] : null;
      if (row !== null) used[at!] = 1;
      was.push(row === null ? -1 : at!);
      next.push(row ?? (null as any));
    }
    if (v.length === 0) {
      const only = this.first.previousSibling === null && end === null;
      for (const row of old) { row.end(); if (!only) removeNodes(row); }
      const empty = new Text("");
      if (only) parent.textContent = "";
      parent.insertBefore(empty, end);
      next.push(new TextPart(empty, null));
    } else {
      const gone: Part[] = [];
      for (let i = same; i < stop; i++) if (used[i] === 0) gone.push(old[i]);
      const rows = next.slice(same);
      const seat = rows.map((r, i) => r ?? ({ first: null, last: null, i } as any));
      order(seat, was, parent, tail > 0 ? old[stop].first : end, (s: any, i, before) => {
        const made = part(wanted[i], new Cursor(parent, before === null ? parent.lastChild : before.previousSibling, false));
        next[same + i] = made;
        s.first = made.first;
      });
      for (const row of gone) { row.end(); removeNodes(row); }
      for (let i = stop; i < old.length; i++) next.push(old[i]);
    }
    this.rows = next;
    return true;
  }

  end(): void {
    for (const row of this.rows) row.end();
  }
}

/** A row of an `Each` that needs nothing. */
class Stands {
  readonly key: Key;
  constructor(readonly row: Part) {
    this.key = row.key;
  }
}
const keyOf = (v: unknown): Key => (v instanceof Child || v instanceof Block || v instanceof Stands ? v.key : undefined);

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
  if (Array.isArray(v) || v instanceof Each) return new ListPart(v, at);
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
