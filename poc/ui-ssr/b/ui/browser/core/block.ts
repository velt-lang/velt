// Blocks: a render function runs again when a signal it read changes, and what it gives is
// compared value by value, never node by node. The same JSX place gives the same template, so
// only its holes can differ; a component whose props are the same isn't entered.

import { build, Effect, inBuild, readerNow, tell, track, type Readers } from "../../../../ui/browser/signal";
import { owned, Owner, owner } from "../../../../ui/browser/owner";
import { order, type Row } from "./order";
import { Cursor, shape, type Renderer, type Shape } from "./renderer";
import { Cx, late } from "../cx";

type N = any;
type R = Renderer<N>;

/** An element of a template: tag ("" for a fragment), fixed attributes, holes in attributes, children. */
type Spec = [tag: string, fixed: Record<string, string>, live: [name: string, hole: number][], children: (string | number | Spec)[]];
type Key = string | number | undefined;
declare const __DEV__: boolean;

const TEXT = 1, HANDLER = 3, MODEL = 4;

class Template {
  readonly still: Block;
  private made: Shape | null = null;
  /** For each hole, the way to its node (its element, or the text that stands for it). */
  private ways: number[][] = [];
  /** For a hole without a text to stand for it: how many nodes are before it in its parent. */
  private before: number[] = [];
  readonly names: string[] = [];
  constructor(readonly spec: Spec, readonly kinds: number[]) {
    this.still = new Block(this, [], undefined);
    this.name(spec);
  }

  private name([, , live, children]: Spec): void {
    for (const [name, hole] of live) this.names[hole] = name;
    for (const c of children) if (typeof c === "object") this.name(c);
  }

  /**
   * New nodes, and for each hole its element, the text that stands for it, or (`next` not
   * `undefined`) its parent and the node it comes before.
   */
  make(r: R, parent: N, values: unknown[]): { root: N; at: N[]; next: (N | null | undefined)[] } {
    this.made ??= this.shape(this.spec, [], values);
    const root = r.make(this.made, parent), next: (N | null | undefined)[] = [];
    const at = this.ways.map((way) => { let n = root; for (const i of way) n = child_(r, n, i)!; return n; });
    for (let i = 0; i < at.length; i++) next.push(this.before[i] === undefined ? undefined : child_(r, at[i], this.before[i]));
    return { root, at, next };
  }

  // A hole that holds a text in the first block made gets a text in the shape; one that holds
  // elements gets none.
  private shape([tag, fixed, live, children]: Spec, way: number[], values: unknown[]): Shape {
    const inner: (Shape | string)[] = [];
    for (const [, hole] of live) this.ways[hole] = way;
    for (const c of children) {
      if (typeof c === "number" && typeof values[c] === "object" && values[c] !== null) {
        this.ways[c] = way;
        this.before[c] = inner.length;
        continue;
      }
      if (typeof c === "number") this.ways[c] = [...way, inner.length];
      inner.push(typeof c === "object" ? this.shape(c, [...way, inner.length], values) : typeof c === "string" ? c : "");
    }
    return shape(tag, fixed, inner);
  }
}

