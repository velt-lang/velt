// Puts rows in their new order with as few moves as there can be.

export interface Row {
  first: Node;
  last: Node;
}

/**
 * `rows` in their new order, `was[i]` the old position of `rows[i]`, -1 for one that isn't in the
 * page yet (`put` puts it before the node it is given). `end`: the node after them all.
 */
export function order<R extends Row>(rows: R[], was: number[], parent: Node, end: Node | null, put: (row: R, i: number, before: Node | null) => void): void {
  const stay = rising(was);
  let k = stay.length - 1;
  let before = end;
  for (let i = rows.length - 1; i >= 0; i--) {
    const row = rows[i];
    if (was[i] < 0) put(row, i, before);
    else if (k >= 0 && stay[k] === i) k--;
    else move(row, parent, before);
    before = row.first;
  }
}

function move(row: Row, parent: Node, before: Node | null): void {
  for (let n = row.first; ; ) {
    const next = n.nextSibling!;
    parent.insertBefore(n, before);
    if (n === row.last) return;
    n = next;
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
