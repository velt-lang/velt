// What a library would offer to compiled code: a queue, and a keyed list. Nothing here knows a page.
const queue = [];
/** An instance changed: its patch runs once, before the browser paints. */
export function mark(it, bits) {
  if (it.changed === 0) {
    if (queue.length === 0) queueMicrotask(flush);
    queue.push(it);
  }
  it.changed |= bits;
}
function flush() {
  for (let i = 0; i < queue.length; i++) {
    const it = queue[i], bits = it.changed;
    it.changed = 0;
    if (!it.ended) it.patch(bits);
  }
  queue.length = 0;
}
export function template(html) {
  const t = document.createElement("template");
  t.innerHTML = html;
  return document.importNode(t.content.firstChild, true); // a clone then belongs to the page at once
}

/** Makes `old` (rows with .key and .el, in page order) into one row for each of `items`. */
export function each(parent, old, items, keyOf, make, update) {
  const n = items.length, m = old.length, next = new Array(n);
  let a = 0, ae = m, be = n;
  while (a < ae && a < be && old[a].key === keyOf(items[a])) update((next[a] = old[a]), items[a++]);
  while (ae > a && be > a && old[ae - 1].key === keyOf(items[be - 1])) update((next[--be] = old[--ae]), items[be]);
  if (a === be) {
    if (a === 0 && ae === m && n === 0) parent.textContent = "";
    else for (let i = a; i < ae; i++) old[i].el.remove();
    return next;
  }
  const after = ae < m ? old[ae].el : null;
  if (a === ae) {
    for (let i = a; i < be; i++) parent.insertBefore((next[i] = make(items[i])).el, after);
    return next;
  }
  const at = new Map();
  for (let i = a; i < be; i++) at.set(keyOf(items[i]), i);
  const from = new Int32Array(be - a);
  let last = -1, moved = false, kept = 0;
  for (let i = a; i < ae; i++) {
    const to = at.get(old[i].key);
    if (to === undefined) old[i].el.remove();
    else {
      next[to] = old[i];
      from[to - a] = i + 1;
      kept++;
      if (to < last) moved = true;
      else last = to;
    }
  }
  const stay = moved ? longest(from) : null;
  let s = stay === null ? 0 : stay.length - 1, ref = after;
  for (let i = be - 1; i >= a; i--) {
    let row = next[i];
    if (row === undefined) parent.insertBefore((row = next[i] = make(items[i])).el, ref);
    else {
      update(row, items[i]);
      if (stay !== null) {
        if (s >= 0 && stay[s] === i - a) s--;
        else parent.insertBefore(row.el, ref);
      }
    }
    ref = row.el;
  }
  return next;
}

/** Places in `from` of a longest rising run (0 is a new row). */
function longest(from) {
  const prev = new Int32Array(from.length), tails = [];
  for (let i = 0; i < from.length; i++) {
    const v = from[i];
    if (v === 0) continue;
    let lo = 0, hi = tails.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (from[tails[mid]] < v) lo = mid + 1;
      else hi = mid;
    }
    prev[i] = lo > 0 ? tails[lo - 1] : -1;
    tails[lo] = i;
  }
  for (let k = tails.length - 1, i = tails[k]; k >= 0; k--, i = prev[i]) tails[k] = i;
  return tails;
}
