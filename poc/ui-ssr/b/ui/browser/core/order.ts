// Puts rows in their new order with as few moves as there can be.

import type { Renderer } from "./renderer";

export interface Row<N> {
  first: N;
  last: N;
}

/**
 * `rows` in their new order, `was[i]` the old position of `rows[i]`, -1 for one that isn't there
 * yet (`put` puts it before the node it is given). `end`: the node after them all.
 */
export function order<N, R extends Row<N>>(r: Renderer<N>, rows: R[], was: number[], parent: N, end: N | null, put: (row: R, i: number, before: N | null) => void): void {
  const stay = rising(was);
  let k = stay.length - 1;
  let before = end;
  for (let i = rows.length - 1; i >= 0; i--) {
    const row = rows[i];
    if (was[i] < 0) put(row, i, before);
    else if (k >= 0 && stay[k] === i) k--;
    else {
      const { last } = row;
      for (let n = row.first; ; ) {
        const next = r.next(n)!;
        r.put(parent, n, before);
        if (n === last) break;
        n = next;
      }
    }
    before = row.first;
  }
}

/** The positions of a longest rising run of `was` (without the -1). */
function rising(was: number[]): number[] {
  const tails: number[] = [], back = new Array<number>(was.length);
  let sorted = true, last = -1;
  for (const w of was) if (w >= 0) { if (w < last) { sorted = false; break; } last = w; }
  if (sorted) return was.flatMap((w, i) => (w < 0 ? [] : [i]));
  for (let i = 0; i < was.length; i++) {
    if (was[i] < 0) continue;
    let lo = 0, hi = tails.length;
    if (hi > 0 && was[tails[hi - 1]] < was[i]) lo = hi;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (was[tails[mid]] < was[i]) lo = mid + 1; else hi = mid;
    }
    back[i] = lo > 0 ? tails[lo - 1] : -1;
    tails[lo] = i;
  }
  const out: number[] = [];
  for (let i = tails.length > 0 ? tails[tails.length - 1] : -1; i >= 0; i = back[i]) out.push(i);
  return out.reverse();
}
