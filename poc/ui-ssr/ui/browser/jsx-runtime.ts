// The automatic JSX runtime (TypeScript's react-jsx) of the browser: elements are descriptions
// that `place` (place.ts) puts into the page, or finds there.

import type { Computed, Signal } from "./signal";
import type { Cx } from "./owner";
import type { Cursor } from "./place";

export class Tag {
  constructor(readonly name: string, readonly props: Record<string, any>) {}
}
/** A component that takes a `Cx`. */
export class Call {
  constructor(readonly run: (cx: Cx) => Child) {}
}
/** A part that places itself (For, Show, Await). */
export class Region {
  constructor(readonly place: (at: Cursor) => void) {}
}

export type Element = Tag | Call | Region | Child[];
type Live<T> = Signal<T> | Computed<T>;
export type Child = Element | string | number | boolean | null | undefined | Live<string> | Live<number> | (() => string);

export interface UiEvent {
  readonly currentTarget: { value: string; checked: boolean };
  preventDefault(): void;
}
type Handler = (e: UiEvent) => void | Promise<void>;
interface Attrs {
  children?: Child | Child[];
  class?: string | Live<string>;
  hidden?: boolean | Live<boolean>;
  disabled?: boolean | Live<boolean>;
  model?: Signal<string>;
  onClick?: Handler;
  onInput?: Handler;
  onSubmit?: Handler;
  [name: string]: unknown;
}

export namespace JSX {
  export type Element = Tag | Call | Region | Child[];
  export interface ElementChildrenAttribute {
    children: {};
  }
  export interface IntrinsicElements {
    [tag: string]: Attrs;
  }
}

export function jsx(type: string | ((props: any) => Element), props: Record<string, any>): Element {
  return typeof type === "function" ? type(props) : new Tag(type, props);
}
export { jsx as jsxs };
export const Fragment = (props: { children?: Child | Child[] }): Element => [props.children as Child];
export const component = (run: (cx: Cx) => Element): Element => new Call(run);
