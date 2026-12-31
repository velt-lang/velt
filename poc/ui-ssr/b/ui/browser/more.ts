// What only a page has: its inputs and the portal; and the scope for errors.

import { block, builtIn, type Child as Use, ElsewherePart, ErrorPart, template } from "./core/block";
import { Cursor } from "./core/renderer";
import { page } from "./page";
import type { Child, Element } from "./jsx-runtime";

interface Named {
  name?: string;
  class?: string;
}
/** Anything with a value that can be read and set: a signal, or a view of one. */
export interface Model<T> {
  value: T;
}

const ATTR = 2, MODEL = 4, ANY = 0;
const area = /* @__PURE__ */ template(["textarea", {}, [["name", 0], ["class", 1], ["model", 2]], []], [ATTR, ATTR, MODEL]);
export const TextArea = (p: Named & { model: Model<string> }): Element => block(area, [p.name, p.class, p.model]) as any;

const radio = /* @__PURE__ */ template(["input", { type: "radio" }, [["name", 0], ["class", 1], ["value", 2], ["model", 3]], []], [ATTR, ATTR, ATTR, MODEL]);
export const Radio = (p: Named & { model: Model<string>; value: string }): Element => block(radio, [p.name, p.class, p.value, p.model]) as any;

const tick = /* @__PURE__ */ template(["input", { type: "checkbox" }, [["name", 0], ["class", 1], ["value", 2], ["model", 3]], []], [ATTR, ATTR, ATTR, MODEL]);
/** One of several ticks that fill a list. (A tick for true or false is `<input type="checkbox" model={…} />`.) */
export const Tick = (p: Named & { model: Model<string[]>; value: string }): Element => block(tick, [p.name, p.class, p.value, p.model]) as any;

const select = /* @__PURE__ */ template(["select", {}, [["name", 1], ["class", 2], ["model", 3]], [0]], [ANY, ATTR, ATTR, MODEL]);
const option = /* @__PURE__ */ template(["option", {}, [["value", 0]], [1]], [ATTR, ANY]);
/** One choice of a list. */
export const Select = (p: Named & { model: Model<string>; options: { value: string; label: string }[] }): Element =>
  block(select, [p.options.map((o) => block(option, [o.value, o.label], o.value)), p.name, p.class, p.model]) as any;

/** A signal seen another way: `get` for the input, `set` for the signal. */
class View<A, B> implements Model<B> {
  constructor(private of: Model<A>, private get: (a: A) => B, private set: (b: B, old: A) => A) {}
  get value(): B {
    return this.get(this.of.value);
  }
  set value(b: B) {
    this.of.value = this.set(b, this.of.value);
  }
}
export const view = <A, B>(of: Model<A>, get: (a: A) => B, set: (b: B, old: A) => A): Model<B> => new View(of, get, set);
export const trimmed = (of: Model<string>): Model<string> => view(of, (s) => s, (s) => s.trim());
/** A number typed as text; what is no number leaves the old one. */
export const numeric = (of: Model<number>): Model<string> => view(of, (n) => String(n), (s, old) => (s.trim() === "" || Number.isNaN(Number(s)) ? old : Number(s)));

class PortalPart extends ElsewherePart {
  constructor(v: Use, at: Cursor) {
    super(v, at, new Cursor(page, document.body, null, false));
  }
}
/** `children` where the page's layout doesn't matter to it: at the end of the body. The server writes nothing. */
export const Portal: (p: { children: Child }) => Element = /* @__PURE__ */ builtIn(PortalPart) as any;

/** What fails in `children`, now or when it changes, shows `fallback` in its place. */
export const ErrorScope: (p: { fallback: (message: string, retry: () => void) => Element; children: Child }) => Element = /* @__PURE__ */ builtIn(ErrorPart) as any;
