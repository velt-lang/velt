// A page's tags, for tsc: made from html/src/lib.velt by html/for_tsc.py; how the script itself is written is the writer's.
import type { Bound, Child, Key, Part, Ref } from "./index";

export interface UiEvent { readonly currentTarget: { value: string; checked: boolean }; readonly key: string; preventDefault(): void; stopPropagation(): void }
export type Handler = (e: UiEvent) => void | Promise<void>;
export type Style = Record<string, string | number>;
// from html/src/lib.velt
/** One of these stands on every tag. An attribute that is `null`, `undefined` or `false` is left out. */
export interface Attributes {
  key?: string | number;
  id?: string;
  class?: string;
  title?: string;
  hidden?: boolean;
  style?: Style | string;
  role?: string;
  lang?: string;
  dir?: string;
  draggable?: boolean;
  contenteditable?: boolean;
  inert?: boolean;
  popover?: string;
  tabIndex?: number;
  ref?: Ref<any>;
  onClick?: Handler;
  onKeyDown?: Handler;
  onFocus?: Handler;
  onBlur?: Handler;
}
/** `model`: two ways between the input and a signal, or a view of one (`trimmed`, `numeric`). What was typed before the page came alive is kept. */
export interface InputAttributes extends Attributes {
  name?: string;
  type?: string;
  placeholder?: string;
  required?: boolean;
  readonly?: boolean;
  multiple?: boolean;
  min?: number | string;
  max?: number | string;
  step?: number | string;
  minlength?: number;
  maxlength?: number;
  pattern?: string;
  autocomplete?: string;
  autofocus?: boolean;
  accept?: string;
  list?: string;
  form?: string;
  rows?: number;
  cols?: number;
  disabled?: boolean;
  /**
   * A text; for `type="number"` a number too (what is no number leaves it as it was); for a checkbox true or false, or the list of the
   * `value`s that are ticked. A function that reads one field, `() => form.name`, is that field.
   */
  model?: Bound<string> | Bound<number> | Bound<boolean> | Bound<string[]>;
  /** Of a radio button: the text that `model` has when it is chosen. Of a checkbox for a list: its entry. */
  value?: string;
  onInput?: Handler;
  onChange?: Handler;
}

/**
 * `C`: what may stand between the tags in the target. A target's `IntrinsicElements` extends this. All elements of the HTML
 * standard but the obsolete ones; of attributes those with a name of their own here, `data-…` and `aria-…` need none. SVG is
 * not in it yet.
 */
