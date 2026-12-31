// Puts JSX into the page. While hydrating, the server's nodes are taken instead of made: the walk
// meets them in the order the server wrote them, so the HTML needs no marks. Text that the parser
// joined is split again, and a region puts an empty text node before and after itself.

import { build, Computed, Signal } from "./signal";
import { Cx, effect, owned, Owner, owner } from "./owner";
import { Call, Region, Tag, type Child } from "./jsx-runtime";

/** A place in the page: after `prev` in `parent`. */
export class Cursor {
  constructor(readonly parent: Node, public prev: Node | null, public hydrate: boolean) {}

  get next(): Node | null {
    return this.prev === null ? this.parent.firstChild : this.prev.nextSibling;
  }

  put<N extends Node>(node: N): N {
    this.parent.insertBefore(node, this.next);
    this.prev = node;
    return node;
  }

  text(s: string): Text {
    const next = this.hydrate ? this.next : null;
    if (next instanceof Text && s !== "") {
      if (next.data.startsWith(s)) {
        if (next.data.length > s.length) next.splitText(s.length);
      } else {
        differs(next, s);
        next.data = s;
      }
      this.prev = next;
      return next;
    }
    return this.put(new Text(s));
  }

  element(name: string): { el: HTMLElement; found: boolean } {
    const next = this.hydrate ? this.next : null;
    if (next instanceof HTMLElement && next.localName === name) {
      this.prev = next;
      return { el: next, found: true };
    }
    if (this.hydrate) differs(next, `<${name}>`);
    return { el: this.put(document.createElement(name)), found: false };
  }
}

function differs(found: Node | null, wanted: string): void {
  console.warn("hydration: the page has", found, "where the app makes", wanted);
}

export function place(child: Child, at: Cursor): void {
  if (child == null || typeof child === "boolean") return;
  if (typeof child === "string" || typeof child === "number") {
    at.text(String(child));
  } else if (Array.isArray(child)) {
    for (const c of child) place(c, at);
  } else if (child instanceof Tag) {
    placeTag(child, at);
  } else if (child instanceof Call) {
    const own = new Owner(owner);
    owned(own, () => place(child.run(new Cx(own)), at));
  } else if (child instanceof Region) {
    child.place(at);
  } else {
    const read = typeof child === "function" ? child : () => String(child.value);
    let node: Text | null = null;
    effect(() => {
      const s = read();
      if (node === null) node = at.text(s);
      else if (node.data !== s) node.data = s;
    });
  }
}

function placeTag(tag: Tag, at: Cursor): void {
  const { el, found } = at.element(tag.name);
  const { children, ...attrs } = tag.props;
  place(children, new Cursor(el, null, found));
  for (const name in attrs) {
    const value = attrs[name];
    if (name === "model") bindModel(el as HTMLInputElement, value, found);
    else if (typeof value === "function") el.addEventListener(name.slice(2).toLowerCase(), value);
    else if (value instanceof Signal || value instanceof Computed) effect(() => setAttr(el, name, value.value));
    else if (!found) setAttr(el, name, value);
  }
}

export function bindModel(el: HTMLInputElement, model: Signal<string>, found: boolean): void {
  const by = owner;
  const show = () => effect(() => {
    if (el.value !== model.value) el.value = model.value;
  });
  if (!found) show();
  else {
    // What was typed before the page came alive counts, once the whole page is taken over.
    queueMicrotask(() => {
      model.value = el.value;
      owned(by, show);
    });
  }
  el.addEventListener("input", () => (model.value = el.value));
}

export function setAttr(el: HTMLElement, name: string, value: unknown): void {
  if (value == null || value === false) el.removeAttribute(name);
  else if (typeof value === "object") Object.assign(el.style, value);
  else el.setAttribute(name, value === true ? "" : String(value));
}

/** The nodes something was placed as, from `first` to `last`. */
export interface Placed {
  first: Node;
  last: Node;
  own: Owner;
}

/** Places what `make` gives, with an owner of its own. */
export function placeOwned(make: () => Child, at: Cursor): Placed {
  const before = at.prev;
  const own = new Owner(owner);
  owned(own, () => place(make(), at));
  if (at.prev === before) at.put(new Text(""));
  return { first: before === null ? at.parent.firstChild! : before.nextSibling!, last: at.prev!, own };
}

export function removePlaced(p: Placed): void {
  p.own.end();
  removeRange(p.first, p.last);
}

export function removeRange(first: Node, last: Node): void {
  while (first !== last) {
    const next = first.nextSibling!;
    first.parentNode!.removeChild(first);
    first = next;
  }
  last.parentNode!.removeChild(last);
}
