// A module of or_any_module.velt.
const z0 = 0;
const s = "";
const xs = null;
const t = { nm: "nm", x: 1, xs: [1, 2] };
export const name = s || t.nm;
export const num = s || t.x;
export const list = (xs || t.xs);
export const doubled = (xs || t.xs).map((x) => x * 2);

export function pick(v) {
  return s || v.nm;
}

export function pickX(v) {
  return s || v.x;
}

export const arrow = (v) => s || v.nm;
export const cfg = { name: s || t.nm, n: 0 || t.x };

export class K {
  f = s || t.nm;
  m() {
    return s || t.nm;
  }
}

export const mapped = (xs || t.xs).map((x) => x * 2);
const lst = ["a", "b"];
export const at = lst[z0 || t.x];
