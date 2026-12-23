// The Node twin of jsx-runtime.velt (as tsc writes it).
import { unit } from "./unit.mjs";
console.log("runtime", unit);
const seen = [];
let count = 0;
export function jsx(type, props, key) {
  count += 1;
  seen.push(type);
  const u = unit;
  const s = { name: seen.join("+") };
  return `${s.name}:${props.side}${u}#${count}`;
}
export const jsxs = jsx;
export const Fragment = "";