export interface Tags<C> {
  html: Attributes & { children?: C };
  head: Attributes & { children?: C };
  body: Attributes & { children?: C };
  title: Attributes & { children?: C };
  article: Attributes & { children?: C };
  section: Attributes & { children?: C };
  nav: Attributes & { children?: C };
  aside: Attributes & { children?: C };
  h1: Attributes & { children?: C };
  h2: Attributes & { children?: C };
  h3: Attributes & { children?: C };
  h4: Attributes & { children?: C };
  h5: Attributes & { children?: C };
  h6: Attributes & { children?: C };
  hgroup: Attributes & { children?: C };
  header: Attributes & { children?: C };
  footer: Attributes & { children?: C };
  address: Attributes & { children?: C };
  main: Attributes & { children?: C };
  search: Attributes & { children?: C };
  p: Attributes & { children?: C };
  pre: Attributes & { children?: C };
  figure: Attributes & { children?: C };
  figcaption: Attributes & { children?: C };
  div: Attributes & { children?: C };
  dl: Attributes & { children?: C };
  dt: Attributes & { children?: C };
  dd: Attributes & { children?: C };
  ul: Attributes & { children?: C };
  menu: Attributes & { children?: C };
  em: Attributes & { children?: C };
  strong: Attributes & { children?: C };
  small: Attributes & { children?: C };
  s: Attributes & { children?: C };
  cite: Attributes & { children?: C };
  dfn: Attributes & { children?: C };
  abbr: Attributes & { children?: C };
  ruby: Attributes & { children?: C };
  rt: Attributes & { children?: C };
  rp: Attributes & { children?: C };
  code: Attributes & { children?: C };
  var: Attributes & { children?: C };
  samp: Attributes & { children?: C };
  kbd: Attributes & { children?: C };
  sub: Attributes & { children?: C };
  sup: Attributes & { children?: C };
  i: Attributes & { children?: C };
  b: Attributes & { children?: C };
  u: Attributes & { children?: C };
  mark: Attributes & { children?: C };
  bdi: Attributes & { children?: C };
  bdo: Attributes & { children?: C };
  span: Attributes & { children?: C };
  picture: Attributes & { children?: C };
  noscript: Attributes & { children?: C };
  table: Attributes & { children?: C };
  caption: Attributes & { children?: C };
  colgroup: Attributes & { children?: C };
  tbody: Attributes & { children?: C };
  thead: Attributes & { children?: C };
  tfoot: Attributes & { children?: C };
  tr: Attributes & { children?: C };
  legend: Attributes & { children?: C };
  datalist: Attributes & { children?: C };
  summary: Attributes & { children?: C };
  template: Attributes & { children?: C };
  a: Attributes & { href?: string; target?: string; rel?: string; download?: string | boolean; hreflang?: string; children?: C };
  blockquote: Attributes & { cite?: string; children?: C };
  q: Attributes & { cite?: string; children?: C };
  del: Attributes & { cite?: string; datetime?: string; children?: C };
  ins: Attributes & { cite?: string; datetime?: string; children?: C };
  ol: Attributes & { start?: number; reversed?: boolean; type?: string; children?: C };
  li: Attributes & { value?: number; children?: C };
  data: Attributes & { value: string; children?: C };
  time: Attributes & { datetime?: string; children?: C };
  iframe: Attributes & { src?: string; name?: string; width?: number | string; height?: number | string; allow?: string; loading?: "lazy" | "eager"; sandbox?: string; children?: C };
  object: Attributes & { data?: string; type?: string; width?: number | string; height?: number | string; children?: C };
  video: Attributes & { src?: string; poster?: string; controls?: boolean; autoplay?: boolean; loop?: boolean; muted?: boolean; playsinline?: boolean; preload?: string; width?: number | string; height?: number | string; children?: C };
  audio: Attributes & { src?: string; controls?: boolean; autoplay?: boolean; loop?: boolean; muted?: boolean; preload?: string; children?: C };
  map: Attributes & { name?: string; children?: C };
  canvas: Attributes & { width?: number | string; height?: number | string; children?: C };
  td: Attributes & { colspan?: number; rowspan?: number; headers?: string; children?: C };
  th: Attributes & { colspan?: number; rowspan?: number; scope?: string; headers?: string; abbr?: string; children?: C };
  form: Attributes & { action?: string; method?: string; enctype?: string; autocomplete?: string; novalidate?: boolean; target?: string; name?: string; onSubmit?: Handler; onReset?: Handler; children?: C };
  label: Attributes & { for?: string; children?: C };
  button: Attributes & { type?: "button" | "submit" | "reset"; disabled?: boolean; name?: string; value?: string; form?: string; formaction?: string; popovertarget?: string; children?: C };
  optgroup: Attributes & { label?: string; disabled?: boolean; children?: C };
  option: Attributes & { value?: string; label?: string; disabled?: boolean; selected?: boolean; children?: C };
  output: Attributes & { for?: string; name?: string; form?: string; children?: C };
  progress: Attributes & { value?: number; max?: number; children?: C };
  meter: Attributes & { value?: number; min?: number; max?: number; low?: number; high?: number; optimum?: number; children?: C };
  fieldset: Attributes & { disabled?: boolean; name?: string; form?: string; children?: C };
  details: Attributes & { open?: boolean; name?: string; onToggle?: Handler; children?: C };
  dialog: Attributes & { open?: boolean; onClose?: Handler; onCancel?: Handler; children?: C };
  script: Attributes & { src?: string; type?: string; async?: boolean; defer?: boolean; nonce?: string; children?: C };
  style: Attributes & { media?: string; nonce?: string; children?: C };
  slot: Attributes & { name?: string; children?: C };
  base: Attributes & { href?: string; target?: string };
  link: Attributes & { rel?: string; href?: string; as?: string; type?: string; media?: string; sizes?: string; crossorigin?: string; integrity?: string };
  meta: Attributes & { name?: string; content?: string; charset?: string; property?: string };
  hr: Attributes;
  br: Attributes;
  wbr: Attributes;
  col: Attributes & { span?: number };
  img: Attributes & { src?: string; alt?: string; srcset?: string; sizes?: string; width?: number | string; height?: number | string; loading?: "lazy" | "eager"; decoding?: string; onLoad?: Handler; onError?: Handler };
  source: Attributes & { src?: string; srcset?: string; type?: string; media?: string; sizes?: string };
  track: Attributes & { src?: string; kind?: string; srclang?: string; label?: string; default?: boolean };
  embed: Attributes & { src?: string; type?: string; width?: number | string; height?: number | string };
  area: Attributes & { href?: string; alt?: string; coords?: string; shape?: string };
  input: InputAttributes;
  textarea: InputAttributes;
  select: InputAttributes & { children?: C };
}

export namespace JSX {
  type Element = Part;
  interface ElementChildrenAttribute { children: {} }
  interface IntrinsicAttributes { key?: Key }
  interface IntrinsicElements extends Tags<Child | Child[]> {}
}
export declare const jsx: any, jsxs: any, Fragment: any;
