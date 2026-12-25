// sigx's runtime-core by itself: the program of https://github.com/velt-lang/velt/issues/5671.
import { resolveTiming } from "../packages/runtime-core/src/internals";
import { isModel } from "../packages/runtime-core/src/index";

export function f(dom: Element, key: string): boolean {
  return dom.hasAttribute(key);
}

console.log(typeof resolveTiming, typeof isModel, typeof f);
