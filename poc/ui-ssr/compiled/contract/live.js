// The library's half of the contract, small: every touch of the page and all timing is here.
export function template(html) {
  const t = document.createElement("template");
  t.innerHTML = html;
  return document.importNode(t.content.firstChild, true);
}
export const clone = (t) => t.cloneNode(true);
export const text = (node, v) => { const s = String(v); if (node.data !== s) node.data = s; };
export const attr = (node, name, v) => { if (node.getAttribute(name) !== v) node.setAttribute(name, v); };
export const on = (node, event, f) => node.addEventListener(event, f);

const queue = [];
let timing = "later";
export const setTiming = (t) => (timing = t); // "now": a write changes the page before it returns
/** Something `it` shows has changed: `it.patch(bits)` runs once, parents before children. */
export function mark(it, bits) {
  if (it.changed === 0) {
    if (queue.length === 0 && timing === "later") queueMicrotask(flush);
    let i = queue.length;
    while (i > 0 && queue[i - 1].depth > it.depth) i--;
    queue.splice(i, 0, it);
  }
  it.changed |= bits;
  if (timing === "now" && !flushing) flush();
}
let flushing = false;
export function flush() {
  flushing = true;
  while (queue.length > 0) {
    const it = queue.shift(), bits = it.changed;
    it.changed = 0;
    if (!it.ended) it.patch(bits);
  }
  flushing = false;
}

/** JSX handed to another component: its writer's changes reach it wherever it stands. */
export const piece = (writer, make, patch) => ({ writer, make, patch });
/** One of several contents before `end`, or none; the same content stays. */
export function choose(place, p) {
  if (place.shown === p) return;
  if (place.shown) place.node.remove(), place.shown.writer.pieces.delete(place);
  place.shown = p;
  if (p === null) return;
  place.bag = {};
  place.node = p.make(place.bag);
  p.patch(place.bag, -1);
  p.writer.pieces.add(place);
  place.end.before(place.node);
}
export const patchPieces = (it, bits) => { for (const place of it.pieces) place.shown.patch(place.bag, bits); };
