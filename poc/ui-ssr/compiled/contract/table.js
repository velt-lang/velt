// The other form of output: a template and a table of its holes, read by one loop. The compiler
// writes what a hole reads and which changes concern it; the library owns the loop.
import { mark, template } from "./live.js";
import { each } from "../browser/rt.js";
export { mark };
export const TEXT = 0, ATTR = 1, EVENT = 2, ONE = 3, LIST = 4, VALUE = 5;

/** holes: [kind, way, bits, read, name | key, row] each; a way is the child numbers from the root. */
export function part(html, init, ...holes) {
  let t = null;
  return { init, holes, node: () => (t ??= template(html)).cloneNode(true) };
}

const heard = new Set();
function hear(event) {
  if (heard.has(event)) return;
  heard.add(event);
  document.addEventListener(event, (e) => {
    for (let n = e.target; n !== null; n = n.parentNode) {
      const h = n[`$${event}`];
      if (h !== undefined) h.read(h.it, e, h.own);
    }
  });
}

/** Finds the holes of `def` under `el` and, unless the server wrote them, fills them. `it` has the cells, `own` is a row. */
export function show(def, el, it, own, taken) {
  const { holes } = def, at = new Array(holes.length);
  for (let i = 0; i < holes.length; i++) {
    const h = holes[i], way = h[1];
    let n = el;
    for (let k = 0; k < way.length; k++) {
      n = n.firstChild;
      for (let j = way.charCodeAt(k) - 48; j > 0; j--) n = n.nextSibling;
    }
    at[i] = n;
    if (h[0] === EVENT) hear(h[4]), (n[`$${h[4]}`] = { it, own, read: h[3] });
    else if (h[0] === ONE) at[i] = { end: n, shown: null };
    else if (h[0] === LIST) at[i] = { ul: n, rows: [] };
  }
  if (!taken) fill(def, at, it, own, -1);
  return at;
}

export function fill({ holes }, at, it, own, bits) {
  for (let i = 0; i < holes.length; i++) {
    const h = holes[i];
    if ((h[2] & bits) === 0) continue;
    const n = at[i], v = h[3](it, own);
    switch (h[0]) {
      case TEXT:
        if (n.data !== v) n.data = v;
        break;
      case ATTR:
        if (n.getAttribute(h[4]) !== v) n.setAttribute(h[4], v);
        break;
      case VALUE:
        if (n.value !== v) n.value = v;
        break;
      case ONE:
        one(n, v, it, own, bits);
        break;
      case LIST:
        list(n, v, h, it, bits);
        break;
    }
  }
}

function one(place, def, it, own, bits) {
  if (place.shown === def) {
    if (def !== null) fill(def, place.at, it, own, bits);
    return;
  }
  const old = place.shown === null ? null : place.el;
  place.shown = def;
  if (def !== null) {
    place.el = def.node();
    place.at = show(def, place.el, it, own, false);
    place.end.before(place.el);
  }
  if (old !== null) old.parentNode.removeChild(old);
}

function list(place, items, h, it, bits) {
  const def = h[5];
  place.rows = each(place.ul, place.rows, items, h[4], (item) => row(def, item, it, def.node(), false), (r, item) => {
    // Bit 1 of a row is its item; the others are the changes of `it`.
    const b = (r.item !== item ? 1 : 0) | (bits & ~1);
    r.item = item;
    if (b !== 0) fill(def, r.at, it, r, b);
  });
}

export function row(def, item, it, el, taken) {
  const r = { key: item.id, el, item, at: null, changed: 0, ended: false, depth: 9, patch: null };
  r.patch = (bits) => fill(def, r.at, it, r, bits);
  def.init?.(r, item);
  r.at = show(def, el, it, r, taken);
  return r;
}

/** A component: its cells and props are fields of one object. */
export function make(def, el, taken, ...props) {
  const it = { changed: 0, ended: false, depth: 0, at: null, patch: (bits) => fill(def, it.at, it, null, bits) };
  def.init?.(it, ...props);
  it.el = el ?? def.node();
  it.at = show(def, it.el, it, null, taken);
  return it;
}
