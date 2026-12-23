// The Node twin of panel.velt (as tsc writes it).
import { jsx as _jsx } from "./jsx-runtime.mjs";
console.log("panel");
export const made = _jsx("line", { side: 1 });
export function panel(name) {
  return `${name}(${_jsx("line", { side: 3 })})`;
}
