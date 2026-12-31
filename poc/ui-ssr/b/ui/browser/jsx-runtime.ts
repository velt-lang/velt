// The types of JSX, for tsc; the code is the transform's (../transform.mjs) and block.ts's.
import type { Signal } from "../../../ui/browser/signal";

export type Child = JSX.Element | JSX.Element[] | string | number | boolean | null | undefined;
export type Element = JSX.Element;
export interface UiEvent {
  readonly currentTarget: { value: string; checked: boolean };
  preventDefault(): void;
}
type Handler = (e: UiEvent) => void;
interface Attrs {
  children?: Child | Child[];
  key?: string | number;
  model?: Signal<string>;
  onClick?: Handler;
  onInput?: Handler;
  onSubmit?: Handler;
  [name: string]: unknown;
}
export namespace JSX {
  export interface Element { readonly isJsx: true }
  export interface ElementChildrenAttribute { children: {} }
  export interface IntrinsicAttributes { key?: string | number }
  export interface IntrinsicElements { [tag: string]: Attrs }
}
export declare const jsx: any, jsxs: any, Fragment: any;
