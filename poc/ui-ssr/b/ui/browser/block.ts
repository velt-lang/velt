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
  constructor(readonly spec: Spec, readonly kinds: number[]) {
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
      this.effect = new Effect(guarded(owner, () => {
        const v = c(props);
        build(() => owned(this.own, () => this.show(v)));
      }), owner.depth, true, (e) => (props.render = e));
      return;
    }
    const own = (this.own = new Owner(owner));
    const cx = new Cx(own);
    const render = build(() => owned(own, () => setup(props, cx)));
    const mark = cx.late.length > 0 && at.hydrate && at.next instanceof Comment ? at.next : null;
    if (mark !== null) at.prev = mark;
    this.effect = new Effect(guarded(own, () => {
      const v = cx.ready() ? render() : null;
      build(() => owned(own, () => this.show(v)));
    }), own.depth, true, (e) => (props.render = e));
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

/** A component of the library with a part of its own. */
export function builtIn(part: new (v: Child, at: Cursor) => Part, more: object = {}): (props: any) => unknown {
  return Object.assign(() => null, { part }, more);
}

/** `run`, whose errors go to the nearest error scope that is already in the page. */
function guarded(by: Owner, run: () => void): () => void {
  let first = true;
  return () => {
    if (first) {
      first = false;
      return run(); // While it is placed, an error goes up to the scope that places it.
    }
    try {
      run();
    } catch (e) {
      for (let o: Owner | null = by; o !== null; o = o.outer) {
        const failed = scopes.get(o);
        if (failed !== undefined) return failed(e);
      }
      throw e;
    }
  };
}
const scopes = new WeakMap<Owner, (e: unknown) => void>();

export class ErrorPart implements Part {
  key: Key;
  private own: Owner;
  private inner!: Part;
  private failed = false;

  constructor(private v: Child, at: Cursor) {
    this.key = v.key;
    this.own = new Owner(owner);
    this.inner = this.place(at);
  }

  private place(at: Cursor): Part {
    const before = at.prev, { parent } = at;
    this.failed = false;
    const own = (this.own = new Owner(this.own.outer));
    scopes.set(own, (e) => this.fail(e));
    const mark = at.hydrate ? at.next : null;
    if (mark instanceof Comment && mark.data === "!") return this.takeFailed(at, mark);
    try {
      return owned(own, () => part(this.v.props.children, at));
    } catch (e) {
      // Nothing of the half stays, nor of what the server wrote for it.
      own.end();
      const stop = at.hydrate ? null : at.next;
      if (at.hydrate) while ((before === null ? parent.firstChild : before.nextSibling) !== null) parent.removeChild((before === null ? parent.firstChild : before.nextSibling)!);
      else while ((before === null ? parent.firstChild : before.nextSibling) !== stop) parent.removeChild((before === null ? parent.firstChild : before.nextSibling)!);
      at.prev = before;
      return this.fallback(e, new Cursor(parent, before, false), at);
    }
  }

  /** It failed on the server, which wrote the fallback between two marks: tried here beside the page. */
  private takeFailed(at: Cursor, mark: Comment): Part {
    const aside = document.createDocumentFragment(), { parent } = at;
    parent.removeChild(mark);
    let made: Part;
    let fits = false;
    try {
      made = owned(this.own, () => part(this.v.props.children, new Cursor(aside, null, false)));
      fits = true;
    } catch (e) {
      this.own.end();
      made = this.fallback(e, at);
    }
    for (let n = at.next; n !== null; n = at.next) {
      parent.removeChild(n);
      if (n instanceof Comment && n.data === "/!") break;
    }
    if (fits) {
      const { last } = made;
      parent.insertBefore(aside, at.next);
      at.prev = last;
    }
    return made;
  }

  private fallback(e: unknown, at: Cursor, outer?: Cursor): Part {
    this.failed = true;
    const message = e instanceof Error ? e.message : String(e);
    const made = owned(this.own, () => part((this.v.props.fallback as any)(message, () => this.retry()), at));
    if (outer !== undefined) outer.prev = at.prev;
    return made;
  }

  private swap(make: (at: Cursor) => Part): void {
    const old = this.inner, { first } = old;
    const at = new Cursor(first.parentNode!, first.previousSibling, false);
    old.end();
    this.own.end();
    this.inner = build(() => make(at));
    removeNodes(old);
  }
  private fail(e: unknown): void {
    this.swap((at) => this.fallback(e, at));
  }
  /** After what else the handler changed has reached the page. */
  private retry(): void {
    const { own } = this;
    queueMicrotask(() => { if (this.failed && this.own === own) this.swap((at) => this.place(at)); });
  }

  get first(): Node {
    return this.inner.first;
  }
  get last(): Node {
    return this.inner.last;
  }
  patch(v: unknown): boolean {
    if (!(v instanceof Child) || v.c !== this.v.c || v.key !== this.key) return false;
    this.v = v;
    if (!this.failed) {
      try {
        const now = owned(this.own, () => patched(this.inner, v.props.children));
        // A component below that failed has put the fallback here already.
        if (!this.failed) this.inner = now;
      } catch (e) {
        this.fail(e);
      }
    }
    return true;
  }
  end(): void {
    this.inner.end();
    this.own.end();
  }
}

export class PortalPart implements Part {
  key: Key;
  first: Node;
  private inner: Part;
  constructor(private v: Child, at: Cursor) {
    this.key = v.key;
    this.first = at.put(new Text(""));
    this.inner = part(v.props.children, new Cursor(document.body, document.body.lastChild, false));
  }
  get last(): Node {
    return this.first;
  }
  patch(v: unknown): boolean {
    if (!(v instanceof Child) || v.c !== this.v.c || v.key !== this.key) return false;
    this.inner = patched(this.inner, v.props.children);
    return true;
  }
  end(): void {
    this.inner.end();
    removeNodes(this.inner);
  }
}

class ListPart implements Part {
  key: Key = undefined;
  private rows: Part[];
  constructor(private old: unknown[], at: Cursor) {
    const v = old;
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
    if (!Array.isArray(v)) return false;
    this.old = v;
    check(v);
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

const keyOf = (v: unknown): Key => (v instanceof Child || v instanceof Block ? v.key : undefined);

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
  if (v instanceof Child) return (v.c as any).part === undefined ? new ChildPart(v, at) : new (v.c as any).part(v, at);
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
