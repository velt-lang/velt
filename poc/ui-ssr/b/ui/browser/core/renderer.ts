// What a renderer is: eleven functions on nodes only it knows. A page's are in ../page.ts.

/** The part of JSX that never changes. A text is a string; `tag` is "" for several nodes without one around them. */
export interface Shape {
  readonly tag: string;
  readonly fixed: Record<string, string>;
  readonly children: (Shape | string)[];
  /** For the renderer: it may keep what it made once, and copy it. */
  kept: unknown;
}

export interface Renderer<N> {
  /** New nodes, for a place in `parent`: what `svg` is around it matters in a page. */
  make(shape: Shape | string, parent: N): N;
  first(node: N): N | null;
  next(node: N): N | null;
  parent(node: N): N;
  text(node: N, s: string): void;
  attr(node: N, name: string, value: unknown): void;
  /** `to.handleEvent` for the event `name` as it is written, "onClick". */
  listen(node: N, name: string, to: { handleEvent(e: any): void }): void;
  /** Two ways between an input and `model.value`; `found`: the node was there and may have been used. */
  model(node: N, model: { value: any }, found: boolean): void;
  /** Puts `node`, new or from elsewhere in `parent`, before `before` (null: last). All of its nodes, when it is a shape without a tag. */
  put(parent: N, node: N, before: N | null): void;
  remove(parent: N, node: N): void;
  /** Takes away all that is in `parent`. */
  empty(parent: N): void;
  /** For a page that is there already; a renderer without one leaves it out. */
  readonly found?: Found<N>;
}

export interface Found<N> {
  /** The tag of an element, "" for anything else. */
  tag(node: N): string;
  /** The text of a text node, else null. */
  text(node: N): string | null;
  /** The text of a mark the server wrote, else null. */
  mark(node: N): string | null;
  /** Keeps `length` characters in the node, the rest in a new one after it. */
  split(node: N, length: number): void;
  differs(found: N | null, wanted: string): void;
}

export const shape = (tag: string, fixed: Record<string, string> = {}, children: (Shape | string)[] = []): Shape => ({ tag, fixed, children, kept: null });

/** A place: before `next` in `parent`. While a page is taken over (`hydrate`), `next` is the node to take. */
export class Cursor<N = any> {
  constructor(readonly r: Renderer<N>, readonly parent: N, public next: N | null, public hydrate: boolean) {}

  put(node: N): N {
    this.r.put(this.parent, node, this.next);
    return node;
  }

  private took(node: N): N {
    this.next = this.r.next(node);
    return node;
  }

  text(s: string): N {
    const { r, next } = this;
    if (this.hydrate && next !== null && s !== "") {
      const there = r.found!.text(next);
      if (there !== null) {
        if (!there.startsWith(s)) {
          r.found!.differs(next, s);
          r.text(next, s);
        } else if (there.length > s.length) r.found!.split(next, s.length);
        return this.took(next);
      }
    }
    return this.put(r.make(s, this.parent));
  }

  element(tag: string): { el: N; found: boolean } {
    const { r, next } = this;
    if (this.hydrate) {
      if (next !== null && r.found!.tag(next) === tag) return { el: this.took(next), found: true };
      r.found!.differs(next, `<${tag}>`);
    }
    return { el: this.put(r.make(shape(tag), this.parent)), found: false };
  }

  /** The text of the server's mark that is next, else null. */
  get mark(): string | null {
    return this.hydrate && this.next !== null ? this.r.found!.mark(this.next) : null;
  }
  /** Goes past the next node. */
  skip(): N {
    return this.took(this.next!);
  }
}
