// A renderer whose nodes are plain objects.
import type { Renderer, Shape } from "../../b/ui/browser/core/renderer";

export class Elsewhere {
  kids: Elsewhere[] = [];
  parent: Elsewhere | null = null;
  attrs = new Map<string, unknown>();
  constructor(readonly tag: string, public words: string) {}
}

const make = (shape: Shape | string): Elsewhere => {
  if (typeof shape === "string") return new Elsewhere("", shape);
  const e = new Elsewhere(shape.tag, "");
  for (const c of shape.children) elsewhere.put(e, make(c), null);
  return e;
};
export const elsewhere: Renderer<Elsewhere> = {
  make,
  first: (e) => e.kids[0] ?? null,
  next: (e) => e.parent?.kids[e.parent.kids.indexOf(e) + 1] ?? null,
  parent: (e) => e.parent!,
  text(e, s) { e.words = s; },
  attr(e, name, value) { e.attrs.set(name, value); },
  listen(e, name, to) { e.attrs.set(name, to); },
  model(e, model) { e.attrs.set("model", model); },
  put(parent, e, before) {
    if (e.parent !== null) elsewhere.remove(e.parent, e);
    parent.kids.splice(before === null ? parent.kids.length : parent.kids.indexOf(before), 0, e);
    e.parent = parent;
  },
  remove(parent, e) {
    parent.kids.splice(parent.kids.indexOf(e), 1);
    e.parent = null;
  },
  empty(parent) { parent.kids = []; },
};
