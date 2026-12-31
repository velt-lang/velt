// A page's tags, for tsc: those of html/src/lib.velt; how the script itself is written is the writer's.
import type { Child, Key, Model, Part, Ref } from "./index";

export interface UiEvent { readonly currentTarget: { value: string; checked: boolean }; readonly key: string; preventDefault(): void; stopPropagation(): void }
type Handler = (e: UiEvent) => void | Promise<void>;
interface Attributes {
  key?: Key; id?: string; class?: string; title?: string; hidden?: boolean; style?: Record<string, string | number> | string; role?: string; tabIndex?: number;
  ref?: Ref<any>; onClick?: Handler; onKeyDown?: Handler; onFocus?: Handler; onBlur?: Handler;
}
type With<A = {}> = Attributes & A & { children?: Child | Child[] };
interface InputAttributes extends Attributes { name?: string; type?: string; placeholder?: string; disabled?: boolean; model?: Model<string> | Model<boolean>; value?: string; onInput?: Handler; onChange?: Handler }
export namespace JSX {
  type Element = Part;
  interface ElementChildrenAttribute { children: {} }
  interface IntrinsicAttributes { key?: Key }
  interface IntrinsicElements {
    div: With; main: With; p: With; h1: With; b: With; ul: With; li: With; label: With<{ for?: string }>;
    a: With<{ href?: string }>; button: With<{ type?: "button" | "submit"; disabled?: boolean }>; form: With<{ onSubmit?: Handler }>;
    input: InputAttributes; textarea: InputAttributes; select: InputAttributes & { children?: Child | Child[] }; option: { value: string; children?: Child };
  }
}
export declare const jsx: any, jsxs: any, Fragment: any;
