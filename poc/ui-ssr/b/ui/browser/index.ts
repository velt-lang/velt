import { arrived, owner, page } from "../../../ui/browser/owner";
import { build, unread } from "../../../ui/browser/signal";
import { child, part } from "./core/block";
import { Cursor } from "./core/renderer";
import { page as renderer } from "./page";
import { Cx, late } from "./cx";
import type { Element } from "./jsx-runtime";

export { signal, computed, Signal, Computed } from "../../../ui/browser/signal";
export { Cx, Loaded } from "./cx";
export { raw, state } from "./state";
export * from "./more";
export type { Child, Element, UiEvent } from "./jsx-runtime";

/** `setup` runs once for each place the component stands in; the function it gives runs again when something it read changes. */
export function component<P = {}>(setup: (props: P, cx: Cx) => () => Element | string | number | null | undefined | false): (props: P) => Element {
  const c = () => null as unknown as Element;
  return Object.assign(c, { setup });
}

/** The value of this moment, for setup: it will not follow. */
export const untrack = <T>(read: () => T): T => unread(read);

/** Makes the server's page alive. */
export function hydrate(app: (props: {}) => Element, root: HTMLElement, setup?: (cx: Cx) => void): void {
  setup?.(new Cx(owner));
  build(() => part(child(app, {}), new Cursor(renderer, root, root.firstChild, true)));
  const put = page.late;
  if (put === undefined) return;
  page.late = (id) => {
    const key = String(id), then = late.get(key);
    late.delete(key);
    if (then === null) document.getElementById(`ui${id}`)?.remove();
    else put(id);
    // An error scope makes what is in it anew, which takes the values that came.
    if (key.startsWith("e")) then?.();
    arrived();
    if (!key.startsWith("e")) then?.();
  };
}

/** Makes a page in an empty `root`, or takes over what is there. */
export function mount(app: (props: {}) => Element, root: HTMLElement, take = false): void {
  build(() => part(child(app, {}), new Cursor(renderer, root, take ? root.firstChild : null, take)));
}