function child_(r: R, parent: N, i: number): N | null {
  let n = r.first(parent);
  while (i-- > 0) n = r.next(n);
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

/** Something that is shown: it has at least one node. */
export abstract class Part implements Row<N> {
  key: Key = undefined;
  abstract get first(): N;
  abstract get last(): N;
  /** Takes over `v` if it is the same kind of thing; false: put another in its place. */
  abstract patch(v: unknown, r: R): boolean;
  /** Ends what is alive in it; its nodes are the caller's. */
  abstract end(): void;
}

const isText = (v: unknown): boolean => typeof v === "string" || typeof v === "number";
const textOf = (v: unknown): string => (isText(v) ? String(v) : "");

class TextPart extends Part {
  constructor(readonly node: N, private now: unknown) {
    super();
  }
  get first(): N {
    return this.node;
  }
  get last(): N {
    return this.node;
  }
  patch(v: unknown, r: R): boolean {
    if (typeof v === "object" && v !== null) return false;
    if (v !== this.now) {
      r.text(this.node, textOf(v));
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

class BlockPart extends Part {
  private t: Template;
  private values: unknown[];
  /** For each hole: its part, its handler, or its element. */
  private holes: any[];
  private one: N | null = null;
  private edges: [Part | N, Part | N] | null = null;

  constructor(b: Block, at: Cursor) {
    super();
    this.t = b.t;
    this.key = b.key;
    this.values = b.values;
    this.holes = new Array(b.values.length);
    if (at.hydrate) this.take(b.t.spec, at, true);
    else this.make(at);
  }

  get first(): N {
    return this.one ?? edge(this.edges![0], true);
  }
  get last(): N {
    return this.one ?? edge(this.edges![1], false);
  }

  private make(at: Cursor): void {
    const { values, holes, t } = this, { r, parent } = at;
    const { root, at: nodes, next } = t.make(r, parent, values);
    const whole = t.spec[0] !== "";
    // The edges of several nodes, before they are taken out of what holds them.
    const from = whole ? null : r.first(root);
    let to = from;
    if (!whole) for (let n = from; n !== null; n = r.next(n)) to = n;
    let inner = false;
    for (let i = 0; i < nodes.length; i++) {
      const v = values[i], node = nodes[i];
      if (t.kinds[i] > TEXT) this.attr(i, node, r, false);
      else if (typeof v !== "object" || v === null) {
        const s = textOf(v);
        if (next[i] === undefined) {
          if (s !== "") r.text(node, s);
          holes[i] = new TextPart(node, v);
        } else {
          const text = r.make(s, node);
          r.put(node, text, next[i]!);
          holes[i] = new TextPart(text, v);
        }
      } else inner = true;
    }
    // First into its place, then what is inside it: a tree that is put in whole is walked again at
    // every level above it.
    at.put(root);
    if (inner) {
      for (let i = 0; i < nodes.length; i++) {
        const v = values[i], node = nodes[i], before = next[i];
        if (holes[i] !== undefined || t.kinds[i] > TEXT) continue;
        // What stood beside others without a tag around them stands in `parent` now.
        if (before !== undefined) {
          const beside = node === root && !whole;
          holes[i] = part(v, new Cursor(r, beside ? parent : node, before ?? (beside ? at.next : null), false));
        } else {
          const own = r.parent(node);
          holes[i] = part(v, new Cursor(r, own, node, false));
          r.remove(own, node);
        }
      }
    }
    if (whole) this.one = root;
    else {
      const kids = t.spec[3], a = kids[0], b = kids[kids.length - 1];
      this.edges = [typeof a === "number" ? holes[a] : from!, typeof b === "number" ? holes[b] : to!];
    }
  }

  /** The nodes that are there, in the order the server wrote them. */
  private take([tag, fixed, live, children]: Spec, at: Cursor, top: boolean): N {
    let inner = at, el: N = null;
    if (tag !== "") {
      const got = at.element(tag);
      el = got.el;
      if (top) this.one = el;
      if (!got.found) for (const name in fixed) at.r.attr(el, name, fixed[name]);
      inner = new Cursor(at.r, el, got.found ? at.r.first(el) : null, got.found);
      for (const [, hole] of live) this.attr(hole, el, at.r, got.found);
    }
    let from: Part | N = null, to: Part | N = null;
    for (const c of children) {
      if (typeof c === "object") to = this.take(c, inner, false);
      else if (typeof c === "string") to = inner.text(c);
      else to = this.holes[c] = part(this.values[c], inner);
      from ??= to;
    }
    if (tag === "") this.edges = [from, to];
    return el;
  }

  private attr(i: number, el: N, r: R, found: boolean): void {
    const v = this.values[i], kind = this.t.kinds[i];
    if (kind === HANDLER) r.listen(el, this.t.names[i], (this.holes[i] = new Handler(v as any)));
    else if (kind === MODEL) r.model(el, v as any, found);
    else {
      this.holes[i] = el;
      if (!found && v != null && v !== false) r.attr(el, this.t.names[i], v);
    }
  }

  patch(v: unknown, r: R): boolean {
    if (!(v instanceof Block) || v.t !== this.t || v.key !== this.key) return false;
    const old = this.values, now = v.values, { kinds, names } = this.t;
    if (old === now) return true;
    this.values = now;
    for (let i = 0; i < now.length; i++) {
      const v = now[i];
      if (v === old[i]) continue;
      const kind = kinds[i];
      if (kind <= TEXT) this.holes[i] = patched(this.holes[i], v, r);
      else if (kind === HANDLER) this.holes[i].f = v;
      else if (kind !== MODEL) r.attr(this.holes[i], names[i], v);
    }
    return true;
  }

  end(): void {
    const { kinds } = this.t;
    for (let i = 0; i < kinds.length; i++) if (kinds[i] === 0) this.holes[i].end();
  }
}

const edge = (p: Part | N, first: boolean): N => (p instanceof Part ? (first ? p.first : p.last) : p);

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
class ChildPart extends Part {
  private c: any;
  private props: Props;
  private inner: Part | null = null;
  private effect: Effect;
  private own: Owner;
  private r: R;
  /** Of the late content that is waited for. */
  private mark: string | null = null;

  constructor(v: Child, private at: Cursor) {
    super();
    this.r = at.r;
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
    const id = cx.late.length > 0 ? at.mark : null, mark = id !== null ? at.skip() : null;
    this.effect = new Effect(guarded(own, () => {
      const v = cx.ready() ? render() : null;
      build(() => owned(own, () => this.show(v)));
    }), own.depth, true, (e) => (props.render = e));
    if (id !== null && at.mark === `/${id}`) {
      at.skip();
      if (!cx.late.every((l) => l.there)) {
        // The late content is in the page now: taken over as the rest was.
        this.mark = id;
        late.set(id, () => {
          this.inner!.end();
          this.inner = null;
          this.at = new Cursor(at.r, at.r.parent(mark), at.r.next(mark), true);
          this.effect.go();
        });
      }
    }
  }

  private show(v: unknown): void {
    this.inner = this.inner === null ? part(v, this.at) : patched(this.inner, v, this.r);
  }

  get first(): N {
    return this.inner!.first;
  }
  get last(): N {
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
    console.error(new Error(`The prop "${name}" of ${this.c.name || "a component"} has changed, but its setup read it once and keeps the first value. Read props.${name} in the render function or in a computed(); if the first value is meant, write untrack(() => props.${name}).`));
  }

  end(): void {
    gone(this.mark);
    if (this.c.setup !== undefined) this.own.end();
    this.effect.end();
    this.inner!.end();
  }
}

function gone(mark: string | null): void {
  if (mark !== null && late.has(mark)) late.set(mark, null);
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

export class ErrorPart extends Part {
  private own: Owner;
  private inner!: Part;
  private failed = false;
  private r: R;
  private mark: string | null = null;

  constructor(private v: Child, at: Cursor) {
    super();
    this.r = at.r;
    this.key = v.key;
    this.own = new Owner(owner);
    this.inner = this.take(at);
  }

  /** Where something in it is late, the server put marks around it: the fallback may come there. */
  private take(at: Cursor): Part {
    const id = at.mark;
    if (id === null || !id.startsWith("e")) return this.place(at);
    const mark = at.skip(), { r } = at;
    this.mark = id;
    late.set(id, () => {
      this.inner.end();
      this.own.end();
      this.inner = build(() => this.place(new Cursor(r, r.parent(mark), r.next(mark), true)));
    });
    const made = this.place(at);
    if (at.mark === `/${id}`) at.skip();
    return made;
  }

  private place(at: Cursor): Part {
    const { r, parent } = at;
    this.failed = false;
    const own = (this.own = new Owner(this.own.outer));
    scopes.set(own, (e) => this.fail(e));
    if (at.mark === "!") return this.takeFailed(at);
    const start = r.make("", parent), { next } = at;
    r.put(parent, start, next);
    try {
      return owned(own, () => part(this.v.props.children, at));
    } catch (e) {
      // Nothing of the half stays, nor of what the server wrote for it.
      own.end();
      if (at.hydrate) at.next = null;
      for (let n = r.next(start); n !== at.next; n = r.next(start)) r.remove(parent, n!);
      return this.fallback(e, new Cursor(r, parent, at.next, false));
    } finally {
      r.remove(parent, start);
    }
  }

  /** It failed on the server, which wrote the fallback between two marks: tried here beside the page. */
  private takeFailed(at: Cursor): Part {
    const { r, parent } = at, mark = at.skip(), aside = r.make(shape(""), parent);
    r.remove(parent, mark);
    let made: Part;
    let fits = false;
    try {
      made = owned(this.own, () => part(this.v.props.children, new Cursor(r, aside, null, false)));
      fits = true;
    } catch (e) {
      this.own.end();
      made = this.fallback(e, at);
    }
    while (at.next !== null) {
      const last = at.mark === "/!";
      r.remove(parent, at.skip());
      if (last) break;
    }
    if (fits) at.put(aside);
    return made;
  }

  private fallback(e: unknown, at: Cursor): Part {
    this.failed = true;
    const message = e instanceof Error ? e.message : String(e);
    return owned(this.own, () => part((this.v.props.fallback as any)(message, () => this.retry()), at));
  }

  private swap(make: (at: Cursor) => Part): void {
    const old = this.inner, { r } = this, { first } = old;
    const at = new Cursor(r, r.parent(first), first, false);
    old.end();
    this.own.end();
    this.inner = build(() => make(at));
    removeNodes(old, r);
  }
  private fail(e: unknown): void {
    this.swap((at) => this.fallback(e, at));
  }
  /** After what else the handler changed has reached the page. */
  private retry(): void {
    const { own } = this;
    queueMicrotask(() => { if (this.failed && this.own === own) this.swap((at) => this.place(at)); });
  }

  get first(): N {
    return this.inner.first;
  }
  get last(): N {
    return this.inner.last;
  }
  patch(v: unknown): boolean {
    if (!(v instanceof Child) || v.c !== this.v.c || v.key !== this.key) return false;
    this.v = v;
    if (!this.failed) {
      try {
        const now = owned(this.own, () => patched(this.inner, v.props.children, this.r));
        // A component below that failed has put the fallback here already.
        if (!this.failed) this.inner = now;
      } catch (e) {
        this.fail(e);
      }
    }
    return true;
  }
  end(): void {
    gone(this.mark);
    this.inner.end();
    this.own.end();
  }
}

export class ElsewherePart extends Part {
  private inner: Part;
  private node: N;
  private r: R;
  /** `to`: where the children go; at the place itself is an empty text. */
  constructor(private v: Child, at: Cursor, to: Cursor) {
    super();
    this.r = to.r;
    this.key = v.key;
    this.node = at.put(at.r.make("", at.parent));
    this.inner = part(v.props.children, to);
  }
  get first(): N {
    return this.node;
  }
  get last(): N {
    return this.node;
  }
  patch(v: unknown): boolean {
    if (!(v instanceof Child) || v.c !== this.v.c || v.key !== this.key) return false;
    this.inner = patched(this.inner, v.props.children, this.r);
    return true;
  }
  end(): void {
    this.inner.end();
    removeNodes(this.inner, this.r);
  }
}

class ListPart extends Part {
  private rows: Part[];
  constructor(private old: unknown[], at: Cursor) {
    super();
    const v = old;
    this.rows = v.map((x) => part(x, at));
    if (this.rows.length === 0) this.rows.push(new TextPart(at.text(""), null));
    check(v);
  }

  get first(): N {
    return this.rows[0].first;
  }
  get last(): N {
    return this.rows[this.rows.length - 1].last;
  }

  patch(v: unknown, r: R): boolean {
    if (v === this.old) return true;
    if (!Array.isArray(v)) return false;
    this.old = v;
    check(v);
    const old = this.rows;
    // The usual cases first: the same rows, more or fewer at the end.
    let same = 0;
    const both = Math.min(old.length, v.length);
    while (same < both && old[same].key === keyOf(v[same]) && old[same].patch(v[same], r)) same++;
    if (same === v.length && same === old.length) return true;
    const parent = r.parent(old[0].first), end = r.next(this.last);
    // And the same at the end.
    let tail = 0;
    while (tail < both - same && old[old.length - 1 - tail].key === keyOf(v[v.length - 1 - tail]) && old[old.length - 1 - tail].patch(v[v.length - 1 - tail], r)) tail++;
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
      const row = at !== undefined && used[at] === 0 && old[at].patch(wanted[i], r) ? old[at] : null;
      if (row !== null) used[at!] = 1;
      was.push(row === null ? -1 : at!);
      next.push(row ?? (null as any));
    }
    if (v.length === 0) {
      const only = end === null && r.first(parent) === this.first;
      for (const row of old) { row.end(); if (!only) removeNodes(row, r); }
      const empty = r.make("", parent);
      if (only) r.empty(parent);
      r.put(parent, empty, end);
      next.push(new TextPart(empty, null));
    } else {
      const gone: Part[] = [];
      for (let i = same; i < stop; i++) if (used[i] === 0) gone.push(old[i]);
      const rows = next.slice(same);
      const seat = rows.map((r, i) => r ?? ({ first: null, last: null, i } as any));
      order(r, seat, was, parent, tail > 0 ? old[stop].first : end, (s: any, i, before) => {
        const made = part(wanted[i], new Cursor(r, parent, before, false));
        next[same + i] = made;
        s.first = made.first;
      });
      for (const row of gone) { row.end(); removeNodes(row, r); }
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
export function patched(p: Part, v: unknown, r: R): Part {
  if (p.patch(v, r)) return p;
  const { first } = p;
  const made = part(v, new Cursor(r, r.parent(first), first, false));
  p.end();
  removeNodes(p, r);
  return made;
}

function removeNodes(p: Part, r: R): void {
  const { last } = p, parent = r.parent(last);
  for (let n = p.first; ; ) {
    const next = r.next(n);
    r.remove(parent, n);
    if (n === last) return;
    n = next;
  }
}
